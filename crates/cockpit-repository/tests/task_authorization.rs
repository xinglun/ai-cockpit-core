use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use cockpit_repository as repository;
use cockpit_repository::{
    WorkItemStartOptions, amend_work_item_contract_with_runtime, attach,
    preflight_work_item_with_runtime_report, record_work_item_governance_controls_with_runtime,
    repository_id, start_work_item_with_options, work_item_status_snapshot_with_runtime,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command, thread};

#[path = "support/declared_verification_fixture.rs"]
mod declared_verification_fixture;

const WI: &str = "WI-TASK-AUTHORIZATION";

fn git(root: &Path, args: &[&str]) {
    let result = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "1.0.1".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"isolated-task-authorization-fixture"),
    }
}

fn fixture(expires_at: &str, owner_review: bool) -> tempfile::TempDir {
    fixture_with_scope(expires_at, owner_review, &["README.md"])
}

fn fixture_with_scope(expires_at: &str, owner_review: bool, scope: &[&str]) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.name", "Task Authorization Test"]);
    git(
        root,
        &["config", "user.email", "task-authorization@example.invalid"],
    );
    git(root, &["config", "core.autocrlf", "false"]);
    git(root, &["config", "maintenance.autoDetach", "false"]);
    git(root, &["config", "gc.autoDetach", "false"]);
    fs::write(root.join("README.md"), "task authorization baseline\n").unwrap();
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-qm", "baseline"]);
    attach(root).unwrap();
    let scope = scope
        .iter()
        .map(|path| (*path).to_owned())
        .collect::<Vec<_>>();
    start_work_item_with_options(
        root,
        WI,
        "continue bounded work",
        "deliver the same task",
        &scope,
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["bounded continuation preserves real review".into()],
            verification_commands: vec!["git diff --check".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    amend_work_item_contract_with_runtime(
        root,
        WI,
        &::serde_json::json!({
            "schemaVersion":1, "changeId":"explicit-task-grant",
            "expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "reason":"isolated owner plan for a finite task",
            "changes":[{"path":"/governanceProfile", "operation":"set", "value":{
                "taskAuthorization":{
                    "schemaVersion":1, "agentActor":"agent:task-worker",
                    "authoritySource":"conversation:fixture-owner",
                    "allowedActions":["checkpoint","run_preflight","run_verification"],
                    "closeoutActions":[], "expiresAt":expires_at, "publicTarget":null
                }
            }}]
        }),
        "isolated owner plan for a finite task",
        &runtime(),
    )
    .unwrap();
    preflight_work_item_with_runtime_report(root, &contract_path, &runtime()).unwrap();
    if owner_review {
        record_owner(root);
    }
    directory
}

fn record_owner(root: &Path) {
    record_owner_for(root, WI);
}

fn record_owner_for(root: &Path, work_item_id: &str) {
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    let summary: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{work_item_id}.summary.json"))).unwrap(),
    )
    .unwrap();
    record_work_item_governance_controls_with_runtime(root, work_item_id, &::serde_json::json!({"decisionEvidence":{
        "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
        "workItemId":work_item_id, "repositoryId":repository_id(root),
        "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
        "preflightDecisionDigest":summary["preflightDecisionDigest"],
        "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
        "recordedAt":chrono::Utc::now().to_rfc3339(), "recordedBy":"agent:test-recorder",
        "reason":"Synthetic isolated owner confirmation; not external identity authentication."
    }}), &runtime()).unwrap();
}

fn add_batch_member(root: &Path, work_item_id: &str, actor: &str) {
    let policy = cockpit_protocol::TaskAuthorizationPolicy {
        schema_version: 1,
        agent_actor: actor.into(),
        authority_source: format!("conversation:owner-{work_item_id}"),
        allowed_actions: vec!["modify_source".into(), "run_verification".into()],
        closeout_actions: Vec::new(),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        public_target: None,
    };
    start_work_item_with_options(
        root,
        work_item_id,
        "prepare explicitly selected batch member",
        "exercise independent authorization membership",
        &["README.md".into()],
        &WorkItemStartOptions {
            task_authorization: Some(policy),
            authority: "authorized".into(),
            acceptance_criteria: vec!["batch member stays independently bound".into()],
            verification_commands: vec!["git diff --check".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start explicit batch member");
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item_with_runtime_report(root, &contract_path, &runtime())
        .expect("preflight batch member");
    record_owner_for(root, work_item_id);
}

fn status(root: &Path) -> Value {
    serde_json::to_value(work_item_status_snapshot_with_runtime(root, WI, &runtime()).unwrap())
        .unwrap()
}

#[test]
fn native_owner_review_makes_exact_task_authority_visible() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let value = status(directory.path());
    assert_eq!(value["taskAuthorization"]["state"], "active");
    assert_eq!(
        value["taskAuthorization"]["agentActor"],
        "agent:task-worker"
    );
    assert_eq!(value["taskAuthorization"]["assurance"], "self_declared");
    assert!(
        value["taskAuthorization"]["grantId"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
}

#[test]
fn an_actor_string_without_native_owner_review_does_not_grant_authority() {
    let directory = fixture("2099-01-01T00:00:00Z", false);
    assert_eq!(
        status(directory.path())["taskAuthorization"]["state"],
        "owner_review_required"
    );
}

#[test]
fn an_expired_reviewed_grant_cannot_authorize_future_work() {
    let directory = fixture("2000-01-01T00:00:00Z", true);
    assert_eq!(
        status(directory.path())["taskAuthorization"]["state"],
        "expired"
    );
}

#[test]
fn source_commit_preserves_authority_without_claiming_current_test_evidence() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let before = status(directory.path());
    fs::write(
        directory.path().join("README.md"),
        "normal in-scope source revision\n",
    )
    .unwrap();
    git(directory.path(), &["add", "README.md"]);
    git(
        directory.path(),
        &["commit", "-qm", "ordinary source revision"],
    );
    let after = status(directory.path());
    assert_eq!(after["taskAuthorization"]["state"], "active");
    assert_eq!(
        after["taskAuthorization"]["grantId"],
        before["taskAuthorization"]["grantId"]
    );
    assert_eq!(after["evidenceFreshness"]["state"], "missing");
}

fn termination(root: &Path, decision: &str) -> Value {
    ::serde_json::json!({"taskAuthorizationTermination": {
        "schemaVersion": 1,
        "grantId": status(root)["taskAuthorization"]["grantId"],
        "decision": decision,
        "caller": {"schemaVersion": 1, "actor": "agent:task-worker",
            "authoritySource": "conversation:fixture-owner", "assurance": "self_declared"},
        "reason": "The exact delegated agent narrows its own task authority."
    }})
}

#[test]
fn withdrawing_exact_authority_is_immutable_idempotent_and_not_business_completion() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let request = termination(root, "withdrawn");
    let first = record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime())
        .expect("the exact authorized agent may narrow its own grant");
    let second = record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime())
        .expect("the identical terminal request is idempotent");
    assert_eq!(first, second);
    let projected = status(root);
    assert_eq!(projected["taskAuthorization"]["state"], "withdrawn");
    assert_eq!(projected["lifecyclePhase"], "implementation_active");
    assert_ne!(projected["verification"], "verified");
    assert!(!root.join(format!(".ai/decisions/{WI}.close.json")).exists());
    let mut conflicting = request;
    conflicting["taskAuthorizationTermination"]["decision"] = ::serde_json::json!("completed");
    assert!(
        record_work_item_governance_controls_with_runtime(root, WI, &conflicting, &runtime())
            .is_err()
    );
    assert_eq!(status(root)["taskAuthorization"]["state"], "withdrawn");
}

#[test]
fn a_foreign_caller_or_grant_cannot_terminate_the_current_authority() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    for field in ["caller", "grantId"] {
        let mut request = termination(root, "withdrawn");
        if field == "caller" {
            request["taskAuthorizationTermination"]["caller"]["actor"] =
                ::serde_json::json!("agent:someone-else");
        } else {
            request["taskAuthorizationTermination"]["grantId"] =
                ::serde_json::json!(Digest::sha256_bytes(b"another grant"));
        }
        assert!(
            record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime())
                .is_err()
        );
        assert_eq!(status(root)["taskAuthorization"]["state"], "active");
    }
}

#[test]
fn termination_cannot_smuggle_an_unrelated_governance_write() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    let before = fs::read(&path).unwrap();
    let mut request = termination(root, "withdrawn");
    request["intentAlignment"] = ::serde_json::json!({"state":"aligned"});
    assert!(
        record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime()).is_err()
    );
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(status(root)["taskAuthorization"]["state"], "active");
}

