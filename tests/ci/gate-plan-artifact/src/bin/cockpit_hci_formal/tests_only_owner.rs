use super::*;

#[path = "../../release_tests_only_ledger.rs"]
mod terminal_ledger;
use terminal_ledger::{Ledger, Row};

struct ManagedVerificationTool<'a> {
    executable: &'a Path,
    tool_root: &'a Path,
    rustup_digest: &'a str,
}

fn observe_actual_registered_proofs(
    source: &Path,
    revision: &str,
    expected_manifest_digest: &str,
    tool: &ManagedVerificationTool<'_>,
    deadline: Deadline,
) -> Result<Ledger<VerifiedRegisteredProof>> {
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
            match verify_registered_proof_with(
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
            ) {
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
    Ok(ledger)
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
}

impl LocalArguments {
    fn parse(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Self> {
        let args: Vec<_> = args.collect();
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
        ] = args.as_slice()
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

fn observe_local(args: impl Iterator<Item = std::ffi::OsString>) -> Result<(bool, Value)> {
    let scope = LocalArguments::parse(args)?;
    let deadline = Deadline::after(std::time::Duration::from_secs(900));
    check_local_scope(&scope, deadline)?;
    let tool = ManagedVerificationTool {
        executable: &scope.executable,
        tool_root: &scope.tool_root,
        rustup_digest: &scope.rustup_digest,
    };
    let ledger = observe_actual_registered_proofs(
        &scope.source,
        &scope.head,
        &scope.manifest,
        &tool,
        deadline,
    )?;
    check_local_scope(&scope, deadline)?;
    let complete = ledger.all_observed();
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
    Ok((
        complete,
        json!({
            "schemaVersion":1, "kind":"release_tests_proof_diagnostic_component",
            "identityClass":"local_observed_child", "providerVerified":false, "complete":false,
            "formalAcceptance":false, "proofComponentComplete":complete,
            "candidateBase":scope.base, "candidateHead":scope.head, "candidateTree":scope.tree,
            "manifestDigest":scope.manifest, "lockDigest":scope.lock, "rows":rows
        }),
    ))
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
        "source", "HEAD", "C", "tree", "m", "lock", "verus", "tools", "digest",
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

pub(super) fn run_cleanup_marker_witness(args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    match observe_cleanup_marker_witness(args) {
        Ok(value) => { println!("{value}"); 0 }
        Err(_) => { eprintln!("cleanup_marker_witness_withheld"); 2 }
    }
}

fn observe_cleanup_marker_witness(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Value> {
    let scope = LocalArguments::parse(args)?;
    let deadline = Deadline::after(std::time::Duration::from_secs(120));
    check_local_scope(&scope, deadline)?;
    let tool = ManagedVerificationTool {
        executable: &scope.executable,
        tool_root: &scope.tool_root,
        rustup_digest: &scope.rustup_digest,
    };
    let git = isolated_git;
    let files = bind_source_until_with(&scope.source, &scope.head, deadline, &git)?;
    let manifest = exact_source_file(&scope.source, MANIFEST)?;
    ensure!(format!("sha256:{:x}", Sha256::digest(&manifest)) == scope.manifest);
    let roots = committed_proof_roots_until_with(&scope.source, &scope.head, deadline, &git)?;
    run::validate_bound_proof_registration_with_roots(&scope.source, &files, &serde_json::from_slice(&manifest)?, &roots)?;
    let tools = observe_local_proof_tools(&tool, deadline)?;
    let tool_path = env::join_paths([
        tools.rustup.parent().context("private proof Rustup parent")?,
        tools.rust_bin.as_path(), Path::new("/usr/bin"), Path::new("/bin"),
    ])?;
    let mut rows = Vec::new();
    for (id, proof) in selected_proofs(Route::Release, None) {
        if !matches!(id, "ordinaryCleanupApplyBinding" | "startCleanupDiscovery") {
            continue;
        }
        for phase in proof_schedule::required_phases(proof) {
            let mut command = Command::new(tool.executable);
            command.env_clear().env("PATH", &tool_path).env("HOME", tool.tool_root)
                .env("CARGO_NET_OFFLINE", "true").env("CARGO", tools.rust_bin.join("cargo"))
                .env("RUSTC", tools.rust_bin.join("rustc")).env("VERUS_Z3_PATH", &tools.solver);
            isolated_rust(&mut command, tool.tool_root);
            command.current_dir(&scope.source).env("RUSTUP_TOOLCHAIN", toolchain(&LINUX))
                .args(proof_arguments(phase.proof.path, phase.cfg));
            let alternative = match (id, phase.name) {
                ("ordinaryCleanupApplyBinding", "negative") => Some("assert(bound || missing || changed_source || changed_revision || withdrawn.1)"),
                ("startCleanupDiscovery", "negativeExpiredCleanupObservation") => Some("assert(can_spawn || matches!(visit, PageVisit::Continue))"),
                _ => None,
            };
            let (category, exit) = match capture(&mut command, phase.name, deadline) {
                Err(_) => ("capture_withheld", None),
                Ok(out) => {
                    let exit = out.status.code();
                    let stock = validated_verifier_result(&out, phase.is_negative(), &LINUX, phase.proof).is_ok();
                    let category = if stock {
                        "stock_validated"
                    } else if let Some(assertion) = alternative {
                        let compared = ProofRegistration {
                            path: phase.proof.path, positive: phase.proof.positive,
                            negative: phase.proof.negative, assertion,
                        };
                        let diagnostic = String::from_utf8_lossy(&out.stderr);
                        if phase.is_negative() && exit == Some(1)
                            && !diagnostic.contains(phase.proof.assertion)
                            && validated_verifier_result(&out, true, &LINUX, &compared).is_ok()
                        { "stale_marker_only" } else { "rejected_other" }
                    } else { "rejected_other" };
                    (category, exit)
                }
            };
            rows.push(json!({"id":id,"phase":phase.name,"category":category,"exit":exit}));
        }
    }
    ensure!(rows.len() == 8);
    check_local_scope(&scope, deadline)?;
    ensure!(bind_source_until_with(&scope.source, &scope.head, deadline, &git)? == files);
    ensure!(observe_local_proof_tools(&tool, deadline)? == tools);
    Ok(json!({"kind":"cleanup_marker_diagnostic","source":scope.head,"tree":scope.tree,
        "manifestDigest":scope.manifest,"formalAcceptance":false,"rows":rows}))
}
