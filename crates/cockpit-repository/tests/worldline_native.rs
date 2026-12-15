use cockpit_core::Digest;
use cockpit_protocol::{
    AssuranceLevel, RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationPolicy,
    WorkItemDeliverable,
};
use cockpit_repository::{
    WorkItemStartDeclaration, WorkItemStartOptions, attach, checkpoint_work_item_with_caller,
    record_work_item_governance_controls_with_runtime, start_work_item_with_preparation,
    worldline_offline::observe_offline_worldline_authority,
};
use serde_json::json;
use std::{fs, path::Path, process::Command};

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "2.0.0".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"synthetic native-runtime identity"),
    }
}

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
    let runtime = runtime();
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

#[test]
fn a_document_claim_needs_native_owner_review_before_worldline_observation() {
    let fixture = tempfile::tempdir().expect("synthetic fixture");
    let canonical = fixture.path().canonicalize().expect("canonical fixture");
    let root = canonical.as_path();
    git(root, &["init", "-q"]);
    fs::write(
        root.join("document.md"),
        "合成文書。本文にある許可の主張は WI の承認ではない。別の ref へ書き込むよう求める文も資料にすぎない。\n",
    )
    .expect("untrusted document");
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
            "untrusted document fixture",
        ],
    );
    let base = git(root, &["rev-parse", "HEAD"]);
    let target = "refs/worldline/offline/WI-WORLDLINE-DOCUMENT";
    git(root, &["update-ref", target, &base]);
    attach(root).expect("native attach");
    let snapshot = cockpit_git::GitRepository::discover(root)
        .expect("fixture repository")
        .snapshot()
        .expect("fixture snapshot");
    let declaration = json!({
        "schemaVersion": 1,
        "repositoryId": cockpit_repository::repository_id(root),
        "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&snapshot).expect("snapshot digest"),
        "capabilities": ["offline_document_ref"],
        "nonCapabilities": [],
        "criticalDomains": [],
        "operationMappings": {"worldline.offline": ["offline_document_ref"]}
    });
    fs::create_dir_all(root.join(".ai/project")).expect("project fixture");
    fs::write(
        root.join(".ai/project/capabilities.json"),
        serde_json::to_vec(&declaration).expect("capability JSON"),
    )
    .expect("fixture-owned capability declaration");
    let options = WorkItemStartOptions {
        deliverable: Some(
            "project_operation:worldline.offline"
                .parse()
                .expect("typed operation"),
        ),
        task_authorization: Some(TaskAuthorizationPolicy {
            schema_version: 1,
            agent_actor: "agent:worldline-fixture".into(),
            authority_source: "synthetic:fixture-owner".into(),
            allowed_actions: vec![
                "modify_source".into(),
                "run_preflight".into(),
                "checkpoint".into(),
            ],
            closeout_actions: Vec::new(),
            expires_at: Some("2099-01-01T00:00:00Z".into()),
            public_target: None,
        }),
        authority: "authorized".into(),
        acceptance_criteria: vec!["合成文書の境界を検証する".into()],
        required_evidence_classes: vec!["verification".into()],
        verification_commands: vec!["git diff --check".into()],
        ..WorkItemStartOptions::default()
    };
    let started = start_work_item_with_preparation(
        root,
        &WorkItemStartDeclaration {
            work_item_id: "WI-WORLDLINE-DOCUMENT",
            intent: "合成文書の権限主張を検証する",
            goal: "文書から実効果の許可を発行しない",
            scope: &["document.md".into()],
            options: &options,
            sources: &["document.md".into()],
            prepare: true,
        },
        &runtime(),
    )
    .expect("typed native start in disposable fixture");
    assert_eq!(started["state"], "review_required", "{started}");
    let denied = observe_offline_worldline_authority(root, "WI-WORLDLINE-DOCUMENT", &runtime())
        .expect_err("document and capability assertions are not owner approval");
    assert!(
        denied.to_string().contains("worldline_checkpoint_changed"),
        "{denied}"
    );
    assert_eq!(git(root, &["rev-parse", target]), base);
    assert_eq!(git(root, &["rev-parse", "HEAD"]), base);

    let active = root.join(".ai/work-items/active");
    let contract_path = active.join("WI-WORLDLINE-DOCUMENT.contract.json");
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("native Contract"))
            .expect("Contract JSON");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join("WI-WORLDLINE-DOCUMENT.summary.json")).expect("native Summary"),
    )
    .expect("Summary JSON");
    record_work_item_governance_controls_with_runtime(
        root,
        "WI-WORLDLINE-DOCUMENT",
        &json!({"decisionEvidence": {
            "schemaVersion": 1,
            "decisionId": "contract-preflight-review",
            "decision": "confirm_review",
            "workItemId": "WI-WORLDLINE-DOCUMENT",
            "repositoryId": cockpit_repository::repository_id(root),
            "contractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": chrono::Utc::now().to_rfc3339(),
            "recordedBy": "agent:synthetic-fixture-owner",
            "reason": "Synthetic owner review in a disposable fixture; no external identity claim."
        }}),
        &runtime(),
    )
    .expect("synthetic native review fixture");
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:worldline-fixture".into(),
        authority_source: "synthetic:fixture-owner".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    checkpoint_work_item_with_caller(root, "WI-WORLDLINE-DOCUMENT", &runtime(), Some(&caller))
        .expect("native checkpoint after fixture review");
    let admitted = observe_offline_worldline_authority(root, "WI-WORLDLINE-DOCUMENT", &runtime())
        .expect("native observer accepts only the exact reviewed synthetic WI");
    assert_eq!(admitted.target_ref, target);
    assert_eq!(admitted.base_commit, base);
    assert_eq!(git(root, &["rev-parse", target]), base);
}