#[test]
fn an_invalid_deadline_is_rejected_before_any_contract_or_amendment_write() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let before = fs::read(&path).unwrap();
    let contract: Value = serde_json::from_slice(&before).unwrap();
    let count = cockpit_repository::read_work_item_contract_amendments(root, WI)
        .unwrap()
        .len();
    let result = amend_work_item_contract_with_runtime(
        root,
        WI,
        &::serde_json::json!({
            "schemaVersion":1,"changeId":"invalid-time","expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "reason":"check malformed timestamp refusal",
            "changes":[{"path":"/governanceProfile/taskAuthorization/expiresAt","operation":"set","value":"not-a-timestamp"}]
        }),
        "check malformed timestamp refusal",
        &runtime(),
    );
    assert!(
        result.is_err(),
        "invalid task deadline must be rejected before journaling"
    );
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(
        cockpit_repository::read_work_item_contract_amendments(root, WI)
            .unwrap()
            .len(),
        count
    );
}

#[test]
fn a_verified_mechanical_amendment_retains_the_original_task_grant_identity() {
    let directory = fixture("2099-01-01T00:00:00Z", false);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut profile = contract["governanceProfile"].clone();
    profile["developmentReview"] = ::serde_json::json!({
        "schemaVersion":1,"reviewerActor":"agent:task-worker","authoritySource":"conversation:fixture-owner",
        "allowedChanges":["append_scenarios"],"preapprovedCommands":[]
    });
    profile["taskAuthorization"]["allowedActions"]
        .as_array_mut()
        .unwrap()
        .push(::serde_json::json!("review_development_amendment"));
    amend_work_item_contract_with_runtime(root, WI, &::serde_json::json!({
        "schemaVersion":1,"changeId":"combined-local-review-plan","expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
        "reason":"explicit isolated owner plan for mechanical review and task authority",
        "changes":[{"path":"/governanceProfile","operation":"replace","value":profile}]
    }), "explicit isolated owner plan for mechanical review and task authority", &runtime()).unwrap();
    preflight_work_item_with_runtime_report(root, &path, &runtime()).unwrap();
    record_owner(root);
    let before = status(root);
    assert_eq!(before["taskAuthorization"]["state"], "active");
    let contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    amend_work_item_contract_with_runtime(root, WI, &::serde_json::json!({
        "schemaVersion":1,"changeId":"permitted-mechanical-scenario","expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
        "reason":"append one explicitly permitted unverified scenario",
        "developmentReview":{"assurance":"self_declared","actor":"agent:task-worker","authoritySource":"conversation:fixture-owner",
            "operations":["review_development_amendment"],"policyRefs":[],"evidenceRefs":[]},
        "changes":[{"path":"/scenarioCoverage","operation":"add","value":{
            "scenario":"additional-declared-case","required":true,"status":"unverified","evidence":[],
            "expected":"the new case is tested after implementation","verificationPlan":"git diff --check"}}]
    }), "append one explicitly permitted unverified scenario", &runtime()).unwrap();
    let after = status(root);
    assert_eq!(after["taskAuthorization"]["state"], "active");
    assert_eq!(
        after["taskAuthorization"]["grantId"],
        before["taskAuthorization"]["grantId"]
    );
    assert!(!after["humanDecisionRequired"].as_bool().unwrap());
}

fn batch_member_request(
    work_item_id: &str,
) -> cockpit_protocol::TaskAuthorizationBatchMemberRequest {
    cockpit_protocol::TaskAuthorizationBatchMemberRequest {
        work_item_id: work_item_id.into(),
        actions: vec!["run_verification".into()],
        expires_at: "2098-01-01T00:00:00Z".into(),
        budget: cockpit_protocol::TaskAuthorizationBatchBudget {
            start_quota: 1,
            retry_budget_by_check: std::collections::BTreeMap::from([(
                "git diff --check".into(),
                2,
            )]),
        },
    }
}

fn reviewed_batch(
    root: &Path,
    members: Vec<cockpit_protocol::TaskAuthorizationBatchMemberRequest>,
) -> cockpit_protocol::TaskAuthorizationBatchReceipt {
    let request = cockpit_protocol::TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository_id(root).to_string(),
        members,
    };
    let manifest =
        cockpit_repository::prepare_task_authorization_batch_manifest(root, &request, &runtime())
            .expect("prepare exact member manifest");
    let review = cockpit_protocol::TaskAuthorizationBatchReview {
        schema_version: 1,
        repository_id: manifest.repository_id.clone(),
        manifest_digest: manifest.manifest_digest.clone(),
        decision: cockpit_protocol::TaskAuthorizationBatchDecision::ConfirmReview,
        reviewer_actor: "human:owner".into(),
        authority_source: "conversation:owner-confirmed-exact-manifest".into(),
        recorded_at: "2026-10-27T00:00:00Z".into(),
        reason: "confirm only these exact batch members and budgets".into(),
    };
    cockpit_repository::record_task_authorization_batch_review(root, &manifest, &review, &runtime())
        .expect("persist exact reviewed batch")
}

fn batch_caller(
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
) -> cockpit_protocol::TaskAuthorizationCaller {
    cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: member.actor.clone(),
        authority_source: member.authority_source.clone(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    }
}

#[test]
fn authorization_manifest_binds_explicit_members_and_is_order_independent() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let second_id = "WI-TASK-AUTHORIZATION-B";
    add_batch_member(root, second_id, "agent:task-worker-b");
    let repository = repository_id(root).to_string();
    let request = |members| cockpit_protocol::TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository.clone(),
        members,
    };
    let first = cockpit_repository::prepare_task_authorization_batch_manifest(
        root,
        &request(vec![
            batch_member_request(second_id),
            batch_member_request(WI),
        ]),
        &runtime(),
    )
    .expect("current independently reviewed members");
    let reordered = cockpit_repository::prepare_task_authorization_batch_manifest(
        root,
        &request(vec![
            batch_member_request(WI),
            batch_member_request(second_id),
        ]),
        &runtime(),
    )
    .expect("same canonical explicit set");
    assert_eq!(first, reordered);
    assert_eq!(first.members.len(), 2);
    assert_eq!(first.members[0].work_item_id, WI);
    assert_eq!(first.members[1].work_item_id, second_id);
    assert_ne!(
        first.members[0].parent_grant_id,
        first.members[1].parent_grant_id
    );
    assert_ne!(first.members[0].scope_digest, first.members[1].scope_digest);
    assert!(
        first
            .members
            .iter()
            .all(|member| member.budget.start_quota == 1)
    );
    assert!(first.validate().is_ok());

    let one = cockpit_repository::prepare_task_authorization_batch_manifest(
        root,
        &request(vec![batch_member_request(WI)]),
        &runtime(),
    )
    .expect("an omitted member is not implicitly added");
    assert_eq!(one.members.len(), 1);
    assert_eq!(one.members[0].work_item_id, WI);
}

#[test]
fn authorization_manifest_rejects_foreign_members_actions_checks_and_expiry() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let base = batch_member_request(WI);
    let make_request =
        |repository_id: String,
         members: Vec<cockpit_protocol::TaskAuthorizationBatchMemberRequest>| {
            cockpit_protocol::TaskAuthorizationBatchRequest {
                schema_version: 1,
                repository_id,
                members,
            }
        };
    let valid_repo = repository_id(root).to_string();

    assert!(
        cockpit_repository::prepare_task_authorization_batch_manifest(
            root,
            &make_request("sha256:foreign-repository".into(), vec![base.clone()]),
            &runtime(),
        )
        .is_err()
    );

    let mut outside_action = base.clone();
    outside_action.actions.push("create_pull_request".into());
    assert!(
        cockpit_repository::prepare_task_authorization_batch_manifest(
            root,
            &make_request(valid_repo.clone(), vec![outside_action]),
            &runtime(),
        )
        .is_err()
    );

    let mut unknown_check = base.clone();
    unknown_check
        .budget
        .retry_budget_by_check
        .insert("arbitrary command".into(), 1);
    assert!(
        cockpit_repository::prepare_task_authorization_batch_manifest(
            root,
            &make_request(valid_repo.clone(), vec![unknown_check]),
            &runtime(),
        )
        .is_err()
    );

    let mut late_expiry = base.clone();
    late_expiry.expires_at = "2100-01-01T00:00:00Z".into();
    assert!(
        cockpit_repository::prepare_task_authorization_batch_manifest(
            root,
            &make_request(valid_repo.clone(), vec![late_expiry]),
            &runtime(),
        )
        .is_err()
    );

    assert!(
        cockpit_repository::prepare_task_authorization_batch_manifest(
            root,
            &make_request(valid_repo, vec![base.clone(), base]),
            &runtime(),
        )
        .is_err()
    );
}

