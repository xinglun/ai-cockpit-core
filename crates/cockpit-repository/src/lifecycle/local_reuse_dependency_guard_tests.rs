use super::*;
#[test]
fn actual_dependency_graph_success_is_not_upstream_reuse_proof() {
    use cockpit_verification::{VerificationCommand, VerificationReusePolicy, execute_bounded};

    let fixture = tempfile::tempdir().expect("native dependency fixture directory");
    let source = fixture.path().join("graph_node.rs");
    let executable = fixture.path().join("graph_node");
    fs::write(
        &source,
        r#"fn main() {
match std::env::args().nth(1).as_deref() {
    Some("upstream") => print!("upstream"),
    Some("target") => print!("target"),
    _ => std::process::exit(2),
}
}
"#,
    )
    .expect("write native graph fixture");
    let compilation =
        std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args([
                "--edition=2024",
                "--crate-name",
                "cockpit_dependency_graph_fixture",
            ])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .current_dir(fixture.path())
            .output()
            .expect("compile native graph fixture");
    assert!(compilation.status.success(), "{compilation:?}");
    let program = executable.to_str().expect("UTF-8 graph fixture path");
    let upstream = VerificationCommand::new(
        "upstream",
        program,
        vec!["upstream".into()],
        VerificationReusePolicy::NeverReuse,
    )
    .with_cleared_environment()
    .with_timeout_seconds(3);
    let target = VerificationCommand::new(
        "target",
        program,
        vec!["target".into()],
        VerificationReusePolicy::NeverReuse,
    )
    .with_cleared_environment()
    .with_dependencies(vec!["upstream".into()])
    .with_timeout_seconds(3);
    let same = target.input_identity();
    let candidate = target.input_identity();
    assert_eq!(same, candidate);
    let receipt =
        execute_bounded(vec![upstream, target], 1).expect("real bounded dependency execution");
    assert!(receipt.passed);
    assert_eq!(receipt.processes_spawned, 2);
    assert_eq!(receipt.execution_records.len(), 2);
    assert!(
        receipt
            .execution_records
            .iter()
            .all(|r| r.spawned && r.exit_code == Some(0) && !r.timed_out)
    );
    assert!(!local_dependency_reuse_supported(
        &serde_json::to_value(same).unwrap()
    ));
    for unsupported in [
        serde_json::json!({}),
        serde_json::json!({"dependencies":null}),
        serde_json::json!({"dependencies":"unknown"}),
    ] {
        assert!(!local_dependency_reuse_supported(&unsupported));
    }
    assert!(
        !local_dependency_reuse_supported(&serde_json::to_value(candidate).unwrap()),
        "equal upstream IDs are not a complete physical dependency proof"
    );
}
