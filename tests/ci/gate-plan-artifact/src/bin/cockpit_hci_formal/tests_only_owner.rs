use super::proof_phase_diagnostic::EvidenceSink;
use super::*;
use std::cell::RefCell;

impl EvidenceSink {
    fn phase(
        &self,
        proof: &ProofRegistration,
        phase: &str,
        event: &proof_phase_diagnostic::Event<'_>,
        binding: &str,
        root_digest: &str,
        symbols: &[String],
    ) -> Result<Option<String>> {
        let proof_phase_diagnostic::Event::Out {
            result_class,
            output,
            ..
        } = event
        else {
            return Ok(None);
        };
        let required = proof_schedule::required_phases(proof)
            .find(|required| required.name == phase)
            .context("observed unregistered proof phase")?;
        let observed = *result_class == "observed";
        ensure!(
            !observed || output.is_some(),
            "validated proof phase has no captured output"
        );
        let stdout = output.map(|raw| self.blob(&raw.stdout)).transpose()?;
        let stderr = output.map(|raw| self.blob(&raw.stderr)).transpose()?;
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(unix)]
        let signal = output.and_then(|raw| raw.status.signal());
        #[cfg(not(unix))]
        let signal = Option::<i32>::None;
        let negative = required.cfg.is_some();
        let positive_symbols = if observed && !negative { symbols } else { &[] };
        let digest = self.json(&json!({
            "schemaVersion": 1, "kind": "local_registered_proof_phase",
            "root": proof.path, "phase": phase, "cfg": required.cfg,
            "positiveSymbols": positive_symbols,
            "negativeSymbol": negative.then_some(required.proof.negative),
            "assertion": negative.then_some(required.proof.assertion),
            "exitCode": output.and_then(|raw| raw.status.code()), "signal": signal,
            "state": if observed { "observed" } else { "failed" }, "resultClass": result_class,
            "stdoutSha256": stdout, "stderrSha256": stderr,
            "sourceBindingSha256": binding, "rootSha256": root_digest,
        }))?;
        Ok(Some(digest))
    }
}

#[path = "../../release_tests_only_ledger.rs"]
mod terminal_ledger;
use terminal_ledger::{Ledger, Row};

struct CaptureDraft {
    source_binding: String,
    phase_receipts: Vec<String>,
}

struct ManagedVerificationTool<'a> {
    executable: &'a Path,
    tool_root: &'a Path,
    rustup_digest: &'a str,
}