#[test]
fn authorization_manifest_owner_decision_is_persisted_once_with_exact_child_grants() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let request = cockpit_protocol::TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository_id(root).to_string(),
        members: vec![batch_member_request(WI)],
    };
    let manifest =
        cockpit_repository::prepare_task_authorization_batch_manifest(root, &request, &runtime())
            .expect("exact current manifest");
    let review = cockpit_protocol::TaskAuthorizationBatchReview {
        schema_version: 1,
        repository_id: manifest.repository_id.clone(),
        manifest_digest: manifest.manifest_digest.clone(),
        decision: cockpit_protocol::TaskAuthorizationBatchDecision::ConfirmReview,
        reviewer_actor: "human:owner".into(),
        authority_source: "conversation:owner-confirmed-manifest".into(),
        recorded_at: "2026-10-27T00:00:00Z".into(),
        reason: "confirm this exact member, scope, actions, target and budget".into(),
    };

    let receipt = cockpit_repository::record_task_authorization_batch_review(
        root,
        &manifest,
        &review,
        &runtime(),
    )
    .expect("persist exact owner decision and child grant");
    receipt.validate_integrity().expect("valid native receipt");
    assert_eq!(receipt.child_grants.len(), 1);
    assert_eq!(receipt.child_grants[0].work_item_id, WI);
    assert_eq!(receipt.child_grants[0].member, manifest.members[0]);

    let path = root
        .join(".ai/evidence/task-authorization-batches")
        .join(format!(
            "{}.json",
            manifest
                .manifest_digest
                .as_str()
                .strip_prefix("sha256:")
                .expect("digest prefix")
        ));
    let original = fs::read(&path).expect("immutable native record");
    let directory = path.parent().unwrap();
    let count = fs::read_dir(directory).unwrap().count();
    let remotes = Command::new("git")
        .args(["remote"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(remotes.status.success() && remotes.stdout.is_empty());
    let replay = cockpit_repository::record_task_authorization_batch_review(
        root,
        &manifest,
        &review,
        &runtime(),
    )
    .expect("identical owner-decision replay is idempotent");
    assert_eq!(replay, receipt);
    let mut changed_review = review.clone();
    changed_review.reason = "different owner decision reason".into();
    let denied = cockpit_repository::record_task_authorization_batch_review(
        root,
        &manifest,
        &changed_review,
        &runtime(),
    )
    .expect_err("same manifest with different typed review cannot replay");
    assert!(
        denied
            .to_string()
            .contains("task_authorization_batch_manifest_already_reviewed_with_different_decision"),
        "{denied}"
    );
    let mut changed_runtime = runtime();
    changed_runtime.runtime_digest = Digest::sha256_bytes(b"different runtime identity");
    assert!(
        cockpit_repository::record_task_authorization_batch_review(
            root,
            &manifest,
            &review,
            &changed_runtime,
        )
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(directory).unwrap().count(), count);
    let persisted: cockpit_protocol::TaskAuthorizationBatchReceipt =
        serde_json::from_slice(&original).expect("receipt JSON");
    assert_eq!(persisted, receipt);
}

#[test]
fn public_actions_require_an_explicit_owner_bound_destination() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root: &::std::path::Path = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let before = fs::read(&path).unwrap();
    let contract: Value = serde_json::from_slice(&before).unwrap();
    let result = amend_work_item_contract_with_runtime(
        root,
        WI,
        &::serde_json::json!({
            "schemaVersion":1,"changeId":"unspecified-public-target","expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "reason":"refuse a public operation with no owner destination",
            "changes":[{"path":"/governanceProfile/taskAuthorization/allowedActions","operation":"replace","value":["publish_branch"]}]
        }),
        "refuse a public operation with no owner destination",
        &runtime(),
    );
    assert!(result.is_err());
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn concurrent_member_start_reserves_one_quota_atomically() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path().to_path_buf();
    let receipt = reviewed_batch(&root, vec![batch_member_request(WI)]);
    let member = receipt.manifest.members[0].clone();
    let requests = ["run-a", "run-b"].map(|operation_id| {
        cockpit_protocol::TaskAuthorizationBatchStartRequest {
            schema_version: 1,
            manifest_digest: receipt.manifest.manifest_digest.clone(),
            work_item_id: WI.into(),
            operation_id: operation_id.into(),
            action: "run_verification".into(),
            caller: batch_caller(&member),
        }
    });
    let workers = requests.map(|request| {
        let root = root.clone();
        thread::spawn(move || {
            cockpit_repository::reserve_task_authorization_batch_start(&root, &request, &runtime())
                .map_err(|error| error.to_string())
        })
    });
    let results = workers
        .into_iter()
        .map(|worker| worker.join().expect("start reservation thread"))
        .collect::<Vec<_>>();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(results.iter().filter(|result| result.is_err()).count(), 1);
    assert!(
        results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .any(|error| error.contains("start_quota_exhausted"))
    );
    let ledger = cockpit_repository::inspect_task_authorization_batch_member(
        &root,
        &receipt.manifest.manifest_digest,
        WI,
        &runtime(),
    )
    .expect("read member ledger");
    assert_eq!(ledger.starts_used, 1);
    assert_eq!(ledger.start_quota, 1);
}

#[test]
fn withdrawn_parent_cannot_reserve_or_replay_a_batch_member() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let sibling = "WI-TASK-AUTHORIZATION-B";
    add_batch_member(root, sibling, "agent:task-worker-b");
    let receipt = reviewed_batch(
        root,
        vec![batch_member_request(WI), batch_member_request(sibling)],
    );
    let digest = &receipt.manifest.manifest_digest;
    let start = |id: &str| {
        let member = receipt
            .manifest
            .members
            .iter()
            .find(|member| member.work_item_id == id)
            .unwrap();
        cockpit_protocol::TaskAuthorizationBatchStartRequest {
            schema_version: 1,
            manifest_digest: digest.clone(),
            work_item_id: id.into(),
            operation_id: format!("verify-{id}"),
            action: "run_verification".into(),
            caller: batch_caller(member),
        }
    };
    let first = start(WI);
    let check = cockpit_protocol::TaskAuthorizationBatchCheckRequest {
        schema_version: 1,
        manifest_digest: digest.clone(),
        work_item_id: WI.into(),
        operation_id: first.operation_id.clone(),
        check_id: "git diff --check".into(),
        caller: first.caller.clone(),
    };
    let reserve = |request| {
        cockpit_repository::reserve_task_authorization_batch_start(root, request, &runtime())
    };
    let inspect = |id| {
        cockpit_repository::inspect_task_authorization_batch_member(root, digest, id, &runtime())
            .unwrap()
    };
    let accepted = reserve(&first).expect("current parent can reserve the exact member");
    assert_eq!(
        reserve(&first).expect("exact replay while parent is active"),
        accepted
    );
    let before = inspect(WI);
    assert_eq!(before.events, vec![accepted]);

    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .expect("withdraw that exact parent using the existing native operation");
    let code = "task_authorization_batch_member_parent_withdrawn";
    let another_start = cockpit_protocol::TaskAuthorizationBatchStartRequest {
        operation_id: "new-operation".into(),
        ..first.clone()
    };
    for denial in [
        reserve(&first).expect_err("old operation ID does not replay after withdrawal"),
        reserve(&another_start).expect_err("withdrawn parent cannot reserve another operation"),
        cockpit_repository::reserve_task_authorization_batch_check_attempt(
            root,
            &check,
            &runtime(),
        )
        .expect_err("withdrawn parent cannot reserve a check on the earlier operation"),
    ] {
        assert!(denial.to_string().contains(code), "{denial}");
    }
    let after = inspect(WI);
    assert_eq!(after.authorization_state, "parent_withdrawn");
    assert_eq!(after.next_action, "do_not_start");
    assert_eq!(after.starts_used, before.starts_used);
    assert_eq!(after.events, before.events);
    let sibling_event = reserve(&start(sibling)).expect("independent sibling remains active");
    assert_eq!(inspect(sibling).events, vec![sibling_event]);
}

