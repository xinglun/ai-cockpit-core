use super::{
    AmendmentFailpoint, ContractAmendmentReceipt, Value, WorkItemStartOptions,
    amend_work_item_contract, amend_work_item_contract_with_runtime, checkpoint_repository,
    checkpoint_work_item, fs, git, json, material_profile_amendment_fixture, preflight_work_item,
    read_json, read_work_item_contract_amendments, repository, set_amendment_failpoint,
    start_checkpointed, start_work_item_with_options,
};

#[test]
fn resource_binding_rejects_new_review_without_new_preflight() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary = read_json(&summary_path);
    let mut forged = summary["decisionEvidence"].clone();
    forged["contractDigest"] = json!(crate::contract_digest(&contract_path).unwrap());
    forged["recordedAt"] = json!((chrono::Utc::now() + chrono::Duration::seconds(2)).to_rfc3339());
    let digest = super::super::record_digest(&forged, root).unwrap();
    let fake = root.join(format!(
        ".ai/decisions/{id}.preflight-review.{}.json",
        digest.to_string().trim_start_matches("sha256:")
    ));
    fs::write(fake, serde_json::to_vec(&forged).unwrap()).unwrap();
    summary["decisionEvidence"] = forged;
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    super::super::read_work_item_contract_amendments(root, id)
        .expect_err("old preflight must not authorize new review");
}

#[test]
fn resource_binding_rejects_forged_preflight_summary_and_review() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary = read_json(&summary_path);
    let mut forged = summary["decisionEvidence"].clone();
    forged["contractDigest"] = json!(crate::contract_digest(&contract_path).unwrap());
    forged["recordedAt"] = json!((chrono::Utc::now() + chrono::Duration::seconds(2)).to_rfc3339());
    let digest = super::super::record_digest(&forged, root).unwrap();
    let fake = root.join(format!(
        ".ai/decisions/{id}.preflight-review.{}.json",
        digest.to_string().trim_start_matches("sha256:")
    ));
    fs::write(fake, serde_json::to_vec(&forged).unwrap()).unwrap();
    summary["preflightState"] = json!("yellow");
    summary["preflightContractDigest"] = json!(crate::contract_digest(&contract_path).unwrap());
    summary["preflightAt"] =
        json!((chrono::Utc::now() + chrono::Duration::seconds(1)).to_rfc3339());
    summary["decisionEvidence"] = forged;
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    super::super::read_work_item_contract_amendments(root, id)
        .expect_err("old preflight must not authorize new review");
}

#[test]
fn resource_binding_rejects_malformed_before_edit_without_writing() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary = read_json(&summary_path);
    summary["checkpointEvidence"][0]
        .as_object_mut()
        .unwrap()
        .remove("recordedAt");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    let before_contract = fs::read(&contract_path).unwrap();
    let before_summary = fs::read(&summary_path).unwrap();
    let prepared = super::super::amendment_record_path(root, id, 2, "prepared");
    crate::plan_resource_finalization(root, id, &context)
        .expect_err("invalid checkpoint must be rejected");
    assert_eq!(fs::read(&contract_path).unwrap(), before_contract);
    assert_eq!(fs::read(&summary_path).unwrap(), before_summary);
    assert!(!prepared.exists());
}

#[test]
fn resource_binding_rejects_before_finish_without_writing() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary = read_json(&summary_path);
    summary["checkpointEvidence"]
        .as_array_mut()
        .unwrap()
        .push(json!({"stage":"before_finish"}));
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    let before_contract = fs::read(&contract_path).unwrap();
    let before_summary = fs::read(&summary_path).unwrap();
    let prepared = super::super::amendment_record_path(root, id, 2, "prepared");
    crate::plan_resource_finalization(root, id, &context)
        .expect_err("invalid checkpoint must be rejected");
    assert_eq!(fs::read(&contract_path).unwrap(), before_contract);
    assert_eq!(fs::read(&summary_path).unwrap(), before_summary);
    assert!(!prepared.exists());
}

#[test]
fn resource_binding_rejects_malformed_checkpoint_before_any_write() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");

    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut malformed = read_json(&summary_path);
    malformed["checkpointCount"] = json!(null);
    fs::write(&summary_path, serde_json::to_vec(&malformed).unwrap()).unwrap();
    let before = fs::read(&contract_path).unwrap();
    crate::plan_resource_finalization(root, id, &context)
        .expect_err("invalid checkpoint must fail closed");
    assert_eq!(fs::read(&contract_path).unwrap(), before);
}

#[test]
fn resource_binding_rejects_invalid_runtime_before_any_write() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");

    let before = fs::read(&contract_path).unwrap();
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let summary_before = fs::read(&summary_path).unwrap();
    let journal_path = super::super::amendment_record_path(root, id, 2, "prepared");
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: " ".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"fixture"),
    };
    crate::plan_resource_finalization_with_runtime(root, id, &context, &runtime)
        .expect_err("invalid runtime must fail");
    assert_eq!(fs::read(&contract_path).unwrap(), before);
    assert_eq!(fs::read(&summary_path).unwrap(), summary_before);
    assert!(!journal_path.exists());
}

