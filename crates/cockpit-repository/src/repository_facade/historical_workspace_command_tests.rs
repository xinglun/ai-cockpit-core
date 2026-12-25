use super::*;

#[test]
fn one_manifest_covers_two_exact_workspace_commands_but_no_forged_argv() {
    let declarations = [
        cockpit_protocol::VerificationDeclaration::Legacy("cargo clippy --workspace".into()),
        cockpit_protocol::VerificationDeclaration::Legacy("cargo test --workspace".into()),
    ];
    let manifest = cockpit_verification::VerificationCoverageManifest {
        schema_version: 1,
        source_program: "cargo".into(),
        source_args: vec!["clippy".into(), "--workspace".into()],
        planning_program: "cargo".into(),
        planning_args: Vec::new(),
        planning_processes_spawned: 0,
        metadata_digest: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            .into(),
        workspace_members: vec!["a".into(), "b".into()],
        node_ids: Vec::new(),
        command_digests: Vec::new(),
    };
    let mut owned = BTreeMap::from([
        (
            "project-command-0-package-a",
            serde_json::json!({"program":"cargo","args":["clippy","--package","a"]}),
        ),
        (
            "project-command-0-package-b",
            serde_json::json!({"program":"cargo","args":["clippy","--package","b"]}),
        ),
        (
            "project-command-1-package-a",
            serde_json::json!({"program":"cargo","args":["test","--package","a"]}),
        ),
        (
            "project-command-1-package-b",
            serde_json::json!({"program":"cargo","args":["test","--package","b"]}),
        ),
    ]);
    let covers = |owned: &BTreeMap<&str, serde_json::Value>,
                  manifest: &cockpit_verification::VerificationCoverageManifest| {
        let commands = owned.iter().map(|(id, value)| (*id, value)).collect();
        historical_commands_cover_declarations(&declarations, Some(manifest), &commands)
    };
    assert!(covers(&owned, &manifest));
    owned.get_mut("project-command-1-package-a").unwrap()["args"] =
        serde_json::json!(["test", "--package", "a", "--nocapture"]);
    assert!(!covers(&owned, &manifest));
    owned.get_mut("project-command-1-package-a").unwrap()["args"] =
        serde_json::json!(["test", "--package", "a"]);
    let mut unrelated_manifest = manifest.clone();
    unrelated_manifest.source_args = vec!["build".into(), "--workspace".into()];
    assert!(!covers(&owned, &unrelated_manifest));
    owned.remove("project-command-1-package-b");
    assert!(!covers(&owned, &manifest));
}