#[test]
fn parallel_batch_members_keep_independent_grants_and_partial_ledgers() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path().to_path_buf();
    let second_id = "WI-TASK-AUTHORIZATION-B";
    add_batch_member(&root, second_id, "agent:task-worker-b");
    let receipt = reviewed_batch(
        &root,
        vec![batch_member_request(WI), batch_member_request(second_id)],
    );
    let first_member = receipt
        .manifest
        .members
        .iter()
        .find(|member| member.work_item_id == WI)
        .expect("first explicit member");
    let second_member = receipt
        .manifest
        .members
        .iter()
        .find(|member| member.work_item_id == second_id)
        .expect("second explicit member");
    assert_ne!(first_member.parent_grant_id, second_member.parent_grant_id);

    let starts = [first_member, second_member].map(|member| {
        cockpit_protocol::TaskAuthorizationBatchStartRequest {
            schema_version: 1,
            manifest_digest: receipt.manifest.manifest_digest.clone(),
            work_item_id: member.work_item_id.clone(),
            operation_id: format!("verify-{}", member.work_item_id),
            action: "run_verification".into(),
            caller: batch_caller(member),
        }
    });
    let workers = starts.map(|request| {
        let root = root.clone();
        thread::spawn(move || {
            cockpit_repository::reserve_task_authorization_batch_start(&root, &request, &runtime())
        })
    });
    for worker in workers {
        worker
            .join()
            .expect("independent member start worker")
            .expect("each exact member has its own start quota");
    }

    let failed_check = cockpit_protocol::TaskAuthorizationBatchCheckRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: format!("verify-{WI}"),
        check_id: "git diff --check".into(),
        caller: batch_caller(first_member),
    };
    let attempt = cockpit_repository::reserve_task_authorization_batch_check_attempt(
        &root,
        &failed_check,
        &runtime(),
    )
    .expect("reserve first member check");
    cockpit_repository::record_task_authorization_batch_check_outcome(
        &root,
        &cockpit_protocol::TaskAuthorizationBatchOutcomeRequest {
            schema_version: 1,
            manifest_digest: receipt.manifest.manifest_digest.clone(),
            work_item_id: WI.into(),
            operation_id: failed_check.operation_id.clone(),
            check_id: failed_check.check_id,
            attempt: attempt.attempt.expect("attempt number"),
            outcome: cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed,
            evidence_ref: "local:first-member-failure".into(),
            evidence_digest: Digest::sha256_bytes(b"first member failed"),
            reason: "only the first member check failed".into(),
            caller: batch_caller(first_member),
        },
        &runtime(),
    )
    .expect("append first member failure");

    let first_ledger = cockpit_repository::inspect_task_authorization_batch_member(
        &root,
        &receipt.manifest.manifest_digest,
        WI,
        &runtime(),
    )
    .expect("first member ledger");
    let second_ledger = cockpit_repository::inspect_task_authorization_batch_member(
        &root,
        &receipt.manifest.manifest_digest,
        second_id,
        &runtime(),
    )
    .expect("second member ledger");
    assert!(first_ledger.events.iter().any(|event| {
        event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
            && event.outcome == Some(cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed)
    }));
    assert!(second_ledger.events.iter().all(|event| {
        event.kind != cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
    }));
    assert_eq!(first_ledger.starts_used, 1);
    assert_eq!(second_ledger.starts_used, 1);

    cockpit_repository::terminate_task_authorization_batch_member(
        &root,
        &cockpit_protocol::TaskAuthorizationBatchTerminationRequest {
            schema_version: 1,
            manifest_digest: receipt.manifest.manifest_digest.clone(),
            work_item_id: WI.into(),
            decision: cockpit_protocol::TaskAuthorizationTerminationDecision::Withdrawn,
            caller: batch_caller(first_member),
            reason: "withdraw only the failed member".into(),
        },
        &runtime(),
    )
    .expect("withdraw first member only");
    let first_after = cockpit_repository::inspect_task_authorization_batch_member(
        &root,
        &receipt.manifest.manifest_digest,
        WI,
        &runtime(),
    )
    .expect("first member after termination");
    let second_after = cockpit_repository::inspect_task_authorization_batch_member(
        &root,
        &receipt.manifest.manifest_digest,
        second_id,
        &runtime(),
    )
    .expect("second member remains independent");
    assert_eq!(first_after.authorization_state, "withdrawn");
    assert_eq!(second_after.authorization_state, "active");
    assert_eq!(second_after.starts_used, 1);
}

#[test]
fn retry_is_limited_to_named_unchanged_check_and_preserves_first_failure() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let receipt = reviewed_batch(root, vec![batch_member_request(WI)]);
    let member = &receipt.manifest.members[0];
    let caller = batch_caller(member);
    let start = cockpit_protocol::TaskAuthorizationBatchStartRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: "verify-retry".into(),
        action: "run_verification".into(),
        caller: caller.clone(),
    };
    cockpit_repository::reserve_task_authorization_batch_start(root, &start, &runtime())
        .expect("reserve member start");
    let check = cockpit_protocol::TaskAuthorizationBatchCheckRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: start.operation_id.clone(),
        check_id: "git diff --check".into(),
        caller: caller.clone(),
    };
    let attempt_one = cockpit_repository::reserve_task_authorization_batch_check_attempt(
        root,
        &check,
        &runtime(),
    )
    .expect("reserve exact first attempt");
    let result_one = cockpit_protocol::TaskAuthorizationBatchOutcomeRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: start.operation_id.clone(),
        check_id: check.check_id.clone(),
        attempt: 1,
        outcome: cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed,
        evidence_ref: "local:first-failure".into(),
        evidence_digest: Digest::sha256_bytes(b"first failure"),
        reason: "preserve the initial failure".into(),
        caller: caller.clone(),
    };
    cockpit_repository::record_task_authorization_batch_check_outcome(
        root,
        &result_one,
        &runtime(),
    )
    .expect("append first failure");
    let attempt_two = cockpit_repository::reserve_task_authorization_batch_check_attempt(
        root,
        &check,
        &runtime(),
    )
    .expect("retry exact unchanged check");
    assert_eq!(attempt_one.attempt, Some(1));
    assert_eq!(attempt_two.attempt, Some(2));
    let result_two = cockpit_protocol::TaskAuthorizationBatchOutcomeRequest {
        attempt: 2,
        outcome: cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Passed,
        evidence_ref: "local:retry-result".into(),
        evidence_digest: Digest::sha256_bytes(b"retry passed"),
        reason: "retry passed".into(),
        ..result_one.clone()
    };
    cockpit_repository::record_task_authorization_batch_check_outcome(
        root,
        &result_two,
        &runtime(),
    )
    .expect("append retry result");
    let ledger = cockpit_repository::inspect_task_authorization_batch_member(
        root,
        &receipt.manifest.manifest_digest,
        WI,
        &runtime(),
    )
    .expect("read append-only retry history");
    assert!(ledger.events.iter().any(|event| {
        event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
            && event.attempt == Some(1)
            && event.outcome == Some(cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed)
    }));
    assert!(ledger.events.iter().any(|event| {
        event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
            && event.attempt == Some(2)
            && event.outcome == Some(cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Passed)
    }));
    assert!(
        cockpit_repository::reserve_task_authorization_batch_check_attempt(
            root,
            &check,
            &runtime(),
        )
        .is_err()
    );
}

#[test]
fn uncertain_operation_outcome_blocks_resend_until_inspected() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let receipt = reviewed_batch(root, vec![batch_member_request(WI)]);
    let member = &receipt.manifest.members[0];
    let caller = batch_caller(member);
    let start = cockpit_protocol::TaskAuthorizationBatchStartRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: "verify-uncertain".into(),
        action: "run_verification".into(),
        caller: caller.clone(),
    };
    cockpit_repository::reserve_task_authorization_batch_start(root, &start, &runtime())
        .expect("reserve exact start");
    let check = cockpit_protocol::TaskAuthorizationBatchCheckRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: start.operation_id.clone(),
        check_id: "git diff --check".into(),
        caller: caller.clone(),
    };
    cockpit_repository::reserve_task_authorization_batch_check_attempt(root, &check, &runtime())
        .expect("reserve first check attempt");
    let unknown = cockpit_protocol::TaskAuthorizationBatchOutcomeRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: start.operation_id.clone(),
        check_id: check.check_id.clone(),
        attempt: 1,
        outcome: cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Unknown,
        evidence_ref: "local:interrupted-operation".into(),
        evidence_digest: Digest::sha256_bytes(b"uncertain"),
        reason: "process exited before result was observed".into(),
        caller: caller.clone(),
    };
    cockpit_repository::record_task_authorization_batch_check_outcome(root, &unknown, &runtime())
        .expect("append uncertain outcome");
    let retry = cockpit_repository::reserve_task_authorization_batch_check_attempt(
        root,
        &check,
        &runtime(),
    )
    .expect_err("uncertain effect must block a resend");
    assert!(
        retry
            .to_string()
            .contains("uncertain_outcome_requires_inspection")
    );

    let inspection = cockpit_protocol::TaskAuthorizationBatchInspectionRequest {
        schema_version: 1,
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        work_item_id: WI.into(),
        operation_id: start.operation_id.clone(),
        check_id: check.check_id.clone(),
        attempt: 1,
        inspected_outcome: cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::NotStarted,
        evidence_ref: "local:process-inspection".into(),
        evidence_digest: Digest::sha256_bytes(b"confirmed no process effect"),
        reason: "inspected process and output; no check was executed".into(),
        caller: caller.clone(),
    };
    cockpit_repository::inspect_task_authorization_batch_check_outcome(
        root,
        &inspection,
        &runtime(),
    )
    .expect("append inspection result");
    assert_eq!(
        cockpit_repository::reserve_task_authorization_batch_check_attempt(
            root,
            &check,
            &runtime(),
        )
        .expect("only inspected no-effect permits the next bounded attempt")
        .attempt,
        Some(2)
    );
}