fn observe_actual_registered_proofs(
    scope: &LocalArguments,
    tool: &ManagedVerificationTool<'_>,
    evidence: Option<&EvidenceSink>,
    deadline: Deadline,
) -> Result<(Ledger<VerifiedRegisteredProof>, Option<CaptureDraft>)> {
    let source = scope.source.as_path();
    let revision = scope.head.as_str();
    let expected_manifest_digest = scope.manifest.as_str();
    run::require_verifier_host(env::consts::OS, env::consts::ARCH)?;
    ensure!(
        tool.tool_root.is_absolute()
            && tool.tool_root.canonicalize()? == tool.tool_root
            && !tool.tool_root.starts_with(source)
            && !source.starts_with(tool.tool_root)
            && tool.executable.is_absolute()
            && tool.executable.canonicalize()? == tool.executable
            && fs::symlink_metadata(tool.executable)?.is_file()
            && tool.executable.starts_with(tool.tool_root),
        "registered proof tool is not in its private canonical scope"
    );
    let files = bind_source_until_with(source, revision, deadline, &isolated_git)?;
    ensure!(
        files
            .get(MANIFEST)
            .is_some_and(|actual| actual == expected_manifest_digest),
        "registered proof runner uses a different candidate Gate manifest"
    );
    let manifest_bytes = exact_source_file(source, MANIFEST)?;
    ensure!(
        format!("sha256:{:x}", Sha256::digest(&manifest_bytes)) == expected_manifest_digest,
        "registered proof manifest differs from its bound capture"
    );
    let manifest = serde_json::from_slice(&manifest_bytes)?;
    let roots = committed_proof_roots_until_with(source, revision, deadline, &isolated_git)?;
    run::validate_bound_proof_registration_with_roots(source, &files, &manifest, &roots)?;

    let tools = observe_local_proof_tools(tool, deadline)?;
    let source_binding = evidence
        .map(|sink| {
            sink.json(&json!({
        "schemaVersion": 1, "kind": "local_registered_proof_source",
        "candidateBase": scope.base, "candidateHead": scope.head, "candidateTree": scope.tree,
        "manifestDigest": scope.manifest, "lockDigest": scope.lock, "sourceFiles": files,
        "verifierSha256": tools.verifier, "solverSha256": tools.solver_digest,
        "cargoSha256": tools.cargo, "rustcSha256": tools.rustc, "rustupSha256": scope.rustup_digest,
    }))
        })
        .transpose()?;
    let phase_receipts = RefCell::new(Vec::new());
    let capture_error = RefCell::new(None);
    let tool_path = std::env::join_paths([
        tools
            .rustup
            .parent()
            .context("private proof Rustup parent")?,
        tools.rust_bin.as_path(),
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let selected = selected_proofs(Route::Release, None);
    let mut ledger =
        Ledger::new(selected.iter().map(|(id, _)| (*id).to_owned())).map_err(anyhow::Error::msg)?;
    let mut rejected = false;
    for (id, proof) in selected {
        let row = if deadline.reached() {
            Row::NotRun("deadline")
        } else if rejected {
            Row::NotRun("earlier proof rejected")
        } else {
            let symbols = if evidence.is_some() {
                let bytes = exact_source_file(source, proof.path)?;
                ensure!(
                    format!("sha256:{:x}", Sha256::digest(&bytes)) == files[proof.path],
                    "proof root differs from bound capture"
                );
                formal_proof_inventory::exact_positive_symbols(
                    proof.path,
                    std::str::from_utf8(&bytes)?,
                )
                .map_err(anyhow::Error::msg)?
            } else {
                Vec::new()
            };
            let observed = verify_registered_proof_with(
                source,
                tool.tool_root,
                &LINUX,
                proof,
                deadline,
                || {
                    let mut command = Command::new(tool.executable);
                    command
                        .env_clear()
                        .env("PATH", &tool_path)
                        .env("HOME", tool.tool_root)
                        .env("CARGO_NET_OFFLINE", "true")
                        .env("CARGO", tools.rust_bin.join("cargo"))
                        .env("RUSTC", tools.rust_bin.join("rustc"))
                        .env("VERUS_Z3_PATH", &tools.solver);
                    command
                },
                |phase, event| {
                    let capture_available = capture_error.borrow().is_none();
                    if let (Some(sink), Some(binding)) = (evidence, source_binding.as_deref())
                        && capture_available
                    {
                        match sink.phase(
                            proof,
                            phase,
                            &event,
                            binding,
                            &files[proof.path],
                            &symbols,
                        ) {
                            Ok(Some(digest)) => phase_receipts.borrow_mut().push(digest),
                            Ok(None) => {}
                            Err(error) => {
                                *capture_error.borrow_mut() = Some(error);
                            }
                        }
                    }
                    proof_phase_diagnostic::write(id, phase, event);
                },
            );
            if let Some(error) = capture_error.borrow_mut().take() {
                return Err(error);
            }
            match observed {
                Ok(verified_phases) => Row::Observed(verified_phases),
                Err(_) => {
                    rejected = true;
                    Row::Failed("required registered proof phase refused")
                }
            }
        };
        ledger.record(id, row).map_err(anyhow::Error::msg)?;
    }
    ensure!(
        bind_source_until_with(source, revision, deadline, &isolated_git)? == files,
        "registered proof candidate changed before ledger completion"
    );
    ensure!(
        observe_local_proof_tools(tool, deadline)? == tools,
        "local verifier toolchain changed before proof ledger completion"
    );
    let capture = source_binding.map(|source_binding| CaptureDraft {
        source_binding,
        phase_receipts: phase_receipts.into_inner(),
    });
    Ok((ledger, capture))
}

#[derive(Debug, PartialEq, Eq)]
struct ObservedLocalProofTools {
    rust_bin: PathBuf,
    rustup: PathBuf,
    verifier: String,
    solver: PathBuf,
    solver_digest: String,
    cargo: String,
    rustc: String,
}

fn observed_executable_digest(path: &Path) -> Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        path.is_absolute()
            && path.canonicalize()? == path
            && metadata.is_file()
            && metadata.len() <= LIMIT,
        "local verifier requires an exact bounded canonical executable"
    );
    let bytes = fs::read(path)?;
    ensure!(
        u64::try_from(bytes.len())? == metadata.len(),
        "local verifier executable changed while reading"
    );
    Ok(format!("sha256:{:x}", Sha256::digest(bytes)))
}