#[test]
fn resource_binding_idempotent_replay_rejects_tampered_contract() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let mut changed = read_json(&contract_path);
    changed["scope"]
        .as_array_mut()
        .unwrap()
        .push(json!("forged/**"));
    fs::write(&contract_path, serde_json::to_vec_pretty(&changed).unwrap()).unwrap();
    crate::plan_resource_finalization(root, id, &context)
        .expect_err("idempotence must not accept a broken Contract chain");
}

#[test]
fn resource_binding_rejects_rehashed_forged_owner_review() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let prep_path = super::super::amendment_record_path(root, id, 2, "prepared");
    let commit_path = super::super::amendment_record_path(root, id, 2, "committed");
    let mut prepared: super::super::PreparedRecord =
        super::super::read_typed_record(&prep_path).unwrap();
    prepared
        .prepared
        .resource_transition_owner_review
        .as_mut()
        .unwrap()
        .owner
        .reason = "forged reason".into();
    prepared.prepared_digest = super::super::record_digest(&prepared.prepared, &prep_path).unwrap();
    fs::write(&prep_path, serde_json::to_vec(&prepared).unwrap()).unwrap();
    let mut committed: super::super::CommittedRecord =
        super::super::read_typed_record(&commit_path).unwrap();
    committed.prepared_digest = prepared.prepared_digest.clone();
    fs::write(&commit_path, serde_json::to_vec(&committed).unwrap()).unwrap();
    super::super::read_work_item_contract_amendments(root, id)
        .expect_err("rehashed forged review must be rejected");
}

#[test]
fn resource_binding_rejects_forged_review_with_matching_new_receipt() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let prep_path = super::super::amendment_record_path(root, id, 2, "prepared");
    let commit_path = super::super::amendment_record_path(root, id, 2, "committed");
    let mut prepared: super::super::PreparedRecord =
        super::super::read_typed_record(&prep_path).unwrap();
    let review = prepared
        .prepared
        .resource_transition_owner_review
        .as_mut()
        .unwrap();
    review.owner.reason = "forged reason".into();
    let value = serde_json::to_value(&review.owner).unwrap();
    review.digest = super::super::record_digest(&value, root).unwrap();
    review.path = format!(
        ".ai/decisions/{id}.preflight-review.{}.json",
        review.digest.to_string().trim_start_matches("sha256:")
    );
    fs::write(root.join(&review.path), serde_json::to_vec(&value).unwrap()).unwrap();
    prepared.prepared_digest = super::super::record_digest(&prepared.prepared, &prep_path).unwrap();
    fs::write(&prep_path, serde_json::to_vec(&prepared).unwrap()).unwrap();
    let mut committed: super::super::CommittedRecord =
        super::super::read_typed_record(&commit_path).unwrap();
    committed.prepared_digest = prepared.prepared_digest.clone();
    fs::write(&commit_path, serde_json::to_vec(&committed).unwrap()).unwrap();
    super::super::read_work_item_contract_amendments(root, id)
        .expect_err("rehashed forged review must be rejected");
}

#[test]
fn resource_binding_rejects_later_committed_forged_receipt() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.contract-amendments"),
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor genuine resource transition",
        ],
    );
    let prep_path = super::super::amendment_record_path(root, id, 2, "prepared");
    let commit_path = super::super::amendment_record_path(root, id, 2, "committed");
    let mut prepared: super::super::PreparedRecord =
        super::super::read_typed_record(&prep_path).unwrap();
    let review = prepared
        .prepared
        .resource_transition_owner_review
        .as_mut()
        .unwrap();
    review.owner.reason = "forged reason".into();
    let value = serde_json::to_value(&review.owner).unwrap();
    review.digest = super::super::record_digest(&value, root).unwrap();
    review.path = format!(
        ".ai/decisions/{id}.preflight-review.{}.json",
        review.digest.to_string().trim_start_matches("sha256:")
    );
    fs::write(root.join(&review.path), serde_json::to_vec(&value).unwrap()).unwrap();
    git(root, &["add", "-f", "--", &review.path]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "later forged receipt",
        ],
    );
    prepared.prepared_digest = super::super::record_digest(&prepared.prepared, &prep_path).unwrap();
    fs::write(&prep_path, serde_json::to_vec(&prepared).unwrap()).unwrap();
    let mut committed: super::super::CommittedRecord =
        super::super::read_typed_record(&commit_path).unwrap();
    committed.prepared_digest = prepared.prepared_digest.clone();
    fs::write(&commit_path, serde_json::to_vec(&committed).unwrap()).unwrap();
    super::super::read_work_item_contract_amendments(root, id)
        .expect_err("rehashed forged review must be rejected");
}

#[test]
fn resource_binding_rejects_unreviewed_predecessor() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let before = fs::read(&contract_path).unwrap();
    crate::plan_resource_finalization(root, id, &context)
        .expect_err("old approval cannot authorize amended Contract");
    assert_eq!(fs::read(&contract_path).unwrap(), before);
}