#[test]
fn unknown_terminal_record_fields_fail_closed_even_when_the_digest_is_resealed() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .unwrap();
    let files: Vec<_> = fs::read_dir(root.join(".ai/decisions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(".terminated.json")
        })
        .collect();
    assert_eq!(files.len(), 1);
    let path = &files[0];
    let mut record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    record.as_object_mut().unwrap().remove("recordDigest");
    record["unexpectedAuthorityField"] = ::serde_json::json!(true);
    record["recordDigest"] = ::serde_json::json!(cockpit_protocol::digest_json(&record).unwrap());
    fs::write(path, serde_json::to_vec(&record).unwrap()).unwrap();
    assert_eq!(status(root)["taskAuthorization"]["state"], "invalid");
}

#[test]
fn a_context_free_admission_cannot_claim_the_configured_agent_identity() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let result = cockpit_repository::require_current_action_admission(
        directory.path(),
        WI,
        "run_preflight",
        &runtime(),
    );
    assert!(
        result.is_err(),
        "the policy actor is not evidence of the actual caller"
    );
}

#[test]
fn expired_authority_rejects_preflight_before_summary_side_effects() {
    let directory = fixture("2000-01-01T00:00:00Z", true);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    let before = fs::read(&path).unwrap();
    let result = preflight_work_item_with_runtime_report(
        root,
        &root.join(format!(".ai/work-items/active/{WI}.contract.json")),
        &runtime(),
    );
    assert!(
        result.is_err(),
        "expired authority must not enter the preflight write"
    );
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn legacy_controls_without_a_caller_cannot_mutate_a_configured_task() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    let before = fs::read(&path).unwrap();
    let result = cockpit_repository::record_work_item_governance_controls(
        root,
        WI,
        &::serde_json::json!({}),
    );
    assert!(
        result.is_err(),
        "a legacy no-context write cannot impersonate the delegated actor"
    );
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn refreshing_a_review_for_the_same_contract_cannot_revive_a_terminated_grant() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let before = status(root);
    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .unwrap();
    record_owner(root);
    let after = status(root);
    assert_eq!(after["taskAuthorization"]["state"], "withdrawn");
    assert_eq!(
        after["taskAuthorization"]["grantId"],
        before["taskAuthorization"]["grantId"]
    );
}

fn caller() -> cockpit_protocol::TaskAuthorizationCaller {
    cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:task-worker".into(),
        authority_source: "conversation:fixture-owner".into(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    }
}

fn intent(action: &str, paths: &[&str]) -> cockpit_protocol::TaskAuthorizationRequest {
    cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller(),
        action: action.into(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
        public_target: None,
    }
}

#[test]
fn explicit_caller_continues_without_fabricating_fresh_verification() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    cockpit_repository::checkpoint_work_item_with_caller(
        directory.path(),
        WI,
        &runtime(),
        Some(&caller()),
    )
    .unwrap();
    let request = intent("run_verification", &[]);
    let before =
        cockpit_repository::assess_task_authorization(directory.path(), WI, &request, &runtime())
            .unwrap();
    assert!(before.authorized);
    assert_eq!(before.next_action, "reverify");
    assert_eq!(before.action_admitted, Some(true));
    cockpit_repository::require_current_action_admission_with_caller(
        directory.path(),
        WI,
        "run_verification",
        &runtime(),
        Some(&caller()),
    )
    .unwrap();
    fs::write(
        directory.path().join("README.md"),
        "new bounded implementation\n",
    )
    .unwrap();
    git(directory.path(), &["add", "README.md"]);
    git(directory.path(), &["commit", "-qm", "ordinary new source"]);
    let after =
        cockpit_repository::assess_task_authorization(directory.path(), WI, &request, &runtime())
            .unwrap();
    assert!(after.authorized);
    assert_eq!(
        after.authority.unwrap().grant_id,
        before.authority.unwrap().grant_id
    );
    assert_ne!(after.evidence_freshness.state, "fresh");
    assert_ne!(after.next_action, "owner_review_required");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{WI}.contract.json"));
    cockpit_repository::preflight_work_item_with_task_authorization(
        directory.path(),
        &contract,
        &runtime(),
        &caller(),
    )
    .unwrap();
    let refreshed = status(directory.path());
    assert!(!refreshed["humanDecisionRequired"].as_bool().unwrap());
    assert_eq!(refreshed["taskAuthorization"]["state"], "active");
}

#[test]
fn an_authorization_question_cannot_expand_files_or_public_destination() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    for path in [
        "unapproved.rs",
        "../README.md",
        "/README.md",
        "README.md/../foreign",
    ] {
        let request = intent("run_verification", &[path]);
        let result = cockpit_repository::assess_task_authorization(
            directory.path(),
            WI,
            &request,
            &runtime(),
        )
        .unwrap();
        assert!(!result.authorized, "foreign path accepted: {path}");
        assert_eq!(result.next_action, "stop");
    }
    let mut request = intent("run_verification", &["README.md"]);
    request.public_target = Some(cockpit_protocol::TaskAuthorizationTarget {
        provider: "github".into(),
        repository: "foreign/repository".into(),
        base_branch: "main".into(),
    });
    assert!(
        !cockpit_repository::assess_task_authorization(directory.path(), WI, &request, &runtime())
            .unwrap()
            .authorized
    );
}

#[test]
fn reviewed_single_component_scope_pattern_authorizes_its_own_digest_receipts_only() {
    let scope = format!(".ai/decisions/{WI}.preflight-review.*.json");
    let directory = fixture_with_scope("2099-01-01T00:00:00Z", true, &[&scope]);
    let root = directory.path();
    let receipt_a = format!(
        ".ai/decisions/{WI}.preflight-review.{}.json",
        "a".repeat(64)
    );
    let receipt_b = format!(
        ".ai/decisions/{WI}.preflight-review.{}.json",
        "b".repeat(64)
    );

    for receipt in [&receipt_a, &receipt_b] {
        let request = cockpit_protocol::TaskAuthorizationRequest {
            schema_version: 1,
            caller: caller(),
            action: "run_verification".into(),
            paths: vec![receipt.clone()],
            public_target: None,
        };
        let assessment =
            cockpit_repository::assess_task_authorization(root, WI, &request, &runtime()).unwrap();
        assert!(assessment.authorized, "receipt path rejected: {receipt}");
    }

    for path in [
        format!(
            ".ai/decisions/WI-OTHER.preflight-review.{}.json",
            "c".repeat(64)
        ),
        format!(
            ".ai/decisions/{WI}.xpreflight-review.{}.json",
            "d".repeat(64)
        ),
        format!(
            ".ai/decisions/{WI}.preflight-review.{}.toml",
            "e".repeat(64)
        ),
        format!(
            ".ai/decisions/nested/{WI}.preflight-review.{}.json",
            "f".repeat(64)
        ),
        format!(
            "../.ai/decisions/{WI}.preflight-review.{}.json",
            "g".repeat(64)
        ),
        format!(
            "/.ai/decisions/{WI}.preflight-review.{}.json",
            "h".repeat(64)
        ),
    ] {
        let request = cockpit_protocol::TaskAuthorizationRequest {
            schema_version: 1,
            caller: caller(),
            action: "run_verification".into(),
            paths: vec![path.clone()],
            public_target: None,
        };
        let assessment =
            cockpit_repository::assess_task_authorization(root, WI, &request, &runtime()).unwrap();
        assert!(!assessment.authorized, "out-of-scope path accepted: {path}");
        assert_eq!(assessment.next_action, "stop", "{path}");
    }
}