fn observe_local_proof_tools(
    tool: &ManagedVerificationTool<'_>,
    deadline: Deadline,
) -> Result<ObservedLocalProofTools> {
    let rust_bin = tool
        .tool_root
        .join("rustup/toolchains")
        .join(toolchain(&LINUX))
        .join("bin");
    let cargo = rust_bin.join("cargo");
    let rustc = rust_bin.join("rustc");
    let verifier = observed_executable_digest(tool.executable)?;
    let solver = tool.executable.with_file_name("z3");
    let solver_digest = observed_executable_digest(&solver)?;
    let cargo_digest = observed_executable_digest(&cargo)?;
    let rustc_digest = observed_executable_digest(&rustc)?;
    let check_version = |entry: &Path, name: &str| -> Result<()> {
        let mut command = Command::new(entry);
        command
            .env_clear()
            .env("HOME", tool.tool_root)
            .env("CARGO_NET_OFFLINE", "true")
            .env("PATH", "/usr/bin:/bin")
            .args(["--version", "--verbose"]);
        let output =
            check_output_until(&mut command, "read local proof toolchain version", deadline)?;
        let reports = String::from_utf8(output.stdout)?;
        let mut lines = reports.lines();
        let expected = format!("{name} {VERUS_RUST} ");
        ensure!(
            output.stderr.is_empty()
                && lines.next().is_some_and(|line| line.starts_with(&expected))
                && lines.any(|line| line.strip_prefix("host: ") == Some(LINUX.host)),
            "local proof toolchain is not the registered Rust version and host"
        );
        Ok(())
    };
    check_version(&cargo, "cargo")?;
    check_version(&rustc, "rustc")?;
    let rustup = proof_rustup::validate(tool.tool_root, tool.rustup_digest)?;
    proof_rustup::require_installed(tool.tool_root, &rustup, &LINUX, &rust_bin, deadline)?;
    Ok(ObservedLocalProofTools {
        rust_bin,
        rustup,
        verifier,
        solver,
        solver_digest,
        cargo: cargo_digest,
        rustc: rustc_digest,
    })
}

struct LocalArguments {
    source: PathBuf,
    base: String,
    head: String,
    tree: String,
    manifest: String,
    lock: String,
    executable: PathBuf,
    tool_root: PathBuf,
    executable_digest: String,
    rustup_digest: String,
    evidence_directory: Option<PathBuf>,
}

