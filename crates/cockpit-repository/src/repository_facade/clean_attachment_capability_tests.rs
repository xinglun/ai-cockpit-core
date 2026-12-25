#[test]
fn production_attachment_advertises_coordination_and_parallel() {
    let directory = tempfile::tempdir().expect("temporary repository");
    let root = directory.path().canonicalize().expect("canonical root");
    for arguments in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(arguments)
                .current_dir(&root)
                .status()
                .expect("git fixture")
                .success()
        );
    }
    super::attach(&root).expect("production attachment");
    let manifest: cockpit_protocol::AgentInterfaceManifest = serde_json::from_slice(
        &std::fs::read(root.join(".ai/agent-interface.json")).expect("generated manifest"),
    )
    .expect("strict manifest");
    for capability in ["work-item-coordination", "work-item-parallel"] {
        assert!(
            manifest
                .capabilities
                .iter()
                .any(|value| value == capability),
            "missing {capability}"
        );
    }
}