#[test]
fn caller_context_is_explicit_and_rechecked_after_termination() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let mut foreign = caller();
    foreign.actor = "human:owner".into();
    assert!(
        cockpit_repository::require_current_action_admission_with_caller(
            root,
            WI,
            "run_verification",
            &runtime(),
            Some(&foreign)
        )
        .is_err()
    );
    let request = intent("run_verification", &[]);
    assert!(
        cockpit_repository::assess_task_authorization(root, WI, &request, &runtime())
            .unwrap()
            .authorized
    );
    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .unwrap();
    let current =
        cockpit_repository::assess_task_authorization(root, WI, &request, &runtime()).unwrap();
    assert!(!current.authorized);
    assert_eq!(current.next_action, "stop");
    assert!(
        cockpit_repository::require_current_action_admission_with_caller(
            root,
            WI,
            "run_verification",
            &runtime(),
            Some(&caller())
        )
        .is_err()
    );
}

#[test]
fn a_node_budget_is_finite_reduced_and_rechecked_at_each_boundary() {
    let deadline = (chrono::Utc::now() + chrono::Duration::seconds(300)).to_rfc3339();
    let directory = fixture(&deadline, true);
    let root = directory.path();
    let bounded =
        cockpit_repository::task_authorization_timeout(root, WI, &runtime(), Some(&caller()), 900)
            .unwrap();
    assert!((1..=300).contains(&bounded));
    assert_eq!(
        cockpit_repository::task_authorization_timeout(root, WI, &runtime(), Some(&caller()), 42)
            .unwrap(),
        42
    );
    for ceiling in [0, 901, u64::MAX] {
        assert!(
            cockpit_repository::task_authorization_timeout(
                root,
                WI,
                &runtime(),
                Some(&caller()),
                ceiling
            )
            .is_err()
        );
    }
    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .unwrap();
    assert!(
        cockpit_repository::task_authorization_timeout(root, WI, &runtime(), Some(&caller()), 42)
            .is_err()
    );
}

#[test]
fn an_expired_caller_cannot_write_a_blocked_finish_outcome() {
    let directory = fixture("2000-01-01T00:00:00Z", true);
    let root = directory.path();
    let outcome = root.join(format!(".ai/work-items/active/{WI}.outcome.json"));
    let before = fs::read(&outcome).ok();
    assert!(
        cockpit_repository::finish_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
            .is_err()
    );
    assert_eq!(fs::read(outcome).ok(), before);
}

fn command_request(
    program: &str,
    args: &[&str],
) -> cockpit_repository::RepositoryVerificationRequest {
    cockpit_repository::RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        scope: vec!["README.md".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime().runtime_digest.to_string(),
        base_commit: None,
        workers: 1,
        work_item_id: Some(WI.into()),
        timeout_seconds: None,
        policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
    }
}

#[test]
fn actual_child_execution_requires_explicit_caller_and_declared_argv() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    cockpit_repository::checkpoint_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
        .unwrap();
    let expected = cockpit_repository::RepositoryVerificationRequest {
        base_commit: declared_verification_fixture::declared_base_revision(root, WI),
        ..command_request("git", &["diff", "--check"])
    };
    let missing_caller = crate::declared_verification_fixture::run_declared_request(
        root,
        &expected,
        &runtime(),
        None,
        |_, _, _| Ok(()),
    )
    .expect_err("a reviewed task requires its explicit caller")
    .to_string();
    assert!(
        missing_caller.contains("task_authorization_caller_required"),
        "{missing_caller}"
    );
    let foreign = command_request(
        "python3",
        &["-c", "open('foreign-marker', 'w').write('bad')"],
    );
    let undeclared = declared_verification_fixture::run_declared_request(
        root,
        &foreign,
        &runtime(),
        Some(&caller()),
        |_node, _pid, _started| Ok(()),
    )
    .expect_err("an undeclared command must not run")
    .to_string();
    assert!(
        undeclared.contains("verification_command_not_declared"),
        "{undeclared}"
    );
    assert!(!root.join("foreign-marker").exists());
    let execution = crate::declared_verification_fixture::run_declared_request(
        root,
        &expected,
        &runtime(),
        Some(&caller()),
        |_node, _pid, _started| Ok(()),
    )
    .unwrap();
    assert!(execution.receipt.passed);
    assert_eq!(execution.receipt.nodes_executed, 1);
    assert_eq!(execution.receipt.execution_records.len(), 1);
    let earlier_plan = declared_verification_fixture::freeze_declared_plan(
        root,
        std::slice::from_ref(&expected),
        &runtime(),
        Some(&caller()),
    )
    .unwrap();
    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .unwrap();
    assert!(
        crate::declared_verification_fixture::run_declared_request(
            root,
            &expected,
            &runtime(),
            Some(&caller()),
            |_node, _pid, _started| Ok(())
        )
        .is_err()
    );
    let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = std::sync::Arc::clone(&starts);
    let withdrawn = declared_verification_fixture::run_in_declared_plan(
        root,
        &earlier_plan,
        &expected,
        &runtime(),
        Some(&caller()),
        move |_node, _pid, _started| {
            observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        },
    )
    .expect_err("a plan frozen before withdrawal must not execute")
    .to_string();
    assert!(withdrawn.contains("task_authorization"), "{withdrawn}");
    assert_eq!(
        starts.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "withdrawn authorization must not start a process"
    );
}

fn resource_context(root: &Path) -> cockpit_protocol::ResourceFinalizationContext {
    cockpit_protocol::ResourceFinalizationContext {
        branch: "task-worker".into(),
        worktree: root.to_string_lossy().into_owned(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    }
}

#[test]
fn a_context_free_resource_plan_cannot_mutate_a_reviewed_task() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let before = fs::read(&path).unwrap();
    let result = cockpit_repository::plan_resource_finalization_with_runtime(
        root,
        WI,
        &resource_context(root),
        &runtime(),
    );
    assert!(
        result.is_err(),
        "an unbound resource call must be rejected before writing: {result:?}"
    );
    assert_eq!(fs::read(path).unwrap(), before);
}

fn allow_task_actions(root: &Path, actions: &[&str], closeout: &[&str]) {
    let path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut profile = contract["governanceProfile"].clone();
    profile["taskAuthorization"]["allowedActions"] = ::serde_json::json!(actions);
    profile["taskAuthorization"]["closeoutActions"] = ::serde_json::json!(closeout);
    profile["taskAuthorization"]["publicTarget"] = ::serde_json::json!({
        "provider":"github", "repository":"example/fixture", "baseBranch":"main"
    });
    amend_work_item_contract_with_runtime(root, WI, &::serde_json::json!({
        "schemaVersion":1,"changeId":"explicit-delivery-actions","expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
        "reason":"synthetic isolated owner specifies actual delivery actions and one target",
        "changes":[{"path":"/governanceProfile","operation":"replace","value":profile}]
    }), "synthetic isolated owner specifies actual delivery actions and one target", &runtime()).unwrap();
    preflight_work_item_with_runtime_report(root, &path, &runtime()).unwrap();
    record_owner(root);
}

#[test]
fn resource_writers_reject_expired_or_unbound_callers_before_reading_external_input() {
    for deadline in ["2000-01-01T00:00:00Z", "2099-01-01T00:00:00Z"] {
        let directory = fixture(deadline, true);
        let root = directory.path();
        let missing = root.join("must-not-read.json");
        for result in [
            cockpit_repository::record_resource_finalization_with_caller(
                root,
                WI,
                &missing,
                &runtime(),
                Some(&caller()),
            ),
            cockpit_repository::record_historical_finalization_recovery_with_caller(
                root,
                WI,
                &missing,
                &runtime(),
                Some(&caller()),
            ),
            cockpit_repository::verify_resource_finalization_with_caller(
                root,
                WI,
                &runtime(),
                Some(&caller()),
            ),
        ] {
            let error = result.unwrap_err().to_string();
            assert!(
                error.contains("task_authorization_"),
                "must reject the grant before missing external input: {error}"
            );
        }
        assert!(
            !root
                .join(format!(".ai/decisions/{WI}.finalize.json"))
                .exists()
        );
    }
}

fn prepare_reviewed_task_for_finish(root: &Path) {
    allow_task_actions(
        root,
        &[
            "checkpoint",
            "run_preflight",
            "run_verification",
            "finish",
            "archive_when_reviewed",
            "record_governance_controls",
            "finalize_resources",
            "record_finalization",
            "finalize_verify",
            "publish_native_closeout",
            "cleanup_auxiliary_resources",
        ],
        &["publish_native_closeout", "cleanup_auxiliary_resources"],
    );
    cockpit_repository::checkpoint_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
        .unwrap();
    let execution = declared_verification_fixture::run_declared_verification(
        root,
        WI,
        &runtime(),
        Some(&caller()),
    );
    assert!(execution.receipt.passed);
    cockpit_repository::record_verification_with_caller(
        root,
        WI,
        &serde_json::to_value(execution.receipt).unwrap(),
        &runtime(),
        &execution.final_snapshot,
        Some(&caller()),
    )
    .unwrap();
}