impl LocalArguments {
    fn parse(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Self> {
        let args: Vec<_> = args.collect();
        let (required, evidence_directory) = match args.as_slice() {
            [required @ .., option, directory]
                if option == "--evidence-dir" && required.len() == 10 =>
            {
                (required, Some(PathBuf::from(directory)))
            }
            _ => (args.as_slice(), None),
        };
        let [
            source,
            base,
            head,
            tree,
            manifest,
            lock,
            executable,
            tool_root,
            executable_digest,
            rustup_digest,
        ] = required
        else {
            bail!(
                "expected source, approved base, exact head/tree, manifest/lock, and local verifier scope"
            );
        };
        fn text(value: &std::ffi::OsStr) -> Result<String> {
            value
                .to_str()
                .map(str::to_owned)
                .context("scope digest is not UTF-8")
        }
        let requested = Self {
            source: PathBuf::from(source),
            base: text(base)?,
            head: text(head)?,
            tree: text(tree)?,
            manifest: text(manifest)?,
            lock: text(lock)?,
            executable: PathBuf::from(executable),
            tool_root: PathBuf::from(tool_root),
            executable_digest: text(executable_digest)?,
            rustup_digest: text(rustup_digest)?,
            evidence_directory,
        };
        ensure!(
            [&requested.base, &requested.head, &requested.tree]
                .iter()
                .all(|id| is_commit_id(id))
                && [
                    &requested.manifest,
                    &requested.lock,
                    &requested.executable_digest,
                    &requested.rustup_digest,
                ]
                .iter()
                .all(|digest| {
                    digest.strip_prefix("sha256:").is_some_and(|hex| {
                        hex.len() == 64
                            && hex
                                .bytes()
                                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                    })
                }),
            "local verifier needs exact object and SHA-256 identities"
        );
        Ok(requested)
    }
}

fn isolated_git() -> Command {
    let mut command = Command::new("/usr/bin/git");
    command
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["--no-replace-objects", "-c", "core.fsmonitor=false"]);
    command
}

fn local_git(scope: &LocalArguments, args: &[&str], deadline: Deadline) -> Result<Vec<u8>> {
    let mut command = isolated_git();
    command.args(args).current_dir(&scope.source);
    let output = check_output_until(&mut command, "diagnostic proof source identity", deadline)?;
    ensure!(
        output.stderr.is_empty(),
        "inconclusive Git source observation"
    );
    Ok(output.stdout)
}

fn check_local_scope(scope: &LocalArguments, deadline: Deadline) -> Result<()> {
    ensure!(
        scope.source.is_absolute() && scope.source.canonicalize()? == scope.source,
        "diagnostic proof source must be a canonical path"
    );
    let value = |args: &[&str]| -> Result<String> {
        let observed = String::from_utf8(local_git(scope, args, deadline)?)?;
        Ok(observed
            .strip_suffix('\n')
            .context("incomplete Git object line")?
            .to_owned())
    };
    ensure!(
        Path::new(&value(&["rev-parse", "--show-toplevel"])?) == scope.source
            && value(&["rev-parse", "--verify", "HEAD^{commit}"])? == scope.head
            && value(&["rev-parse", "--verify", "HEAD^{tree}"])? == scope.tree
            && local_git(
                scope,
                &["merge-base", "--is-ancestor", &scope.base, &scope.head],
                deadline
            )?
            .is_empty()
            && local_git(
                scope,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    "--ignore-submodules=none"
                ],
                deadline
            )?
            .is_empty(),
        "diagnostic proof source/base is not the exact clean candidate comparison"
    );
    ensure!(
        format!(
            "sha256:{:x}",
            Sha256::digest(exact_source_file(&scope.source, "Cargo.lock")?)
        ) == scope.lock,
        "diagnostic proof lock digest differs"
    );
    ensure!(
        scope
            .executable
            .file_name()
            .is_some_and(|name| name == "verus"),
        "diagnostic proof tool is not the registered Verus executable"
    );
    ensure!(
        observed_executable_digest(&scope.executable)? == scope.executable_digest,
        "local verifier differs from its observed pinned executable"
    );
    Ok(())
}

pub(super) fn run_local(args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    match observe_local(args) {
        Ok((complete, result)) => {
            println!("{result}");
            if complete { 0 } else { 1 }
        }
        Err(error) => {
            eprintln!("Release proof diagnostic component blocked: {error:#}");
            2
        }
    }
}

