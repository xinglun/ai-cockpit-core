use super::*;

const EXACT: &str = "ordinaryPrefixFailureDiagnostic";

fn empty_path(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

fn on_path(path: &[&Path]) -> bool {
    path.iter().any(|directory| !empty_path(&directory.join("rustup")))
}

fn classify(output: &Output) -> &'static str {
    let text = String::from_utf8_lossy(&output.stderr);
    if output.status.code() == Some(128)
        && output.stdout.is_empty()
        && text.contains("verus: rustup not found, or not executable")
        && text.contains("failed to execute rust_verify")
    {
        return "launcher_rustup_missing";
    }
    if text.contains("required rust toolchain") && text.contains("not found")
        || (text.contains("toolchain '") && text.contains(" is not installed"))
    {
        return "pinned_toolchain_not_visible";
    }
    if text.contains("error while loading shared libraries")
        || text.contains("cannot open shared object file")
    {
        return "dynamic_loader_failure";
    }
    if text.contains("could not find z3")
        || text.contains("failed to execute z3")
        || text.contains("could not execute Z3")
        || text.contains("error while executing Z3")
    {
        return "solver_failure";
    }
    let Ok(report) = serde_json::from_slice::<Value>(&output.stdout) else {
        return "launcher_without_verification_json";
    };
    let results = &report["verification-results"];
    if results["encountered-vir-error"] == true {
        return "verifier_input_error";
    }
    if results["is-verifying-entire-crate"] == true
        && results["errors"].as_u64().is_some_and(|errors| errors > 0)
    {
        return "registered_proof_validation_rejected";
    }
    "verification_contract_rejected"
}

fn validate_rustup(
    path: &Path,
    expected: &str,
    scope: &LocalArguments,
    tools: &ObservedLocalProofTools,
    deadline: Deadline,
) -> Result<()> {
    let root = scope.tool_root.parent().context("private owner root")?.join("rustup-bin");
    ensure!(
        path == root.join("rustup")
            && root.is_absolute()
            && root.canonicalize()? == root
            && fs::symlink_metadata(&root)?.is_dir()
            && fs::read_dir(&root)?.count() == 1
            && !path.starts_with(&scope.source)
            && !path.starts_with(&scope.tool_root)
            && observed_executable_digest(path)? == expected,
        "Rustup is not the one isolated validated executable"
    );
    let full_toolchain = toolchain(&LINUX);
    for (argv, expected) in [
        (vec!["which", "--toolchain", full_toolchain.as_str(), "cargo"], tools.rust_bin.join("cargo")),
        (vec!["which", "--toolchain", full_toolchain.as_str(), "rustc"], tools.rust_bin.join("rustc")),
    ] {
        let mut cmd = Command::new(path);
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &scope.tool_root)
            .env("CARGO_NET_OFFLINE", "true")
            .args(argv);
        isolated_rust(&mut cmd, &scope.tool_root);
        let output = check_output_until(&mut cmd, "offline preinstalled Rustup identity", deadline)?;
        let stdout = std::str::from_utf8(&output.stdout)?;
        ensure!(
            output.stderr.is_empty()
                && stdout.strip_suffix('\n').map(Path::new) == Some(expected.as_path())
                && expected.canonicalize()? == expected,
            "Rustup did not resolve the expected already staged proof executable"
        );
    }
    Ok(())
}

fn observe(
    scope: &LocalArguments,
    tools: &ObservedLocalProofTools,
    proof: &ProofRegistration,
    path: &[&Path],
    deadline: Deadline,
) -> Result<Vec<Value>> {
    let path = std::env::join_paths(path)?;
    let mut result = Vec::new();
    for phase in proof_schedule::required_phases(proof) {
        let mut cmd = Command::new(&scope.executable);
        cmd.env_clear()
            .env("PATH", &path)
            .env("HOME", &scope.tool_root)
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO", tools.rust_bin.join("cargo"))
            .env("RUSTC", tools.rust_bin.join("rustc"))
            .env("VERUS_Z3_PATH", &tools.solver);
        isolated_rust(&mut cmd, &scope.tool_root);
        cmd.current_dir(&scope.source)
            .env("RUSTUP_TOOLCHAIN", toolchain(&LINUX))
            .args(proof_arguments(proof.path, phase.cfg));
        let (state, exit, detail) = match capture(&mut cmd, "fixed registered phase", deadline) {
            Ok(output) => {
                let exit = output.status.code();
                if validated_verifier_result(&output, phase.is_negative(), &LINUX, phase.proof).is_ok() {
                    ("observed", exit, "stock_validated")
                } else {
                    ("failed", exit, classify(&output))
                }
            }
            Err(_) => ("withheld", None, "bounded_capture_refused"),
        };
        result.push(json!({"phase":phase.name,"state":state,"exit":exit,"detail":detail}));
        if state != "observed" {
            break;
        }
    }
    Ok(result)
}

fn parse_ab_arguments(
    arguments: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(LocalArguments, PathBuf, String)> {
    let mut arguments = arguments.collect::<Vec<_>>();
    let rustup_digest = arguments
        .pop()
        .context("missing Rustup digest")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("non-UTF8 Rustup digest"))?;
    ensure!(
        rustup_digest.strip_prefix("sha256:").is_some_and(|tail| {
            tail.len() == 64
                && tail.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }),
        "invalid independent Rustup digest"
    );
    let rustup = PathBuf::from(arguments.pop().context("missing Rustup path")?);
    let scope = LocalArguments::parse(arguments.into_iter())?;
    Ok((scope, rustup, rustup_digest))
}