fn archive_reviewed_task(root: &Path) {
    prepare_reviewed_task_for_finish(root);
    cockpit_repository::finish_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
        .unwrap();
    cockpit_repository::archive_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
        .unwrap();
}

#[test]
fn an_archived_task_binds_only_its_owner_public_target_without_rewriting_the_archive() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    archive_reviewed_task(root);
    assert_eq!(status(root)["taskAuthorization"]["state"], "delivery_only");
    let path = root.join(format!(".ai/work-items/archive/{WI}.contract.json"));
    let before = fs::read(&path).unwrap();
    let mut context = resource_context(root);
    context.pull_request = "https://github.com/foreign/repo/pull/1".into();
    let result = cockpit_repository::plan_resource_finalization_with_caller(
        root,
        WI,
        &context,
        &runtime(),
        Some(&caller()),
    );
    assert!(result.unwrap_err().to_string().contains("outside_scope"));
    assert!(
        !root
            .join(format!(".ai/decisions/{WI}.resource-context.json"))
            .exists()
    );
    context = resource_context(root);
    let question = cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller(),
        action: "finalize_resources".into(),
        paths: vec![],
        public_target: Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: "github".into(),
            repository: "example/fixture".into(),
            base_branch: "main".into(),
        }),
    };
    let answer =
        cockpit_repository::assess_task_authorization(root, WI, &question, &runtime()).unwrap();
    assert!(answer.authorized);
    assert_eq!(
        answer.action_admitted, None,
        "the generic status lacks the input-specific plan; it must not invent a rejection"
    );
    assert_eq!(answer.next_action, "check_operation_boundary");
    let first = cockpit_repository::plan_resource_finalization_with_caller(
        root,
        WI,
        &context,
        &runtime(),
        Some(&caller()),
    )
    .unwrap();
    let replay = cockpit_repository::plan_resource_finalization_with_caller(
        root,
        WI,
        &context,
        &runtime(),
        Some(&caller()),
    )
    .unwrap();
    assert_eq!(first["resourceContext"], replay["resourceContext"]);
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(status(root)["taskAuthorization"]["state"], "delivery_only");
}

#[test]
fn an_archived_task_can_withdraw_once_and_cannot_continue_using_a_cached_caller() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    archive_reviewed_task(root);
    let request = termination(root, "withdrawn");
    let first =
        record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime()).unwrap();
    let replay =
        record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime()).unwrap();
    assert_eq!(first, replay);
    assert_eq!(status(root)["taskAuthorization"]["state"], "withdrawn");
    assert!(
        cockpit_repository::plan_resource_finalization_with_caller(
            root,
            WI,
            &resource_context(root),
            &runtime(),
            Some(&caller())
        )
        .is_err()
    );
}

#[test]
fn closing_a_task_keeps_only_the_explicit_native_closeout_actions() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    archive_reviewed_task(root);
    git(root, &["add", "-f", ".ai/work-items/archive"]);
    git(root, &["commit", "-qm", "publish exact archived fixture"]);
    cockpit_repository::close_work_item_with_structured_decision_and_runtime(
        root,
        WI,
        &cockpit_protocol::HumanDecision {
            decision: "confirmed".into(),
            actor: "fixture:isolated-owner".into(),
            authority_source: "fixture:synthetic-close-decision".into(),
            reason: "Isolated native close integration test; no external identity assertion."
                .into(),
            evidence_refs: vec![],
            policy_refs: vec![],
            decided_at: chrono::Utc::now().to_rfc3339(),
            resume_condition: None,
        },
        &runtime(),
    )
    .unwrap();
    assert_eq!(status(root)["taskAuthorization"]["state"], "closeout_only");
    for action in [
        "modify_source",
        "run_verification",
        "record_finalization",
        "finalize_resources",
    ] {
        let request = cockpit_protocol::TaskAuthorizationRequest {
            schema_version: 1,
            caller: caller(),
            action: action.into(),
            paths: vec![],
            public_target: None,
        };
        assert!(
            !cockpit_repository::assess_task_authorization(root, WI, &request, &runtime())
                .unwrap()
                .authorized,
            "closed task must not reopen {action}"
        );
    }
    let request = cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller(),
        action: "publish_native_closeout".into(),
        paths: vec![],
        public_target: Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: "github".into(),
            repository: "example/fixture".into(),
            base_branch: "main".into(),
        }),
    };
    assert!(
        cockpit_repository::assess_task_authorization(root, WI, &request, &runtime())
            .unwrap()
            .authorized
    );
    let terminal = termination(root, "completed");
    record_work_item_governance_controls_with_runtime(root, WI, &terminal, &runtime()).unwrap();
    assert_eq!(status(root)["taskAuthorization"]["state"], "completed");
    assert!(
        !cockpit_repository::assess_task_authorization(root, WI, &request, &runtime())
            .unwrap()
            .authorized
    );
}

#[test]
fn a_native_review_with_foreign_or_duplicate_bindings_is_never_authority() {
    for alteration in ["foreign", "duplicate", "missing"] {
        let directory = fixture("2099-01-01T00:00:00Z", true);
        let root = directory.path();
        let path = root.join(format!(".ai/decisions/{WI}.preflight-review.json"));
        let mut review: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        match alteration {
            "foreign" => {
                review["repositoryId"] =
                    ::serde_json::json!(Digest::sha256_bytes(b"foreign repository"));
                fs::write(&path, serde_json::to_vec(&review).unwrap()).unwrap();
            }
            "duplicate" => {
                let text = serde_json::to_string(&review).unwrap();
                fs::write(&path, text.replacen('{', "{\"schemaVersion\":1,", 1)).unwrap();
            }
            "missing" => fs::remove_file(path).unwrap(),
            _ => unreachable!(),
        }
        assert_ne!(status(root)["taskAuthorization"]["state"], "active");
        assert!(
            cockpit_repository::require_current_action_admission_with_caller(
                root,
                WI,
                "run_verification",
                &runtime(),
                Some(&caller())
            )
            .is_err()
        );
    }
}

#[cfg(unix)]
#[test]
fn symlinked_native_owner_input_cannot_become_a_resume_authority() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let path = root.join(format!(".ai/decisions/{WI}.preflight-review.json"));
    let retained = root.join("retained-owner-review.json");
    fs::rename(&path, &retained).unwrap();
    std::os::unix::fs::symlink(&retained, &path).unwrap();
    assert_ne!(status(root)["taskAuthorization"]["state"], "active");
    assert!(
        cockpit_repository::require_current_action_admission_with_caller(
            root,
            WI,
            "run_verification",
            &runtime(),
            Some(&caller())
        )
        .is_err()
    );
}

#[test]
fn task_authority_cannot_self_review_owner_only_changes() {
    let directory = fixture("2099-01-01T00:00:00Z", false);
    let root = directory.path();
    let path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut profile = contract["governanceProfile"].clone();
    profile["developmentReview"] = ::serde_json::json!({
        "schemaVersion":1,"reviewerActor":"agent:task-worker","authoritySource":"conversation:fixture-owner",
        "allowedChanges":["append_scenarios"],"preapprovedCommands":[]
    });
    profile["taskAuthorization"]["allowedActions"]
        .as_array_mut()
        .unwrap()
        .push(::serde_json::json!("review_development_amendment"));
    amend_work_item_contract_with_runtime(root, WI, &::serde_json::json!({
        "schemaVersion":1,"changeId":"explicit-owner-only-boundary","expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
        "reason":"synthetic owner retains sensitive decisions while delegating append-only review",
        "changes":[{"path":"/governanceProfile","operation":"replace","value":profile}]
    }), "synthetic owner retains sensitive decisions while delegating append-only review", &runtime()).unwrap();
    preflight_work_item_with_runtime_report(root, &path, &runtime()).unwrap();
    record_owner(root);
    let before = fs::read(&path).unwrap();
    let digest =
        cockpit_protocol::digest_json(&serde_json::from_slice::<Value>(&before).unwrap()).unwrap();
    let count = cockpit_repository::read_work_item_contract_amendments(root, WI)
        .unwrap()
        .len();
    for (index, change) in [
        ::serde_json::json!({"path":"/scope","operation":"add","value":"foreign/**"}),
        ::serde_json::json!({"path":"/goal","operation":"replace","value":"a different business goal"}),
        ::serde_json::json!({"path":"/acceptanceCriteria/0","operation":"replace","value":"skip the original proof"}),
        ::serde_json::json!({"path":"/verification/0","operation":"replace","value":"git --version"}),
        ::serde_json::json!({"path":"/governanceProfile/taskAuthorization/allowedActions","operation":"add","value":"finish"}),
    ].into_iter().enumerate() {
        let result = amend_work_item_contract_with_runtime(root, WI, &::serde_json::json!({
            "schemaVersion":1,"changeId":format!("refused-owner-change-{index}"),"expectedContractDigest":digest,
            "reason":"a local task grant cannot expand or weaken its owner decision",
            "developmentReview":{"assurance":"self_declared","actor":"agent:task-worker","authoritySource":"conversation:fixture-owner",
                "operations":["review_development_amendment"],"policyRefs":[],"evidenceRefs":[]},
            "changes":[change]
        }), "a local task grant cannot expand or weaken its owner decision", &runtime());
        assert!(result.is_err(), "owner-only change must remain refused: {result:?}");
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(cockpit_repository::read_work_item_contract_amendments(root, WI).unwrap().len(), count);
    }
}