#[test]
fn resource_binding_recovers_after_contract_write_interruption() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor synthetic owner review",
        ],
    );
    set_amendment_failpoint(AmendmentFailpoint::ContractReplaced);
    crate::plan_resource_finalization(root, id, &context).expect_err("injected interruption");
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let history = super::super::read_work_item_contract_amendments(root, id)
        .expect("replay recovered transaction");
    assert_eq!(history.len(), 2);
    let decision = preflight_work_item(root, &contract_path).expect("fresh preflight");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
}

#[test]
fn resource_binding_pending_rejects_wrong_pr_without_mutation() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor synthetic owner review",
        ],
    );
    set_amendment_failpoint(AmendmentFailpoint::ContractReplaced);
    crate::plan_resource_finalization(root, id, &context).expect_err("injected interruption");
    let contract_bytes = fs::read(&contract_path).expect("before wrong PR");
    let mut wrong = context.clone();
    wrong.pull_request = "https://github.com/example/fixture/pull/2".into();
    crate::plan_resource_finalization(root, id, &wrong).expect_err("wrong PR must fail");
    assert_eq!(fs::read(&contract_path).unwrap(), contract_bytes);
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let history = super::super::read_work_item_contract_amendments(root, id)
        .expect("replay recovered transaction");
    assert_eq!(history.len(), 2);
    let decision = preflight_work_item(root, &contract_path).expect("fresh preflight");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
}

#[test]
fn resource_binding_recovers_after_prepared_interruption() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor synthetic owner review",
        ],
    );
    set_amendment_failpoint(AmendmentFailpoint::Prepared);
    crate::plan_resource_finalization(root, id, &context).expect_err("injected interruption");
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let history = super::super::read_work_item_contract_amendments(root, id)
        .expect("replay recovered transaction");
    assert_eq!(history.len(), 2);
    let decision = preflight_work_item(root, &contract_path).expect("fresh preflight");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
}

#[test]
fn resource_binding_recovers_after_summaryprojected_interruption() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor synthetic owner review",
        ],
    );
    set_amendment_failpoint(AmendmentFailpoint::SummaryProjected);
    crate::plan_resource_finalization(root, id, &context).expect_err("injected interruption");
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let history = super::super::read_work_item_contract_amendments(root, id)
        .expect("replay recovered transaction");
    assert_eq!(history.len(), 2);
    let decision = preflight_work_item(root, &contract_path).expect("fresh preflight");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
}

#[test]
fn resource_binding_recovers_after_commitmarked_interruption() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor synthetic owner review",
        ],
    );
    set_amendment_failpoint(AmendmentFailpoint::CommitMarked);
    crate::plan_resource_finalization(root, id, &context).expect_err("injected interruption");
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let history = super::super::read_work_item_contract_amendments(root, id)
        .expect("replay recovered transaction");
    assert_eq!(history.len(), 2);
    let decision = preflight_work_item(root, &contract_path).expect("fresh preflight");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
}

#[test]
fn request_binding_rejects_unreviewed_or_otherwise_changed_resource_bridge() {
    for extra_change in [false, true] {
        let directory = checkpoint_repository();
        let root = directory.path();
        let id = "WI-RESOURCE-BIND-NEGATIVE";
        let contract_path = start_checkpointed(root, id);
        if extra_change {
            let mut contract = read_json(&contract_path);
            contract["goal"] = json!("unreviewed change before resource binding");
            fs::write(
                &contract_path,
                serde_json::to_vec_pretty(&contract).unwrap(),
            )
            .unwrap();
        }
        let context = cockpit_protocol::ResourceFinalizationContext {
            branch: "codex/fixture".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/fixture/pull/1".into(),
        };
        crate::set_resource_context_on_active_contract(root, id, &context)
            .expect("construct a legacy unjournaled binding fixture");
        if extra_change {
            preflight_work_item(root, &contract_path).expect("bound preflight");
            let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
            crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
                "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
                "workItemId": id, "repositoryId": crate::repository_id(root),
                "contractDigest": crate::contract_digest(&contract_path).unwrap(),
                "preflightDecisionDigest": approved["preflightDecisionDigest"],
                "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
                "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
                "reason": "fixture approval of exact changed Contract"
            }})).expect("record bound review");
        }
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "bounded fix",
        )
        .expect("native amendment");
        let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
        let digest = crate::contract_digest(&contract_path).unwrap();
        let available = super::super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed",
        )
        .expect("check negative bridge");
        if extra_change {
            assert!(!available, "non-resource changes must remain blocked");
        } else {
            assert!(
                available,
                "requesting fresh review is allowed even if old review is unavailable"
            );
            let pending =
                preflight_work_item(root, &contract_path).expect("request current review");
            assert_eq!(
                pending.review_state.as_deref(),
                Some("needs_human_confirmation")
            );
            assert_ne!(
                crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
                crate::governance_controls::PreflightDecisionEvidenceState::Valid
            );
        }
    }
}

