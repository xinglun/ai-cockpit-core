use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn compile(root: &Path, source: &Path, output: &Path) {
    let result = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .current_dir(root)
        .args(["--edition=2024", "-D", "warnings"])
        .arg(source)
        .arg("-o")
        .arg(output)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
}

fn put(root: &Path, name: &str, contents: &str) {
    let destination = root.join(name);
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::write(destination, contents).unwrap();
}

#[test]
fn mac_owner_cleanup_adapter_executes_the_exact_ignored_native_case() {
    let fixture = tempfile::tempdir().unwrap();
    let workspace = fixture.path();
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let executable =
        |name| -> PathBuf { workspace.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)) };
    let adapter = executable("workflow-tools");
    compile(root, Path::new("tests/ci/workflow-tools.rs"), &adapter);
    put(
        workspace,
        "forward.rs",
        r#"fn main() {
    let mut args = std::env::args_os().skip(1);
    let action = args.next().unwrap();
    if action == "verify-macos-cleanup-cli" {
        assert!(std::path::Path::new("target/debug/ai-cockpit").with_extension(std::env::consts::EXE_EXTENSION).is_file());
        std::fs::write("sealed-check-called", b"checked").unwrap();
        return;
    }
    assert_eq!(action, "check-command");
    assert_eq!(args.next().unwrap(), "--");
    let cargo = args.next().unwrap();
    assert_eq!(cargo, "cargo");
    let action = args.next().unwrap();
    assert_eq!(action, "test", "late cleanup must not rebuild its CLI");
    let status = std::process::Command::new(cargo)
        .arg(action)
        .args(args)
        .status()
        .unwrap();
    std::process::exit(status.code().unwrap_or(1));
}"#,
    );
    let forward = executable("forward");
    compile(workspace, Path::new("forward.rs"), &forward);

    put(
        workspace,
        "Cargo.toml",
        "[workspace]\nmembers = [\"cli\", \"verification\"]\nresolver = \"3\"\n",
    );
    for (path, name) in [
        ("cli", "cockpit-cli"),
        ("verification", "cockpit-verification"),
    ] {
        put(
            workspace,
            &format!("{path}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n"),
        );
    }
    put(workspace, "cli/src/bin/ai-cockpit.rs", "fn main() {}\n");
    put(
        workspace,
        "verification/src/lib.rs",
        r#"#[cfg(test)]
mod retained_owner_cleanup_tests {
    #[test]
    #[ignore]
    fn independent_cli_requests_cleanup_from_real_owner() {
        let cli = std::path::PathBuf::from(std::env::var_os("AI_COCKPIT_TEST_CLI").unwrap());
        let workspace = std::path::PathBuf::from(std::env::var_os("GITHUB_WORKSPACE").unwrap());
        let observer = std::path::PathBuf::from(std::env::var_os("AI_COCKPIT_PROCESS_OBSERVER_LOCK").unwrap());
        assert_eq!(observer, workspace.join("nested-process-observer.lock"));
        assert_eq!(cli.file_name().unwrap(), "ai-cockpit");
        assert!(cli.with_extension(std::env::consts::EXE_EXTENSION).is_file());
        std::fs::write(std::env::var_os("CLEANUP_CASE_PROOF").unwrap(), b"exact ignored test ran").unwrap();
    }
    #[test]
    #[ignore]
    fn independent_cli_requests_cleanup_from_real_owner_unrelated() {
        panic!("unrelated ignored case must not run");
    }
}"#,
    );
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(workspace)
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let build = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
        ])
        .current_dir(workspace)
        .env("CARGO_TARGET_DIR", workspace.join("target"))
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let proof = workspace.join("proof");
    let result = Command::new(&adapter)
        .arg("mac-cleanup")
        .current_dir(workspace)
        .env("CI_MAC_WARNING_RUNNER", forward)
        .env("GITHUB_WORKSPACE", workspace)
        .env("CARGO_TARGET_DIR", workspace.join("target"))
        .env(
            "AI_COCKPIT_PROCESS_OBSERVER_LOCK",
            workspace.join("nested-process-observer.lock"),
        )
        .env("CARGO_NET_OFFLINE", "true")
        .env("CLEANUP_CASE_PROOF", &proof)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "cleanup adapter failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read(proof).unwrap(), b"exact ignored test ran");
    assert_eq!(
        fs::read(workspace.join("sealed-check-called")).unwrap(),
        b"checked"
    );
}

#[cfg(unix)]
#[test]
fn mac_role_scratch_canonicalizes_tmp_before_native_tests() {
    let fixture = tempfile::tempdir().unwrap();
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let executable = fixture.path().join("workflow-tools-tests");
    let compiled = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .current_dir(root)
        .args([
            "--edition=2024",
            "-D",
            "warnings",
            "--test",
            "tests/ci/workflow-tools.rs",
        ])
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(compiled.status.success(), "{compiled:?}");
    let result = Command::new(executable)
        .args([
            "--exact",
            "mac_parallel::tests::local_mac_role_scratch_resolves_system_tmp_alias",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{result:?}"
    );
}