#[test]
fn task_authorization_action_catalog_does_not_extend_the_task_grant() {
    let directory = fixture("2099-01-01T00:00:00Z", false);
    let root = directory.path();
    allow_task_actions(
        root,
        &[
            "review_development_amendment",
            "modify_source",
            "run_preflight",
        ],
        &[],
    );
    let existing = cockpit_repository::assess_task_authorization(
        root,
        WI,
        &intent("review_development_amendment", &[]),
        &runtime(),
    )
    .unwrap();
    assert!(existing.authorized, "{existing:?}");
    assert_eq!(existing.next_action, "check_operation_boundary");
    assert_eq!(existing.action_admitted, None);
    for question in [
        intent("unknown_task_action", &[]),
        intent("checkpoint", &[]),
        intent("modify_source", &[]),
    ] {
        let denied =
            cockpit_repository::assess_task_authorization(root, WI, &question, &runtime()).unwrap();
        assert!(!denied.authorized, "{question:?}");
        assert_eq!(denied.next_action, "stop");
    }
    let bounded = cockpit_repository::assess_task_authorization(
        root,
        WI,
        &intent("modify_source", &["README.md"]),
        &runtime(),
    )
    .unwrap();
    assert!(bounded.authorized);
    assert_eq!(bounded.next_action, "check_host_boundary");
}

#[test]
fn a_checkpoint_query_does_not_confuse_generic_status_with_its_native_phase_checks() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let request = cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller(),
        action: "checkpoint".into(),
        paths: vec![],
        public_target: None,
    };
    let assessment =
        cockpit_repository::assess_task_authorization(root, WI, &request, &runtime()).unwrap();
    assert!(assessment.authorized);
    assert_eq!(assessment.action_admitted, None);
    assert_eq!(assessment.next_action, "check_operation_boundary");
    cockpit_repository::checkpoint_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
        .unwrap();
    assert!(
        cockpit_repository::checkpoint_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
            .is_err(),
        "query guidance cannot waive native duplicate-checkpoint rejection"
    );
}

#[test]
fn resource_deletion_is_an_external_boundary_not_a_native_writer() {
    let directory = fixture("2099-01-01T00:00:00Z", false);
    let root = directory.path();
    allow_task_actions(root, &["run_preflight", "cleanup_resources"], &[]);
    let request = cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller(),
        action: "cleanup_resources".into(),
        paths: vec![],
        public_target: Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: "github".into(),
            repository: "example/fixture".into(),
            base_branch: "main".into(),
        }),
    };
    let assessment =
        cockpit_repository::assess_task_authorization(root, WI, &request, &runtime()).unwrap();
    assert!(assessment.authorized);
    assert_eq!(assessment.action_admitted, None);
    assert_eq!(assessment.next_action, "check_host_boundary");
}

#[test]
fn authority_withdrawal_keeps_an_exact_pending_finish_unpublished() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    prepare_reviewed_task_for_finish(root);
    let path = |name: &str| root.join(format!(".ai/work-items/active/{WI}.{name}"));
    let summary = path("summary.json");
    let before = fs::read(&summary).unwrap();
    cockpit_repository::finish_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
        .unwrap();
    let output_paths = [
        "outcome.json",
        "events.jsonl",
        "task-report.json",
        "task-report.md",
    ]
    .map(path);
    let exact = output_paths.each_ref().map(|path| fs::read(path).unwrap());
    fs::write(&summary, &before).unwrap();
    let outcome = cockpit_repository::outcome_v2_with_runtime(root, WI, &runtime()).unwrap();
    assert_eq!(outcome.state, cockpit_protocol::OutcomeState::Partial);
    assert!(outcome.task_outcome_report.is_none());
    record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &termination(root, "withdrawn"),
        &runtime(),
    )
    .unwrap();
    let retry =
        cockpit_repository::finish_work_item_with_caller(root, WI, &runtime(), Some(&caller()))
            .unwrap_err()
            .to_string();
    assert!(retry.contains("task_authorization_withdrawn"), "{retry}");
    let mut drifted_evidence = exact.clone();
    drifted_evidence[2].extend_from_slice(b"\n");
    fs::write(&output_paths[2], &drifted_evidence[2]).unwrap();
    let invalidated = status(root);
    assert_eq!(invalidated["lifecyclePhase"], "invalidated");
    assert_eq!(invalidated["verification"], "verified");
    assert_eq!(
        invalidated["completionDomains"]["workResult"],
        "invalidated"
    );
    assert_eq!(invalidated["taskAuthorization"]["state"], "withdrawn");
    assert!(
        !invalidated["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "finish")
    );
    let read_only = cockpit_repository::outcome_v2_with_runtime(root, WI, &runtime()).unwrap();
    assert_eq!(
        read_only.decision_state,
        Some(cockpit_core::DecisionState::Red)
    );
    assert!(read_only.task_outcome_report.is_none());

    let new = "WI-FRESH-AFTER-WITHDRAWAL";
    start_work_item_with_options(
        root,
        new,
        "start over as a new Work Item",
        "do not reuse a withdrawn grant",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: "agent:fresh-worker".into(),
                authority_source: "conversation:fresh-owner".into(),
                allowed_actions: vec!["run_preflight".into(), "checkpoint".into()],
                closeout_actions: vec![],
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let destination = root.join(format!(".ai/work-items/active/{new}.contract.json"));
    preflight_work_item_with_runtime_report(root, &destination, &runtime()).unwrap();
    assert!(
        cockpit_repository::checkpoint_work_item_with_caller(
            root,
            new,
            &runtime(),
            Some(&caller())
        )
        .unwrap_err()
        .to_string()
        .contains("task_authorization_caller_mismatch")
    );
    let current: Value = serde_json::from_slice(&fs::read(destination).unwrap()).unwrap();
    assert!(current["predecessorWorkItemId"].is_null());
    assert_eq!(
        current["governanceProfile"]["taskAuthorization"]["agentActor"],
        "agent:fresh-worker"
    );
    assert_eq!(fs::read(&summary).unwrap(), before);
    assert_eq!(
        output_paths.each_ref().map(|path| fs::read(path).unwrap()),
        drifted_evidence
    );
}

#[path = "task_authorization/registered_publication.rs"]
mod registered_publication;

#[test]
fn malformed_runtime_digest_cannot_be_accepted_even_with_recomputed_termination_record_digest() {
    let directory = fixture("2099-01-01T00:00:00Z", true);
    let root = directory.path();
    let request = termination(root, "withdrawn");
    let first = record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime())
        .expect("the exact authorized agent may withdraw its grant");
    assert_eq!(
        record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime())
            .expect("the valid terminal record is idempotent"),
        first
    );
    let grant = request["taskAuthorizationTermination"]["grantId"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap();
    let path = root.join(format!(
        ".ai/decisions/{WI}.task-authorization.{grant}.terminated.json"
    ));
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for invalid in [
        String::new(),
        "not-a-digest".to_owned(),
        "sha256:wrong".to_owned(),
        format!("sha256:{}", "A".repeat(64)),
    ] {
        let mut forged = original.clone();
        forged["runtimeDigest"] = serde_json::json!(invalid);
        forged.as_object_mut().unwrap().remove("recordDigest");
        forged["recordDigest"] = serde_json::json!(cockpit_protocol::digest_json(&forged).unwrap());
        let forged_bytes = serde_json::to_vec_pretty(&forged).unwrap();
        fs::write(&path, &forged_bytes).unwrap();
        let result =
            record_work_item_governance_controls_with_runtime(root, WI, &request, &runtime());
        assert!(
            result.is_err(),
            "recomputed recordDigest did not reject malformed runtimeDigest: {forged}"
        );
        assert_eq!(fs::read(&path).unwrap(), forged_bytes);
    }
}