#[test]
fn resource_binding_rejects_forged_initial_preflight_digest() {
    for extra_change in [false] {
        let directory = repository();
        let root = directory.path();
        let id = "WI-RESOURCE-BIND-NEGATIVE";
        git(root, &["config", "user.name", "Fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        git(
            root,
            &["commit", "--quiet", "--allow-empty", "-m", "fixture base"],
        );
        let contract_path = start_checkpointed(root, id);
        if extra_change {
            let mut contract = read_json(&contract_path);
            contract["goal"] = json!("unreviewed change before resource binding");
            fs::write(
                &contract_path,
                serde_json::to_vec_pretty(&contract).unwrap(),
            )
            .unwrap();
        }
        let context = cockpit_protocol::ResourceFinalizationContext {
            branch: "codex/fixture".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/fixture/pull/1".into(),
        };
        if extra_change {
            let before = fs::read(&contract_path).unwrap();
            crate::plan_resource_finalization(root, id, &context)
                .expect_err("unreviewed unrelated change must fail before binding");
            assert_eq!(fs::read(&contract_path).unwrap(), before);
            continue;
        }

        let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
        let mut summary = read_json(&summary_path);
        summary["preflightDecisionDigest"] = json!(format!("sha256:{}", "a".repeat(64)));
        fs::write(&summary_path, serde_json::to_vec(&summary).unwrap()).unwrap();
        let before = fs::read(&contract_path).unwrap();
        crate::plan_resource_finalization(root, id, &context)
            .expect_err("forged preflight digest must fail");
        assert_eq!(fs::read(&contract_path).unwrap(), before);
    }
}

#[test]
fn request_binding_rejects_a_rehashed_discontinuous_contract_chain() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-REVIEW-CONTRACT-CHAIN";
    let contract = start_checkpointed(root, id);
    for path in ["first/**", "second/**"] {
        amend_work_item_contract(root, id, &json!({"scopeAppend":[path]}), path)
            .expect("native amendment");
    }
    let native_summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let native_digest = crate::contract_digest(&contract).expect("current native digest");
    let native_history = read_work_item_contract_amendments(root, id).expect("native history");
    assert_ne!(
        native_history[0].previous_contract_digest,
        native_history[1].previous_contract_digest
    );
    assert!(
        super::super::current_amendment_review_request_available(
            root,
            id,
            &native_digest,
            &native_summary,
            "checkpointed"
        )
        .expect("two consecutive native amendments remain eligible")
    );
    let prepared_path = super::super::amendment_record_path(root, id, 1, "prepared");
    let committed_path = super::super::amendment_record_path(root, id, 1, "committed");
    let mut prepared: super::super::PreparedRecord =
        super::super::read_typed_record(&prepared_path).expect("prepared");
    let mut committed: super::super::CommittedRecord =
        super::super::read_typed_record(&committed_path).expect("committed");
    prepared.prepared.request.changes[0].value = Some(json!("fork/**"));
    let derived = super::super::apply_typed_amendment(
        &prepared.prepared.previous_contract,
        &prepared.prepared.request,
    )
    .expect("typed fork");
    prepared.prepared.new_contract =
        super::super::apply_runtime_capability_requirements(derived).expect("capabilities");
    prepared.prepared.request_digest =
        super::super::record_digest(&prepared.prepared.request, &prepared_path)
            .expect("request digest");
    prepared.prepared.new_contract_digest =
        super::super::record_digest(&prepared.prepared.new_contract, &prepared_path)
            .expect("Contract digest");
    prepared.prepared_digest =
        super::super::record_digest(&prepared.prepared, &prepared_path).expect("prepared digest");
    committed.prepared_digest = prepared.prepared_digest.clone();
    committed.receipt.request_digest = prepared.prepared.request_digest.clone();
    committed.receipt.new_contract_digest = prepared.prepared.new_contract_digest.clone();
    committed.receipt.changed_values = super::super::changed_values(
        &prepared.prepared.previous_contract,
        &prepared.prepared.new_contract,
        &prepared.prepared.request,
    )
    .expect("changed values");
    committed.receipt.journal_digest =
        super::super::journal_digest(&committed.receipt).expect("first journal digest");
    fs::write(
        &prepared_path,
        serde_json::to_vec(&prepared).expect("prepared JSON"),
    )
    .expect("isolated fork");
    fs::write(
        &committed_path,
        serde_json::to_vec(&committed).expect("committed JSON"),
    )
    .expect("isolated fork receipt");
    let second_prepared_path = super::super::amendment_record_path(root, id, 2, "prepared");
    let second_committed_path = super::super::amendment_record_path(root, id, 2, "committed");
    let mut second: super::super::PreparedRecord =
        super::super::read_typed_record(&second_prepared_path).expect("second prepared");
    let mut second_commit: super::super::CommittedRecord =
        super::super::read_typed_record(&second_committed_path).expect("second committed");
    second.prepared.previous_journal_digest = committed.receipt.journal_digest.clone();
    second.prepared_digest = super::super::record_digest(&second.prepared, &second_prepared_path)
        .expect("second prepared digest");
    second_commit.prepared_digest = second.prepared_digest.clone();
    second_commit.receipt.previous_journal_digest = committed.receipt.journal_digest;
    second_commit.receipt.journal_digest =
        super::super::journal_digest(&second_commit.receipt).expect("second journal digest");
    fs::write(
        &second_prepared_path,
        serde_json::to_vec(&second).expect("second prepared JSON"),
    )
    .expect("isolated link");
    fs::write(
        &second_committed_path,
        serde_json::to_vec(&second_commit).expect("second receipt JSON"),
    )
    .expect("isolated linked receipt");
    assert_eq!(
        read_work_item_contract_amendments(root, id)
            .expect("all native per-record and journal checks pass")
            .len(),
        2
    );
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract).expect("current Contract digest");
    let error = super::super::current_amendment_review_request_available(
        root,
        id,
        &digest,
        &summary,
        "checkpointed",
    )
    .expect_err("Contract transition discontinuity must be refused");
    assert!(error.to_string().contains("discontinuous"), "{error}");
    let history = read_work_item_contract_amendments(root, id).expect("retained resealed history");
    let error = super::super::legacy_activation_boundary(
        root,
        id,
        &history,
        &read_json(&contract),
        &summary,
    )
    .err()
    .expect("present-baseline recovery cannot excuse a post-checkpoint gap");
    assert!(error.to_string().contains("post-checkpoint"), "{error}");
    assert!(!super::super::recovery_directory(root, id).exists());
}

