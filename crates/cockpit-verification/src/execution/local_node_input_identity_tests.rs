use super::*;
fn command() -> VerificationCommand {
    VerificationCommand::new(
        "canonical",
        "program",
        vec!["argument".into()],
        VerificationReusePolicy::NeverReuse,
    )
    .with_cleared_environment()
    .with_environment(vec![
        ("FIRST".into(), "private-value-never-serialized".into()),
        ("SECOND".into(), "two".into()),
    ])
    .with_current_dir(std::env::temp_dir())
    .with_timeout_seconds(37)
}
#[test]
fn local_node_input_preserves_every_execution_dimension_without_raw_environment() {
    let base = command();
    let identity = base.input_identity();
    let encoded = serde_json::to_string(&identity).unwrap();
    assert!(!encoded.contains("private-value-never-serialized"));
    for changed in [
        command().with_timeout_seconds(38),
        command().with_resource_weight(2),
        command().with_current_dir("other"),
        command().with_dependencies(vec!["upstream".into()]),
        command().with_environment(vec![
            ("FIRST".into(), "changed".into()),
            ("SECOND".into(), "two".into()),
        ]),
        command().with_environment(vec![
            ("SECOND".into(), "two".into()),
            ("FIRST".into(), "private-value-never-serialized".into()),
        ]),
    ] {
        assert_ne!(changed.input_identity(), identity);
    }
    let mut inherited = command();
    inherited.clear_environment = false;
    assert_ne!(inherited.input_identity(), identity);
    let mut alias = command();
    alias.id = "other-node".into();
    assert_eq!(
        alias.input_identity(),
        identity,
        "node association is not physical input identity"
    );
}
