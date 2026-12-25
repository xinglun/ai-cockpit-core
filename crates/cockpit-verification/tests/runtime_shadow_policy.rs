use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const RELATIVE_SOURCE: &str =
    "crates/cockpit-verification/src/bin/cockpit-runtime-shadow-policy.rs";
const SOURCE: &[u8] = include_bytes!("../src/bin/cockpit-runtime-shadow-policy.rs");

fn run(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-runtime-shadow-policy"))
        .arg(root)
        .env("PATH", "")
        .output()
        .unwrap()
}

#[test]
fn policy_requires_exact_bound_source_without_interpreters() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join(RELATIVE_SOURCE);
    fs::create_dir_all(source.parent().unwrap()).unwrap();

    let missing = run(fixture.path());
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    fs::write(&source, SOURCE).unwrap();
    let passing = run(fixture.path());
    assert!(passing.status.success(), "{passing:?}");
    assert_eq!(passing.stdout, b"Runtime shadow harness policy passed\n");
    assert!(passing.stderr.is_empty());

    let source_text = std::str::from_utf8(SOURCE).unwrap();
    for (from, to) in [
        ("verified_route_build", "unbound_build"),
        ("ai-cockpit.sha256", "unbound.sha256"),
        ("delegated_to_quality_gate", "claimed_by_runtime"),
        ("git", "env"),
    ] {
        let changed = source_text.replacen(from, to, 1);
        assert_ne!(changed, source_text);
        fs::write(&source, changed).unwrap();
        let output = run(fixture.path());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("does not match the pinned policy checker")
        );
    }

    #[cfg(unix)]
    {
        let same_bytes = fixture.path().join("redirected.rs");
        fs::write(&same_bytes, SOURCE).unwrap();
        fs::remove_file(&source).unwrap();
        std::os::unix::fs::symlink(same_bytes, source).unwrap();
        let output = run(fixture.path());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    }
}

#[test]
fn execution_rejects_other_tag_before_output_or_transport() {
    let fixture = tempfile::tempdir().unwrap();
    let destination = fixture.path().join("receipt.json");
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-runtime-shadow-policy"))
        .args(["--execute"])
        .arg(fixture.path())
        .arg(&destination)
        .env("AI_COCKPIT_RUNTIME_TAG", "v9.0.0-synthetic")
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("explicit historical Runtime tags are unsupported")
    );
    assert!(!destination.exists());
}

#[test]
fn execution_requires_bound_source_before_transport() {
    if !(std::env::consts::OS == "linux" && std::env::consts::ARCH == "x86_64"
        || std::env::consts::OS == "macos"
            && matches!(std::env::consts::ARCH, "aarch64" | "x86_64"))
    {
        return;
    }
    let fixture = tempfile::tempdir().unwrap();
    let destination = fixture.path().join("receipt.json");
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-runtime-shadow-policy"))
        .arg("--execute")
        .arg(fixture.path())
        .arg(&destination)
        .env_remove("AI_COCKPIT_RUNTIME_TAG")
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("does not match the pinned policy checker")
    );
    assert!(!destination.exists());
}