#[test]
fn finite_activation_policy_rejects_plan_expansion_and_non_exact_csv() {
    let before = json!({"state":"not_ready", "baseRevision":"old", "repositorySnapshotDigest":"old",
        "outOfScope":["first,second","third"], "scope":["bounded/**"], "authority":"authorized",
        "actor":"human:fixture", "acceptanceCriteria":["bounded"], "sources":["existing"]});
    let mut after = before.clone();
    after["state"] = json!("implementation_active");
    after["baseRevision"] = json!("new");
    after["repositorySnapshotDigest"] = json!("new");
    let forward =
        super::super::activation_differences(&before, &after, false).expect("three finite fields");
    assert_eq!(forward.len(), 3);
    for field in [
        "scope",
        "authority",
        "actor",
        "acceptanceCriteria",
        "sources",
    ] {
        let mut expanded = after.clone();
        expanded[field] = json!("expanded");
        assert!(
            super::super::activation_differences(&before, &expanded, true).is_err(),
            "{field}"
        );
    }
    after["outOfScope"] = json!(["first", "second", "third"]);
    assert!(super::super::activation_differences(&before, &after, false).is_err());
    let exact = super::super::activation_differences(&before, &after, true)
        .expect("exact separately reviewed legacy split");
    let csv = exact
        .iter()
        .find(|difference| difference.path == "/outOfScope")
        .expect("enumerated CSV");
    assert_eq!(csv.old_value, before["outOfScope"]);
    assert_eq!(csv.new_value, after["outOfScope"]);
    for invalid in [
        json!(["first", "third", "second"]),
        json!(["first", "second", "third", "extra"]),
        json!(["first,second", "third", "extra"]),
    ] {
        after["outOfScope"] = invalid;
        assert!(super::super::activation_differences(&before, &after, true).is_err());
    }
    let mut post_checkpoint = before.clone();
    post_checkpoint["state"] = json!("implementation_active");
    assert!(super::super::activation_differences(&post_checkpoint, &after, true).is_err());
}

