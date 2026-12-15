use cockpit_core::Digest;
use cockpit_protocol::{RuntimeContext, WorkItemDeliverable};
use cockpit_repository::{
    WorkItemStartDeclaration, WorkItemStartOptions, attach, start_work_item_with_preparation,
    worldline_offline::observe_offline_worldline_authority,
};
use serde_json::json;
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("Git starts");
    assert!(
        output.status.success(),
        "Git {:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("Git UTF-8")
        .trim()
        .into()
}

#[test]
fn ordinary_native_work_item_never_authorizes_an_offline_ref_effect() {
    let fixture = tempfile::tempdir().expect("synthetic fixture");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    fs::write(root.join("document.md"), "original\n").expect("synthetic document");
    git(root, &["add", "document.md"]);
    git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture base",
        ],
    );
    let base = git(root, &["rev-parse", "HEAD"]);
    let target = "refs/worldline/offline/WI-WORLDLINE-NEGATIVE";
    git(root, &["update-ref", target, &base]);
    attach(root).expect("native attach");
    let runtime = RuntimeContext {
        runtime_version: "2.0.0".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"synthetic native-runtime identity"),
    };
    let options = WorkItemStartOptions {
        deliverable: Some(WorkItemDeliverable::RepositoryWork),
        authority: "authorized".into(),
        acceptance_criteria: vec!["合成文書を検証する".into()],
        required_evidence_classes: vec!["verification".into()],
        verification_commands: vec!["git diff --check".into()],
        ..WorkItemStartOptions::default()
    };
    let started = start_work_item_with_preparation(
        root,
        &WorkItemStartDeclaration {
            work_item_id: "WI-WORLDLINE-NEGATIVE",
            intent: "合成文書の通常 WI を開工する",
            goal: "通常 WI を Worldline 効果へ転用しない",
            scope: &["document.md".into()],
            options: &options,
            sources: &[],
            prepare: true,
        },
        &runtime,
    )
    .expect("native ordinary start");
    assert_eq!(started["state"], "checkpointed", "{started}");
    let denied = observe_offline_worldline_authority(root, "WI-WORLDLINE-NEGATIVE", &runtime)
        .expect_err("ordinary WI must not grant Worldline effect");
    assert!(
        denied
            .to_string()
            .contains("worldline_operation_not_declared"),
        "{denied}"
    );
    assert_eq!(git(root, &["rev-parse", target]), base);

    let contract_path = root.join(".ai/work-items/active/WI-WORLDLINE-NEGATIVE.contract.json");
    let mut tampered: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("native Contract"))
            .expect("Contract JSON");
    tampered["requestedOperation"] = json!("worldline.offline");
    fs::write(&contract_path, serde_json::to_vec(&tampered).expect("JSON"))
        .expect("adversarial Contract edit in fixture");
    let denied = observe_offline_worldline_authority(root, "WI-WORLDLINE-NEGATIVE", &runtime)
        .expect_err("an unreviewed Contract edit cannot grant an offline effect");
    assert!(
        denied.to_string().contains("worldline_checkpoint_changed"),
        "{denied}"
    );
    assert_eq!(git(root, &["rev-parse", target]), base);
}