fn run(
    arguments: impl Iterator<Item = std::ffi::OsString>,
    stage: &mut &'static str,
) -> Result<Value> {
    *stage = "arguments";
    let (scope, rustup, rustup_digest) = parse_ab_arguments(arguments)?;
    *stage = "native_host";
    run::require_verifier_host(env::consts::OS, env::consts::ARCH)?;
    let deadline = Deadline::after(std::time::Duration::from_secs(120));
    *stage = "candidate_scope";
    check_local_scope(&scope, deadline)?;
    let managed = ManagedVerificationTool { executable: &scope.executable, tool_root: &scope.tool_root };
    *stage = "proof_tool_custody";
    let tools = observe_local_proof_tools(&managed, deadline)?;
    *stage = "proof_root_registration";
    let files = bind_source_until_with(&scope.source, &scope.head, deadline, &isolated_git)?;
    ensure!(files.get(MANIFEST).is_some_and(|actual| actual == &scope.manifest));
    let manifest = serde_json::from_slice(&exact_source_file(&scope.source, MANIFEST)?)?;
    let roots = committed_proof_roots_until_with(&scope.source, &scope.head, deadline, &isolated_git)?;
    run::validate_bound_proof_registration_with_roots(&scope.source, &files, &manifest, &roots)?;
    let selected = selected_proofs(Route::Release, None);
    let Some((id, proof)) = selected.first() else { bail!("registered proofs absent") };
    ensure!(*id == EXACT);
    *stage = "original_path";
    let original = [tools.rust_bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")];
    ensure!(!on_path(&original), "unchanged owner PATH unexpectedly has Rustup");
    *stage = "pinned_rustup_resolution";
    validate_rustup(&rustup, &rustup_digest, &scope, &tools, deadline)?;
    *stage = "baseline";
    let baseline = observe(&scope, &tools, proof, &original, deadline)?;
    let prepared = [original[0], rustup.parent().context("Rustup parent")?, original[1], original[2]];
    *stage = "comparison";
    let comparison = observe(&scope, &tools, proof, &prepared, deadline)?;
    *stage = "postcheck";
    validate_rustup(&rustup, &rustup_digest, &scope, &tools, deadline)?;
    ensure!(observe_local_proof_tools(&managed, deadline)? == tools
        && bind_source_until_with(&scope.source, &scope.head, deadline, &isolated_git)? == files);
    check_local_scope(&scope, deadline)?;
    let schedule = proof_schedule::required_phases(proof).map(|phase| phase.name).collect::<Vec<_>>();
    Ok(json!({
        "kind":"isolated_first_registered_proof_rustup_ab","case":EXACT,"source":scope.head,
        "base":scope.base,"tree":scope.tree,"manifestDigest":scope.manifest,"lockDigest":scope.lock,
        "originalRustup":"absent","validatedRustupSha256":rustup_digest,
        "providerVerified":false,"complete":false,"formalAcceptance":false,
        "schedule":schedule,"baseline":baseline,"comparison":comparison
    }))
}

pub(in super::super) fn run_ab(arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let mut stage = "arguments";
    match run(arguments, &mut stage) {
        Ok(result) => { println!("{result}"); 0 }
        Err(_) => {
            println!("{}", json!({
                "kind":"isolated_first_registered_proof_rustup_ab_withheld",
                "stage":stage, "formalAcceptance":false
            }));
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_stock_scope_plus_private_rustup_and_digest() {
        let digest = format!("sha256:{}", "a".repeat(64));
        let ident = "a".repeat(40);
        let argv = [
            "/candidate", &ident, &ident, &ident, &digest, &digest,
            "/owner/proof/verus", "/owner/proof", &digest, "/owner/rustup-bin/rustup", &digest,
        ];
        assert!(parse_ab_arguments(argv.into_iter().map(Into::into)).is_ok());
        for index in 0..argv.len() {
            let mut short = argv.to_vec();
            short.remove(index);
            assert!(parse_ab_arguments(short.into_iter().map(Into::into)).is_err());
        }
        assert!(parse_ab_arguments(argv.into_iter().chain(["extra"]).map(Into::into)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn separates_missing_launcher_toolchain_loader_and_result() {
        use std::os::unix::process::ExitStatusExt;
        let observation = |code: i32, stdout: &str, stderr: &str| Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(), stderr: stderr.as_bytes().to_vec(),
        };
        assert_eq!(classify(&observation(128, "", "verus: rustup not found, or not executable\nerror: failed to execute rust_verify")), "launcher_rustup_missing");
        assert_eq!(classify(&observation(1, "", "error: toolchain 'x' is not installed")), "pinned_toolchain_not_visible");
        assert_eq!(classify(&observation(127, "", "error while loading shared libraries")), "dynamic_loader_failure");
        assert_eq!(classify(&observation(1, "", "failed to execute z3")), "solver_failure");
        assert_eq!(classify(&observation(1, r#"{"verification-results":{"is-verifying-entire-crate":true,"errors":1}}"#, "")), "registered_proof_validation_rejected");
        assert_eq!(classify(&observation(1, "", "verus: rustup not found, or not executable")), "launcher_without_verification_json");
    }
}