#[test]
fn delegated_pending_recovery_rechecks_current_policy_before_more_writes() {
    for failpoint in [
        AmendmentFailpoint::Prepared,
        AmendmentFailpoint::ContractReplaced,
        AmendmentFailpoint::SummaryProjected,
    ] {
        let directory = checkpoint_repository();
        let root = directory.path();
        let id = "WI-DELEGATED-PENDING-POLICY";
        let runtime = cockpit_protocol::RuntimeContext {
            runtime_version: "1.0.1-test".into(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"isolated-pending-review-fixture"),
        };
        start_work_item_with_options(root, id, "synthetic interrupted delegation", "recheck current policy", &["**".into()], &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["preserve partial evidence without prohibited effects".into()],
            verification_commands: vec!["git diff --check".into()],
            development_review: Some(serde_json::from_value(json!({
                "schemaVersion":1,"reviewerActor":"agent:fixture","authoritySource":"user:synthetic-pending",
                "allowedChanges":["append_verification"],"preapprovedCommands":["git status --porcelain"]
            })).expect("typed fixture policy")),
            ..Default::default()
        }).expect("start");
        let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
        let summary = root.join(format!(".ai/work-items/active/{id}.summary.json"));
        crate::preflight_work_item_with_runtime(root, &contract, &runtime)
            .expect("owner preflight");
        let c = read_json(&contract);
        let s = read_json(&summary);
        crate::record_work_item_governance_controls_with_runtime(root, id, &json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":id,"repositoryId":crate::repository_id(root),"contractDigest":cockpit_protocol::digest_json(&c).expect("digest"),
            "preflightDecisionDigest":s["preflightDecisionDigest"],"repositorySnapshotDigest":s["preflightRepositorySnapshotDigest"],
            "recordedAt":"2026-10-23T00:00:00Z","recordedBy":"human:synthetic-fixture","reason":"isolated local provenance; no real identity authenticated"
        }}), &runtime).expect("synthetic owner receipt");
        crate::preflight_work_item_with_runtime(root, &contract, &runtime)
            .expect("reviewed preflight");
        checkpoint_work_item(root, id).expect("checkpoint");
        let request = json!({"schemaVersion":1,"changeId":"interrupted-technical-review","reason":"exact preapproved check",
            "expectedContractDigest":cockpit_protocol::digest_json(&c).expect("digest"),
            "changes":[{"path":"/verification","operation":"add","value":"git status --porcelain"}],
            "developmentReview":{"actor":"agent:fixture","authoritySource":"user:synthetic-pending","assurance":"self_declared",
                "operations":["review_development_amendment"],"policyRefs":[],"evidenceRefs":[]}
        });
        set_amendment_failpoint(failpoint);
        let error = crate::amend_work_item_contract_with_runtime(root, id, &request, "", &runtime)
            .expect_err("actual transaction interruption");
        assert!(
            error.to_string().contains("injected interruption"),
            "{error}"
        );
        let prepared = super::super::amendment_record_path(root, id, 1, "prepared");
        let before = [
            fs::read(&contract).expect("Contract"),
            fs::read(&summary).expect("Summary"),
            fs::read(&prepared).expect("prepared"),
        ];
        fs::write(root.join(".ai/policy.json"), serde_json::to_vec(&json!({"schemaVersion":1,"project":{
            "policyId":"now-human-required","layer":"project","rules":[{"operation":"modify_source","approvalMode":"single_authorized_human","requiredEvidence":[]}]
        }})).expect("policy JSON")).expect("synthetic stronger current policy");
        let error = crate::amend_work_item_contract_with_runtime(root, id, &request, "", &runtime)
            .expect_err("current policy must stop any further delegated writes");
        assert!(
            error
                .to_string()
                .contains("current human/provider/multi-party policy"),
            "{error}"
        );
        assert_eq!(fs::read(&contract).expect("Contract"), before[0]);
        assert_eq!(fs::read(&summary).expect("Summary"), before[1]);
        assert_eq!(
            fs::read(&prepared).expect("retained partial record"),
            before[2]
        );
        assert!(!super::super::amendment_record_path(root, id, 1, "committed").exists());
    }
}

#[test]
fn unrelated_request_does_not_finish_a_pending_amendment() {
    for (suffix, failpoint) in [
        ("PREPARED", AmendmentFailpoint::Prepared),
        ("CONTRACT", AmendmentFailpoint::ContractReplaced),
        ("SUMMARY", AmendmentFailpoint::SummaryProjected),
    ] {
        let directory = checkpoint_repository();
        let root = directory.path();
        let id = format!("WI-UNRELATED-PENDING-{suffix}");
        let contract_path = start_checkpointed(root, &id);
        let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
        let original = read_json(&contract_path);
        let request = json!({
            "schemaVersion":1, "changeId":"the-interrupted-request",
            "expectedContractDigest":cockpit_protocol::digest_json(&original).expect("digest"),
            "reason":"complete this exact fixture request only",
            "changes":[{"path":"/goal","operation":"set","value":"the interrupted plan"}]
        });
        set_amendment_failpoint(failpoint);
        amend_work_item_contract(root, &id, &request, "")
            .expect_err("fixture interrupts the exact transaction");
        let before_contract = fs::read(&contract_path).expect("current Contract");
        let before_summary = fs::read(&summary_path).expect("current Summary");
        let prepared_path = super::super::amendment_record_path(root, &id, 1, "prepared");
        let before_prepared = fs::read(&prepared_path).expect("prepared bytes");
        let current = read_json(&contract_path);
        let other = json!({
            "schemaVersion":1, "changeId":"a-different-request",
            "expectedContractDigest":cockpit_protocol::digest_json(&current).expect("digest"),
            "reason":"this request must not complete somebody else's transaction",
            "changes":[{"path":"/goal","operation":"set","value":"a different plan"}]
        });
        let error = amend_work_item_contract(root, &id, &other, "")
            .expect_err("an unrelated request must be rejected before any write");
        assert!(error.to_string().contains("unrelated pending"), "{error}");
        assert_eq!(fs::read(&contract_path).expect("Contract"), before_contract);
        assert_eq!(fs::read(&summary_path).expect("Summary"), before_summary);
        assert_eq!(fs::read(&prepared_path).expect("prepared"), before_prepared);
        assert!(!super::super::amendment_record_path(root, &id, 1, "committed").exists());
        assert!(read_work_item_contract_amendments(root, &id).is_err());
    }
}

