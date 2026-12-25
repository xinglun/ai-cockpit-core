use std::process::{Command, Stdio};

fn cli(command: &str) -> Command {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    child.arg(command).stdin(Stdio::null());
    child
}

#[test]
fn reserved_unenrolled_cli_entry_never_reaches_public_parsing_or_a_writer() {
    let fixture = tempfile::tempdir().expect("isolated fixture");
    let marker = fixture.path().join("release-handoff");
    let denied = cli("__write-release-lifecycle-handoff-unenrolled")
        .arg(&marker)
        .current_dir(fixture.path())
        .output()
        .expect("launch real CLI");
    assert_eq!(denied.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&denied.stderr).trim(),
        "unregistered internal command"
    );
    assert!(denied.stdout.is_empty());
    assert!(!marker.exists());
    assert_eq!(std::fs::read_dir(fixture.path()).unwrap().count(), 0);

    let known = cli("__write-release-lifecycle-handoff")
        .arg(&marker)
        .current_dir(fixture.path())
        .output()
        .expect("launch enrolled writer with invalid arguments");
    assert_eq!(known.status.code(), Some(64));
    assert!(
        String::from_utf8_lossy(&known.stderr)
            .contains("unexpected release lifecycle handoff arguments")
    );
    assert_eq!(std::fs::read_dir(fixture.path()).unwrap().count(), 0);
}

#[test]
fn pre_clap_dispatch_preserves_public_and_hidden_help_boundaries() {
    let public = cli("help")
        .arg("verify-managed")
        .output()
        .expect("public managed command help");
    assert!(public.status.success());
    let help = String::from_utf8_lossy(&public.stdout);
    assert!(help.contains("verify-managed"));
    assert!(!help.contains("__verification-supervisor"));
    assert!(!help.contains("__composition-supervisor"));

    let hidden = cli("__public-cli-reference")
        .args(["--language", "en"])
        .output()
        .expect("generated public CLI reference");
    assert!(
        hidden.status.success(),
        "hidden public reference: {hidden:?}"
    );
    assert!(!hidden.stdout.is_empty());
}