pub(super) fn observe_local(
    args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(bool, Value)> {
    let scope = LocalArguments::parse(args)?;
    let deadline = Deadline::after(std::time::Duration::from_secs(900));
    check_local_scope(&scope, deadline)?;
    let tool = ManagedVerificationTool {
        executable: &scope.executable,
        tool_root: &scope.tool_root,
        rustup_digest: &scope.rustup_digest,
    };
    let evidence = scope
        .evidence_directory
        .as_deref()
        .map(|path| EvidenceSink::open(path, &scope.source, &scope.tool_root))
        .transpose()?;
    let (ledger, capture) =
        observe_actual_registered_proofs(&scope, &tool, evidence.as_ref(), deadline)?;
    check_local_scope(&scope, deadline)?;
    let complete = ledger.all_observed();
    let capture = evidence.as_ref().zip(capture).map(|(sink, capture)| sink.json(&json!({
        "schemaVersion": 1, "kind": "local_registered_proof_capture",
        "sourceBindingSha256": capture.source_binding, "complete": complete,
        "phaseReceipts": capture.phase_receipts, "providerVerified": false, "formalAcceptance": false,
    }))).transpose()?;
    let rows = ledger.into_rows().into_iter().map(|(id, row)| -> Result<Value> {
        Ok(match row {
            Row::Observed(observation) => {
                let phases = observation.phases.into_iter().map(|(phase, typed)| -> Result<Value> {
                    let result = serde_json::to_vec(&typed.into_formal_report())?;
                    Ok(json!({"phase":phase, "verdictDigest": format!("sha256:{:x}", Sha256::digest(result))}))
                }).collect::<Result<Vec<_>>>()?;
                json!({"id":id, "state":"observed", "phases":phases})
            }
            Row::NotRun(reason) => json!({"id":id, "state":"not_run", "reason":reason}),
            Row::Failed(reason) => json!({"id":id, "state":"failed", "reason":reason}),
        })
    }).collect::<Result<Vec<_>>>()?;
    let mut report = json!({
            "schemaVersion":1, "kind":"release_tests_proof_diagnostic_component",
            "identityClass":"local_observed_child", "providerVerified":false, "complete":false,
            "formalAcceptance":false, "proofComponentComplete":complete,
            "candidateBase":scope.base, "candidateHead":scope.head, "candidateTree":scope.tree,
            "manifestDigest":scope.manifest, "lockDigest":scope.lock, "rows":rows
    });
    if let Some(capture) = capture {
        report["localEvidenceCaptureSha256"] = json!(capture);
    }
    Ok((complete, report))
}

#[test]
fn local_proof_route_refuses_provider_fields_and_missing_exact_objects_before_execution() {
    let bogus = ["--providerVerified", "true"]
        .into_iter()
        .map(std::ffi::OsString::from);
    assert!(
        observe_local(bogus)
            .unwrap_err()
            .to_string()
            .contains("expected source")
    );
    let bogus = [
        "source",
        "HEAD",
        "C",
        "tree",
        "m",
        "lock",
        "verus",
        "tools",
        "digest",
        "rustup-digest",
    ]
    .into_iter()
    .map(std::ffi::OsString::from);
    assert!(
        observe_local(bogus)
            .unwrap_err()
            .to_string()
            .contains("exact object")
    );
}

#[test]
fn tests_only_owner_is_not_a_formal_entry_and_preserves_release_proof_selection() {
    assert_eq!(
        selected_proofs(Route::Release, None).len(),
        PROOF_IMPACT.len()
    );
    let _ = observe_actual_registered_proofs;
    let mut ledger = Ledger::<Value>::new(["first".to_owned(), "second".to_owned()]).unwrap();
    ledger.record("first", Row::Failed("no terminal")).unwrap();
    ledger
        .record("second", Row::NotRun("earlier proof rejected"))
        .unwrap();
    assert!(!ledger.all_observed());
    let rows = ledger.into_rows();
    assert!(matches!(rows[0].1, Row::Failed("no terminal")));
    assert!(matches!(rows[1].1, Row::NotRun("earlier proof rejected")));
}

#[test]
fn stock_proof_arguments_require_approved_rustup_digest() {
    let object = "a".repeat(40);
    let pin = format!("sha256:{}", "b".repeat(64));
    let caller = [
        "/candidate",
        &object,
        &object,
        &object,
        &pin,
        &pin,
        "/proof/verus",
        "/proof",
        &pin,
        &pin,
    ];
    assert!(LocalArguments::parse(caller.into_iter().map(Into::into)).is_ok());
    assert!(
        LocalArguments::parse(
            caller
                .into_iter()
                .chain(["--evidence-dir", "/evidence"])
                .map(Into::into)
        )
        .is_ok()
    );
    assert!(LocalArguments::parse(caller[..9].iter().copied().map(Into::into)).is_err());
    assert!(
        LocalArguments::parse(
            caller[..9]
                .iter()
                .copied()
                .chain(["unbound"])
                .map(Into::into)
        )
        .is_err()
    );
}

#[test]
fn opt_in_local_capture_binds_raw_output_from_observed_and_failed_phases() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let source = root.join("source");
    let tool = root.join("tool");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&tool).unwrap();
    assert!(EvidenceSink::open(&source.join("evidence"), &source, &tool).is_err());
    let evidence_directory = root.join("evidence");
    let sink = EvidenceSink::open(&evidence_directory, &source, &tool).unwrap();
    let root_digest = format!("sha256:{}", "a".repeat(64));
    let binding = sink.blob(b"synthetic source binding").unwrap();
    let proof = PROOF_IMPACT[0].1;
    let positive_symbols = vec![proof.positive.to_owned()];
    let observed = RefCell::new(Vec::new());
    let phase = proof_phase_diagnostic::run_phase(
        "positive",
        || {
            Ok(Output {
                status: std::process::ExitStatus::default(),
                stdout: b"synthetic stdout".to_vec(),
                stderr: Vec::new(),
            })
        },
        |_| Ok(()),
        &|phase, event| {
            if let Some(digest) = sink
                .phase(
                    proof,
                    phase,
                    &event,
                    &binding,
                    &root_digest,
                    &positive_symbols,
                )
                .unwrap()
            {
                observed.borrow_mut().push(digest);
            }
        },
    );
    assert!(phase.is_ok());
    let failed = proof_phase_diagnostic::run_phase(
        "negative",
        || {
            Ok(Output {
                status: std::process::ExitStatus::default(),
                stdout: b"synthetic stdout".to_vec(),
                stderr: b"synthetic failure".to_vec(),
            })
        },
        |_| -> Result<()> { bail!("fixture validation refusal") },
        &|phase, event| {
            if let Some(digest) = sink
                .phase(
                    proof,
                    phase,
                    &event,
                    &binding,
                    &root_digest,
                    &positive_symbols,
                )
                .unwrap()
            {
                observed.borrow_mut().push(digest);
            }
        },
    );
    assert!(failed.is_err());
    let observed = observed.into_inner();
    assert_eq!(observed.len(), 2);
    let read = |digest: &str| -> Value {
        let bytes = fs::read(evidence_directory.join(&digest[7..])).unwrap();
        assert_eq!(format!("sha256:{:x}", Sha256::digest(&bytes)), digest);
        serde_json::from_slice(&bytes).unwrap()
    };
    let success = read(&observed[0]);
    let failure = read(&observed[1]);
    assert_eq!(success["state"], "observed");
    assert_eq!(success["positiveSymbols"][0], proof.positive);
    assert_eq!(success["sourceBindingSha256"], binding);
    assert_eq!(success["rootSha256"], root_digest);
    assert_eq!(failure["state"], "failed");
    assert_eq!(failure["negativeSymbol"], proof.negative);
    assert_eq!(failure["assertion"], proof.assertion);
    assert_eq!(failure["cfg"], "cockpit_verus_negative");
    assert_eq!(success["stdoutSha256"], failure["stdoutSha256"]);
    let stdout = success["stdoutSha256"].as_str().unwrap();
    assert_eq!(
        fs::read(evidence_directory.join(&stdout[7..])).unwrap(),
        b"synthetic stdout"
    );
    assert!(EvidenceSink::open(&evidence_directory, &source, &tool).is_err());
    #[cfg(unix)]
    {
        let alias = root.join("alias");
        std::os::unix::fs::symlink(&evidence_directory, &alias).unwrap();
        assert!(EvidenceSink::open(&alias, &source, &tool).is_err());
    }
}