#[test]
fn amendment_recovers_exactly_once_at_every_durable_boundary() {
    let cases = [
        ("PREPARED", AmendmentFailpoint::Prepared, false, false),
        (
            "CONTRACT_REPLACED",
            AmendmentFailpoint::ContractReplaced,
            true,
            false,
        ),
        (
            "SUMMARY_PROJECTED",
            AmendmentFailpoint::SummaryProjected,
            true,
            true,
        ),
        (
            "COMMIT_MARKED",
            AmendmentFailpoint::CommitMarked,
            true,
            true,
        ),
    ];

    for (suffix, failpoint, contract_replaced, summary_projected) in cases {
        let directory = checkpoint_repository();
        let root = directory.path();
        let work_item_id = format!("WI-AMENDMENT-RECOVERY-{suffix}");
        let contract_path = start_checkpointed(root, &work_item_id);
        let summary_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.summary.json"));
        let original_contract = read_json(&contract_path);
        let original_summary_bytes = fs::read(&summary_path).expect("summary bytes");
        let reason = "resume the same exact amendment after an interrupted write";
        let request = json!({
            "schemaVersion": 1,
            "changeId": format!("recover-{suffix}"),
            "expectedContractDigest": cockpit_protocol::digest_json(&original_contract)
                .expect("Contract digest"),
            "reason": reason,
            "changes": [{
                "path": "/goal",
                "operation": "replace",
                "value": "recover this exact planned change once"
            }]
        });

        set_amendment_failpoint(failpoint);
        let interruption = amend_work_item_contract(root, &work_item_id, &request, reason)
            .expect_err("selected durable boundary interrupts the first call");
        assert!(interruption.to_string().contains("injected interruption"));

        let current_contract = read_json(&contract_path);
        if contract_replaced {
            assert_eq!(
                current_contract["goal"],
                "recover this exact planned change once"
            );
        } else {
            assert_eq!(current_contract, original_contract);
        }
        let current_summary_bytes = fs::read(&summary_path).expect("current summary bytes");
        if summary_projected {
            assert_ne!(current_summary_bytes, original_summary_bytes);
        } else {
            assert_eq!(current_summary_bytes, original_summary_bytes);
        }

        let before_retry = read_work_item_contract_amendments(root, &work_item_id);
        if failpoint == AmendmentFailpoint::CommitMarked {
            assert_eq!(
                before_retry.expect("commit marker is fully visible").len(),
                1
            );
        } else {
            assert!(
                before_retry
                    .expect_err("uncommitted journal remains fail-closed")
                    .to_string()
                    .contains("unresolved Contract amendment transaction")
            );
        }

        let retried = amend_work_item_contract(root, &work_item_id, &request, reason)
            .expect("retry recovers or returns the already committed receipt");
        let history = read_work_item_contract_amendments(root, &work_item_id)
            .expect("recovered history validates");
        assert_eq!(history.len(), 1, "no duplicate receipt for {suffix}");
        let mut retried_receipt = retried;
        let retried_fields = retried_receipt
            .as_object_mut()
            .expect("amendment result is an object");
        retried_fields.remove("stage");
        retried_fields.remove("recorded");
        retried_fields.remove("contractHash");
        let retried_receipt: ContractAmendmentReceipt =
            serde_json::from_value(retried_receipt).expect("typed retry receipt");
        assert_eq!(history[0], retried_receipt);
        assert_eq!(history[0].sequence, 1);
        let journal_directory = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.contract-amendments"));
        assert!(journal_directory.join("00000001.prepared.json").is_file());
        assert!(journal_directory.join("00000001.committed.json").is_file());
        assert_eq!(
            fs::read_dir(journal_directory)
                .expect("journal directory")
                .count(),
            2,
            "exactly one prepared and one committed record for {suffix}"
        );
    }
}

#[test]
fn profile_transition_retries_exactly_once_after_durable_interruptions() {
    for (suffix, failpoint, contract_replaced, commit_written) in [
        ("PREPARED", AmendmentFailpoint::Prepared, false, false),
        (
            "CONTRACT_REPLACED",
            AmendmentFailpoint::ContractReplaced,
            true,
            false,
        ),
        (
            "COMMIT_MARKED",
            AmendmentFailpoint::CommitMarked,
            true,
            true,
        ),
    ] {
        let work_item_id = format!("WI-PROFILE-TRANSITION-{suffix}");
        let (
            directory,
            runtime,
            contract_path,
            summary_path,
            old_sidecar_path,
            old_sidecar_bytes,
            old_pointer,
            request,
        ) = material_profile_amendment_fixture(&work_item_id);
        let root = directory.path();
        let summary_before = fs::read(&summary_path).expect("Summary before interruption");
        let prepared_path = super::super::amendment_record_path(root, &work_item_id, 1, "prepared");
        let committed_path =
            super::super::amendment_record_path(root, &work_item_id, 1, "committed");

        set_amendment_failpoint(failpoint);
        let error =
            amend_work_item_contract_with_runtime(root, &work_item_id, &request, "", &runtime)
                .expect_err("failpoint interrupts the exact typed profile transition");
        assert!(
            error.to_string().contains("injected interruption"),
            "{error}"
        );
        assert!(prepared_path.is_file(), "prepared record survives {suffix}");
        let prepared_before_retry: Value = read_json(&prepared_path);
        let transition_before_retry =
            prepared_before_retry["prepared"]["materialReviewProfileTransition"].clone();
        assert!(
            !transition_before_retry.is_null(),
            "prepared transition survives interruption {suffix}"
        );
        assert_eq!(
            committed_path.is_file(),
            commit_written,
            "commit boundary {suffix}"
        );
        let contract = read_json(&contract_path);
        assert_eq!(
            contract["governanceProfile"]["materialInspectionReview"]["reviewerActor"],
            if contract_replaced {
                "agent:fixture-updated"
            } else {
                "agent:fixture"
            },
            "Contract state at interruption {suffix}"
        );
        if commit_written {
            assert_eq!(
                read_work_item_contract_amendments(root, &work_item_id)
                    .expect("commit-marked journal is complete")
                    .len(),
                1
            );
        } else {
            assert!(
                read_work_item_contract_amendments(root, &work_item_id)
                    .expect_err("uncommitted transition remains unreadable")
                    .to_string()
                    .contains("unresolved Contract amendment transaction")
            );
        }

        amend_work_item_contract_with_runtime(root, &work_item_id, &request, "", &runtime)
            .expect("retry resumes the same prepared transition");
        let history = read_work_item_contract_amendments(root, &work_item_id)
            .expect("recovered profile transition history");
        assert_eq!(history.len(), 1, "retry adds no duplicate for {suffix}");
        assert_eq!(history[0].sequence, 1);
        assert_eq!(
            history[0].change_id,
            request["changeId"].as_str().expect("changeId")
        );
        assert_eq!(
            history[0].material_review_profile_transition.as_ref(),
            Some(&transition_before_retry),
            "retry preserves the exact prepared transition payload {suffix}"
        );
        assert_eq!(
            fs::read(&old_sidecar_path).expect("old immutable receipt"),
            old_sidecar_bytes,
            "recovery never changes old receipt bytes {suffix}"
        );
        assert_eq!(
            fs::read(&summary_path).expect("Summary after retry"),
            summary_before,
            "uncheckpointed profile transition does not fabricate a receipt projection {suffix}"
        );
        let summary: Value = read_json(&summary_path);
        assert_eq!(summary["materialReviewReceipt"], old_pointer, "{suffix}");
    }
}

#[test]
fn committed_profile_transition_must_match_rehashed_prepared_payload() {
    let work_item_id = "WI-PROFILE-TRANSITION-PAYLOAD-MISMATCH";
    let (
        directory,
        runtime,
        _contract_path,
        summary_path,
        old_sidecar_path,
        old_sidecar_bytes,
        old_pointer,
        request,
    ) = material_profile_amendment_fixture(work_item_id);
    let root = directory.path();
    amend_work_item_contract_with_runtime(root, work_item_id, &request, "", &runtime)
        .expect("write a valid typed profile transition");

    let prepared_path = super::super::amendment_record_path(root, work_item_id, 1, "prepared");
    let committed_path = super::super::amendment_record_path(root, work_item_id, 1, "committed");
    let mut prepared: super::super::PreparedRecord =
        super::super::read_typed_record(&prepared_path).expect("prepared journal");
    let transition = prepared
        .prepared
        .material_review_profile_transition
        .as_mut()
        .expect("prepared transition");
    transition["nextRequest"]["requestDigest"] =
        json!(cockpit_core::Digest::sha256_bytes(b"detached next request").to_string());
    let mut transition_core = transition.clone();
    transition_core
        .as_object_mut()
        .expect("transition object")
        .remove("transitionDigest");
    let transition_digest = cockpit_protocol::digest_json(&(
        "ai-cockpit:material-review-profile-transition:v1",
        transition_core,
    ))
    .expect("rehash transition payload");
    transition["transitionDigest"] = json!(transition_digest.to_string());

    prepared.prepared_digest =
        super::super::record_digest(&prepared.prepared, &prepared_path).expect("prepared digest");
    let prepared_digest = prepared.prepared_digest.clone();
    fs::write(
        &prepared_path,
        serde_json::to_vec_pretty(&prepared).expect("prepared JSON"),
    )
    .expect("write rehashed prepared payload");
    let mut committed: super::super::CommittedRecord =
        super::super::read_typed_record(&committed_path).expect("committed journal");
    committed.prepared_digest = prepared_digest;
    fs::write(
        &committed_path,
        serde_json::to_vec_pretty(&committed).expect("committed JSON"),
    )
    .expect("bind commit to rehashed prepared payload");

    let error = read_work_item_contract_amendments(root, work_item_id)
        .expect_err("divergent prepared and committed transition payloads fail closed");
    assert!(
        error
            .to_string()
            .contains("committed record is detached from its prepared amendment"),
        "unexpected mismatch rejection: {error}"
    );
    assert_eq!(
        fs::read(&old_sidecar_path).expect("old immutable receipt"),
        old_sidecar_bytes
    );
    assert_eq!(
        read_json(&summary_path)["materialReviewReceipt"],
        old_pointer,
        "failed transition validation leaves the existing pointer unchanged"
    );
}
