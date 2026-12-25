use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use cockpit_repository as repository;
use cockpit_repository::{
    QueryFailure, WorkItemStartOptions, amend_work_item_contract, archive_work_item, attach,
    checkpoint_work_item, finish_work_item, preflight_work_item,
    preflight_work_item_with_runtime_report, record_reopen_delegation, record_verification,
    reopen_archived_work_item_delegated_with_test_hooks, reopen_archived_work_item_with_test_hooks,
    repository_id, review_scope_amendment_delegated, start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[path = "support/declared_verification_fixture.rs"]
mod declared_verification_fixture;

const ID: &str = "WI-REOPEN";

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"test-runtime"),
    }
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
        ])
        .args(args)
        .current_dir(path)
        .output()
        .expect("git");
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn archived() -> tempfile::TempDir {
    archive_with_destination(Some((
        "origin",
        "github",
        "https://github.com/example/ai-cockpit/pull/1",
    )))
}

fn archive_with_destination(destination: Option<(&str, &str, &str)>) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path();
    git(path, &["init", "-q"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "baseline"]);
    attach(path).expect("attach");
    let (remote, provider, _) = destination.unwrap_or(("origin", "github", ""));
    git(
        path,
        &["update-ref", &format!("refs/remotes/{remote}/main"), "HEAD"],
    );
    let url = if provider == "gitlab" {
        "https://gitlab.com/example/ai-cockpit.git"
    } else {
        "https://github.com/example/ai-cockpit.git"
    };
    git(path, &["remote", "add", remote, url]);
    git(path, &["tag", "v1.1.3", "HEAD"]);
    start_work_item_with_options(
        path,
        ID,
        "local object-engineering change",
        "reopen after a post-archive gate failure",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            verification_commands: vec!["git diff --check".into()],
            ..Default::default()
        },
    )
    .expect("start");
    if let Some((remote, provider, review)) = destination {
        bind_reopen_test_destination(path, remote, provider, review);
    }
    let contract = path.join(format!(".ai/work-items/active/{ID}.contract.json"));
    preflight_work_item(path, &contract).expect("preflight");
    checkpoint_work_item(path, ID).expect("checkpoint");
    record_verification(
        path,
        ID,
        &json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(path, ID).expect("finish");
    archive_work_item(path, ID).expect("archive");
    fs::write(path.join("ci-failure.log"), b"scope_exceeded: docs/x.md\n").expect("log");
    directory
}

fn protected_archive() -> (tempfile::TempDir, cockpit_protocol::TaskAuthorizationCaller) {
    let directory = tempfile::tempdir().expect("temporary repository");
    let root = directory.path();
    git(root, &["init", "-q"]);
    git(
        root,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "archive fixture baseline",
        ],
    );
    attach(root).unwrap();
    let runtime = runtime();
    let caller = cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:fixture".into(),
        authority_source: "conversation:fixture".into(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    };
    cockpit_repository::start_work_item_with_options(
        root,
        ID,
        "create a historical protected fixture",
        "retain an immutable owner-reviewed archive",
        &["src/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "old work item verifies and closes under its own rules".into(),
            ],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: [
                    "checkpoint",
                    "run_preflight",
                    "run_verification",
                    "finish",
                    "archive_when_reviewed",
                ]
                .iter()
                .map(|action| (*action).into())
                .collect(),
                closeout_actions: Vec::new(),
                expires_at: None,
                public_target: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{ID}.contract.json"));
    preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    let summary: Value =
        serde_json::from_slice(&fs::read(active.join(format!("{ID}.summary.json"))).unwrap())
            .unwrap();
    cockpit_repository::record_work_item_governance_controls_with_runtime(
        root, ID, &json!({"decisionEvidence":{
            "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
            "workItemId":ID, "repositoryId":repository_id(root),
            "contractDigest":summary["preflightContractDigest"],
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(), "recordedBy":"human:fixture",
            "reason":"Initial owner decision for the synthetic old archive."
        }}), &runtime,
    ).unwrap();
    cockpit_repository::checkpoint_work_item_with_caller(root, ID, &runtime, Some(&caller))
        .unwrap();
    let run =
        declared_verification_fixture::run_declared_verification(root, ID, &runtime, Some(&caller));
    assert!(run.receipt.passed);
    cockpit_repository::record_verification_with_caller(
        root,
        ID,
        &serde_json::to_value(run.receipt).unwrap(),
        &runtime,
        &run.final_snapshot,
        Some(&caller),
    )
    .unwrap();
    cockpit_repository::finish_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    cockpit_repository::archive_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    (directory, caller)
}

#[test]
fn archived_recovery_policy_and_exact_withdrawal_do_not_mutate_the_archive_or_start_a_process() {
    let (directory, caller) = protected_archive();
    let root = directory.path();
    let runtime = runtime();
    let contract = root.join(format!(".ai/work-items/archive/{ID}.contract.json"));
    let summary = root.join(format!(".ai/work-items/archive/{ID}.summary.json"));
    let manifest = root.join(format!(".ai/work-items/archive/{ID}.archive.json"));
    let preserved = [&contract, &summary, &manifest].map(|path| fs::read(path).unwrap());
    let write = |controls: Value, caller| {
        cockpit_repository::record_work_item_governance_controls_with_caller(
            root, ID, &controls, &runtime, caller,
        )
    };
    let verify =
        json!({"operation":"recover_verification", "input":{"mode":"declared","stage":"task"}});
    let plan = || write(json!({"archivedRecoveryPlan":verify}), None).unwrap();
    let approve = |plan: &Value| {
        json!({"archivedRecoveryDecision": {
            "schemaVersion":1, "request":verify, "bindingDigest":plan["bindingDigest"],
            "decision":"approve", "recordedBy":"fixture-recorder", "reason":"exact synthetic decision",
            "expiresAt":(chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339()
        }})
    };
    let start = |caller| {
        cockpit_repository::require_protected_archived_verification_start(
            root, ID, &runtime, caller,
        )
    };
    let policy_path = root.join(".ai/policy.json");
    let configure = |mode: &str| {
        fs::write(&policy_path, serde_json::to_vec_pretty(&json!({
        "schemaVersion":1, "project":{"policyId":"fixture-recovery", "layer":"project", "rules":[{
            "operation":cockpit_protocol::ARCHIVED_VERIFICATION_RECOVERY_ACTION,
            "approvalMode":mode, "requiredEvidence":[cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE]
        }]}
    })).unwrap()).unwrap();
        git(root, &["add", "-f", "--", ".ai/policy.json"]);
        git(root, &["commit", "-qm", "approve fixture policy"]);
    };
    let absent = plan();
    assert_eq!(absent["decisionPolicy"], "local_decision_not_configured");
    assert!(
        write(approve(&absent), Some(&caller))
            .unwrap_err()
            .to_string()
            .contains("archived_recovery_held")
    );
    configure("single_authorized_human");
    let strong = plan();
    assert_eq!(strong["decisionPolicy"], "authenticated_owner_required");
    assert!(
        write(approve(&strong), Some(&caller))
            .unwrap_err()
            .to_string()
            .contains("independently authenticated owner")
    );
    configure("no_human_approval_for_low_risk");
    let allowed = plan();
    assert_eq!(allowed["decisionPolicy"], "local_self_declared");
    assert_eq!(allowed["recordedApprovalExists"], false);
    assert!(
        write(approve(&strong), Some(&caller))
            .unwrap_err()
            .to_string()
            .contains("binding_invalid_or_stale")
    );
    let input = approve(&allowed);
    assert!(
        write(input.clone(), None)
            .unwrap_err()
            .to_string()
            .contains("task_authorization_caller_required")
    );
    assert!(
        start(Some(&caller))
            .unwrap_err()
            .to_string()
            .contains("no current approval")
    );
    let recorded = write(input.clone(), Some(&caller)).unwrap();
    assert_eq!(recorded["provenance"], "local_self_declared");
    assert_eq!(recorded["ownerIdentityVerified"], false);
    assert_eq!(write(input.clone(), Some(&caller)).unwrap(), recorded);
    assert_eq!(plan()["recordedApprovalExists"], true);
    assert!(
        start(Some(&caller))
            .unwrap_err()
            .to_string()
            .contains("archived_verification_execution_held")
    );
    let observed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let callback_observed = observed.clone();
    let attempt = crate::declared_verification_fixture::run_declared_request(
        root,
        &cockpit_repository::RepositoryVerificationRequest {
            node_id: "project-command-0".into(),
            program: "git".into(),
            args: vec!["diff".into(), "--check".into()],
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: Some(ID.into()),
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
        },
        &runtime,
        Some(&caller),
        move |_node, _pid, _started| {
            callback_observed.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        },
    )
    .unwrap_err();
    assert!(
        attempt
            .to_string()
            .contains(&format!("active/{ID}.contract.json")),
        "an archived Work Item must not obtain a declared execution plan: {attempt}"
    );
    assert!(!observed.load(std::sync::atomic::Ordering::SeqCst));
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    let different_write = cockpit_repository::record_archived_verification_recovery_with_caller(
        root,
        ID,
        &cockpit_repository::ArchivedVerificationRecoveryRequest {
            reason: "test exact operation binding".into(),
            actor: "fixture-recorder".into(),
            authority_source: "conversation:fixture".into(),
            evidence_refs: vec!["archived verification".into()],
            policy_refs: vec![],
            verification_receipt: json!({"candidate":"not the declared process start"}),
        },
        &runtime,
        &snapshot,
        Some(&caller),
    )
    .unwrap_err();
    assert!(
        different_write.to_string().contains("no current approval"),
        "{different_write}"
    );
    let mut revoke = input;
    revoke["archivedRecoveryDecision"]["decision"] = json!("revoke");
    revoke["archivedRecoveryDecision"]
        .as_object_mut()
        .unwrap()
        .remove("expiresAt");
    write(revoke, Some(&caller)).unwrap();
    assert!(
        start(Some(&caller))
            .unwrap_err()
            .to_string()
            .contains("archived_recovery_authorization_revoked")
    );
    assert_eq!(plan()["recordedWithdrawalExists"], true);
    assert_eq!(
        [&contract, &summary, &manifest].map(|path| fs::read(path).unwrap()),
        preserved
    );
}

#[test]
fn archived_recovery_approval_requires_nonblank_recorder_and_reason() {
    let (directory, caller) = protected_archive();
    let root = directory.path();
    let runtime = runtime();
    let preserved_paths = ["contract", "summary", "archive"]
        .map(|suffix| root.join(format!(".ai/work-items/archive/{ID}.{suffix}.json")));
    let preserved = preserved_paths
        .each_ref()
        .map(|path| fs::read(path).unwrap());
    fs::write(
        root.join(".ai/policy.json"),
        serde_json::to_vec_pretty(&json!({
            "schemaVersion":1, "project":{"policyId":"fixture-recovery-evidence","layer":"project","rules":[{
                "operation":cockpit_protocol::ARCHIVED_VERIFICATION_RECOVERY_ACTION,
                "approvalMode":"no_human_approval_for_low_risk",
                "requiredEvidence":[cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE]
            }]}
        })).unwrap(),
    ).unwrap();
    git(root, &["add", "-f", "--", ".ai/policy.json"]);
    git(
        root,
        &["commit", "-qm", "configure synthetic recovery evidence"],
    );
    let request =
        json!({"operation":"recover_verification","input":{"mode":"declared","stage":"task"}});
    let controls = |value: Value, caller| {
        cockpit_repository::record_work_item_governance_controls_with_caller(
            root, ID, &value, &runtime, caller,
        )
    };
    let plan = controls(json!({"archivedRecoveryPlan":request}), None).unwrap();
    assert_eq!(plan["decisionPolicy"], "local_self_declared");
    let input = json!({"archivedRecoveryDecision":{
        "schemaVersion":1,"request":request,"bindingDigest":plan["bindingDigest"],
        "decision":"approve","recordedBy":"fixture-recorder","reason":"exact synthetic evidence",
        "expiresAt":(chrono::Utc::now()+chrono::Duration::hours(2)).to_rfc3339()
    }});
    let approval = controls(input.clone(), Some(&caller)).unwrap();
    let key = plan["bindingDigest"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap();
    let path = root.join(format!(
        ".ai/decisions/{ID}.archived-recovery-authorization.{key}.json"
    ));
    let original = fs::read(&path).unwrap();
    let start = || {
        cockpit_repository::require_protected_archived_verification_start(
            root,
            ID,
            &runtime,
            Some(&caller),
        )
    };
    assert!(
        start()
            .unwrap_err()
            .to_string()
            .contains("archived_verification_execution_held")
    );
    for field in ["recordedBy", "reason"] {
        for invalid in [None, Some(Value::Null), Some(json!(" \t\n\u{2003}"))] {
            let mut substituted = approval.clone();
            if let Some(invalid) = invalid {
                substituted[field] = invalid;
            } else {
                substituted.as_object_mut().unwrap().remove(field);
            }
            let bytes = serde_json::to_vec_pretty(&substituted).unwrap();
            fs::write(&path, &bytes).unwrap();
            let refused = start().unwrap_err().to_string();
            assert!(
                refused.contains("archived_recovery_authorization_stale_invalid_or_expired"),
                "{field}: {refused}"
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert_eq!(
                preserved_paths
                    .each_ref()
                    .map(|path| fs::read(path).unwrap()),
                preserved
            );
        }
    }
    fs::write(&path, &original).unwrap();
    assert!(
        start()
            .unwrap_err()
            .to_string()
            .contains("archived_verification_execution_held")
    );

    let mut malformed = approval;
    malformed.as_object_mut().unwrap().remove("recordedBy");
    let malformed_bytes = serde_json::to_vec_pretty(&malformed).unwrap();
    fs::write(&path, &malformed_bytes).unwrap();
    let mut revoke = input;
    revoke["archivedRecoveryDecision"]["decision"] = json!("revoke");
    revoke["archivedRecoveryDecision"]
        .as_object_mut()
        .unwrap()
        .remove("expiresAt");
    controls(revoke, Some(&caller))
        .expect("withdrawal of a present malformed approval remains a conservative denial");
    assert!(
        start()
            .unwrap_err()
            .to_string()
            .contains("archived_recovery_authorization_revoked")
    );
    assert_eq!(fs::read(&path).unwrap(), malformed_bytes);
    assert_eq!(
        preserved_paths
            .each_ref()
            .map(|path| fs::read(path).unwrap()),
        preserved
    );
}

#[test]
fn archived_reopen_uses_only_the_exact_local_decision_before_host_observation() {
    let (directory, caller) = protected_archive();
    let root = directory.path();
    let runtime = runtime();
    fs::write(
        root.join("ci-failure.log"),
        b"fixture: archived contract gate failed\n",
    )
    .unwrap();
    let policy = serde_json::to_vec_pretty(&json!({
        "schemaVersion":1, "project":{"policyId":"fixture-reopen", "layer":"project", "rules":[{
            "operation":cockpit_protocol::REOPEN_ARCHIVED_WORK_ITEM_ACTION,
            "approvalMode":"no_human_approval_for_low_risk",
            "requiredEvidence":[cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE]
        }]}
    }))
    .unwrap();
    fs::write(root.join(".ai/policy.json"), &policy).unwrap();
    let reopen = receipt(root);
    let request = json!({"operation":"reopen", "input":reopen});
    let controls = |input: Value, caller| {
        cockpit_repository::record_work_item_governance_controls_with_caller(
            root, ID, &input, &runtime, caller,
        )
    };
    let plan = || controls(json!({"archivedRecoveryPlan":request}), None).unwrap();
    assert_eq!(
        plan()["decisionPolicy"],
        "local_decision_not_configured",
        "working-copy policy is not trusted"
    );
    git(root, &["add", "-f", "--", ".ai/policy.json"]);
    git(root, &["commit", "-qm", "approve fixture policy"]);
    let confirmed = plan();
    assert_eq!(confirmed["decisionPolicy"], "local_self_declared");
    let apply = |input: &Value| {
        cockpit_repository::reopen_archived_work_item_with_caller(
            root,
            ID,
            Some(input),
            &runtime,
            Some(&caller),
        )
    };
    assert!(
        apply(&reopen)
            .unwrap_err()
            .to_string()
            .contains("no current approval")
    );
    controls(json!({"archivedRecoveryDecision": {
        "schemaVersion":1, "request":request, "bindingDigest":confirmed["bindingDigest"],
        "decision":"approve", "recordedBy":"fixture-recorder", "reason":"exact synthetic reopen decision",
        "expiresAt":(chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339()
    }}), Some(&caller)).unwrap();
    let existing_next_gate = apply(&reopen).unwrap_err().to_string();
    assert!(
        existing_next_gate.contains("legacy_reopen_destination_unavailable"),
        "{existing_next_gate}"
    );
    let mut changed_request = reopen.clone();
    changed_request["reason"] = json!("different request must not borrow the existing decision");
    let denied = apply(&changed_request).unwrap_err().to_string();
    assert!(denied.contains("no current approval"), "{denied}");
    fs::write(root.join("ci-failure.log"), b"different fixture evidence\n").unwrap();
    let denied = apply(&reopen).unwrap_err().to_string();
    assert!(denied.contains("no current approval"), "{denied}");
    assert!(
        !root
            .join(format!(".ai/work-items/active/{ID}.contract.json"))
            .exists()
    );
}

fn manifest_digest(path: &Path) -> String {
    let manifest: Value = serde_json::from_slice(
        &fs::read(path.join(format!(".ai/work-items/archive/{ID}.archive.json")))
            .expect("manifest"),
    )
    .expect("json");
    cockpit_protocol::digest_json(&manifest)
        .expect("digest")
        .to_string()
}

fn minutes_ago(minutes: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::minutes(minutes))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn receipt(path: &Path) -> Value {
    json!({
        "schemaVersion": 1,
        "decisionId": "work-item-reopen",
        "workItemId": ID,
        "repositoryId": repository_id(path).to_string(),
        "archiveManifestDigest": manifest_digest(path),
        "trigger": "contract_gate_failure",
        "failureEvidenceRefs": ["ci-failure.log"],
        "releaseTag": "v1.1.3",
        "actor": "TEST-ACTOR",
        "authoritySource": "TEST-AUTHORITY",
        "reason": "scope omitted own documentation",
        "resumeCondition": "scope corrected and re-verified",
        "decidedAt": minutes_ago(1),
        "runtimeVersion": "test-runtime",
        "runtimeDigest": Digest::sha256_bytes(b"test-runtime").to_string(),
    })
}

#[derive(Clone)]
enum Answer {
    Ok(String),
    NotFound,
    Unknown,
}

fn fake(
    path: &Path,
    overrides: Vec<(&'static str, Answer)>,
) -> impl Fn(&str, &str) -> Result<String, QueryFailure> {
    fake_for_remote(path, "origin", overrides)
}

fn fake_for_remote(
    path: &Path,
    remote: &str,
    overrides: Vec<(&'static str, Answer)>,
) -> impl Fn(&str, &str) -> Result<String, QueryFailure> {
    let main = git(
        path,
        &[
            "rev-parse",
            &format!("refs/remotes/{remote}/main^{{commit}}"),
        ],
    );
    let tag = git(path, &["rev-parse", "v1.1.3^{commit}"]);
    move |api, _jq| {
        let answer = overrides
            .iter()
            .find(|(key, _)| api.ends_with(key))
            .map(|(_, answer)| answer.clone())
            .unwrap_or_else(|| {
                if api == "repos/example/ai-cockpit" {
                    Answer::Ok("main".into())
                } else if api.ends_with("/branches/main") {
                    Answer::Ok(main.clone())
                } else if api.contains("/releases/tags/") {
                    Answer::NotFound
                } else if api.ends_with("/git/ref/tags/v1.1.3") {
                    Answer::Ok("tagobject".into())
                } else if api.contains("/git/ref/tags/") {
                    Answer::NotFound
                } else if api.ends_with("/commits/refs/tags/v1.1.3") {
                    Answer::Ok(tag.clone())
                } else {
                    Answer::Unknown
                }
            });
        match answer {
            Answer::Ok(value) => Ok(value),
            Answer::NotFound => Err(QueryFailure::NotFound),
            Answer::Unknown => Err(QueryFailure::Unknown("injected query failure".into())),
        }
    }
}

fn reopen(path: &Path, value: &Value) -> Result<Value, impl std::fmt::Debug + std::fmt::Display> {
    reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        value,
        &runtime(),
        &|_| Ok(()),
        &fake(path, vec![]),
    )
}

fn archive_bytes(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(path.join(".ai/work-items/archive")).expect("archive") {
        let entry = entry.expect("entry");
        files.push((
            entry.file_name().to_string_lossy().into_owned(),
            fs::read(entry.path()).expect("bytes"),
        ));
    }
    files.sort();
    files
}

fn rejected(path: &Path, value: &Value, needle: &str) {
    let before = archive_bytes(path);
    let error = reopen(path, value)
        .expect_err("reopen must be refused")
        .to_string();
    assert!(error.contains(needle), "expected `{needle}` in `{error}`");
    assert_eq!(before, archive_bytes(path), "archive must be untouched");
    assert!(
        !path
            .join(format!(".ai/work-items/active/{ID}.contract.json"))
            .exists(),
        "no active record may appear"
    );
    assert!(!path.join(".ai/work-items/archive-history").exists());
}

#[test]
fn reopen_preserves_history_and_returns_to_checkpointed() {
    let directory = archived();
    let path = directory.path();
    let before = archive_bytes(path);
    let result = reopen(path, &receipt(path)).expect("reopen");
    assert_eq!(result["lifecycle"], "checkpointed");
    let history = path.join(format!(".ai/work-items/archive-history/{ID}/1"));
    for (name, bytes) in &before {
        assert_eq!(
            &fs::read(history.join(name)).expect("history copy"),
            bytes,
            "{name}"
        );
    }
    assert!(
        fs::read_dir(path.join(".ai/work-items/archive"))
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(true)
    );
    assert!(
        path.join(format!(".ai/work-items/active/{ID}.contract.json"))
            .is_file()
    );
    let receipt_path = path.join(result["receiptPath"].as_str().expect("receipt path"));
    assert!(receipt_path.is_file());
}

fn reopened_without_interference() -> tempfile::TempDir {
    let directory = archived();
    let path = directory.path();
    reopen(path, &receipt(path)).expect("reopen");
    fs::remove_file(path.join("ci-failure.log")).expect("remove log");
    assert!(git(path, &["status", "--porcelain", "--", ":!.ai"]).is_empty());
    directory
}

#[test]
fn verification_whose_identity_still_matches_is_reused_after_reopen() {
    let directory = reopened_without_interference();
    let root = directory.path();
    let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
    let previous = fs::read(&evidence).unwrap();
    let history = root.join(format!(".ai/work-items/archive-history/{ID}/1"));
    let original: Vec<_> = fs::read_dir(&history)
        .unwrap()
        .map(|item| {
            let path = item.unwrap().path();
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    finish_work_item(root, ID).expect("an unchanged candidate keeps its evidence");
    assert_eq!(fs::read(&evidence).unwrap(), previous);
    for (path, bytes) in original {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn reopened_report_without_exact_current_custody_is_preserved() {
    for damaged in ["task-report.md", "task-report.json", "receipt"] {
        let directory = reopened_without_interference();
        let root = directory.path();
        let active = root.join(".ai/work-items/active");
        let file = active.join(format!("{ID}.{damaged}"));
        match damaged {
            "task-report.md" => fs::write(&file, b"unrelated report").unwrap(),
            "task-report.json" => fs::remove_file(&file).unwrap(),
            _ => {
                let record = fs::read_dir(root.join(".ai/decisions"))
                    .unwrap()
                    .map(|item| item.unwrap().path())
                    .find(|path| {
                        path.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with(&format!("{ID}.reopen."))
                    })
                    .unwrap();
                fs::remove_file(record).unwrap();
            }
        }
        let snapshot = || {
            std::fs::read_dir(&active)
                .unwrap()
                .filter_map(|item| {
                    let path = item.unwrap().path();
                    path.is_file()
                        .then(|| (path.clone(), fs::read(path).unwrap()))
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let before = snapshot();
        let error = finish_work_item(root, ID).unwrap_err().to_string();
        assert!(
            error.contains("finish_unjournaled_report_preserved"),
            "{damaged}: {error}"
        );
        assert_eq!(snapshot(), before);
    }
}

#[test]
fn verification_is_stale_once_the_contract_is_corrected() {
    let directory = reopened_without_interference();
    let path = directory.path();
    amend_work_item_contract(
        path,
        ID,
        &json!({"scopeAppend": ["docs/own.md"]}),
        "scope fix",
    )
    .expect("amend");
    let summary: Value = serde_json::from_slice(
        &fs::read(path.join(format!(".ai/work-items/active/{ID}.summary.json"))).expect("summary"),
    )
    .expect("json");
    assert_eq!(summary["state"], "checkpointed");
    assert_eq!(
        summary["verification"],
        json!([]),
        "old verification is withdrawn"
    );
    assert!(
        summary["verificationInvalidatedByContractAmendment"].is_object(),
        "the invalidation is recorded explicitly"
    );
    let message = finish_work_item(path, ID)
        .expect_err("finish must refuse stale evidence")
        .to_string();
    assert!(
        message.contains("Outcome projection") && message.contains("predecessor facts"),
        "unexpected refusal: {message}"
    );
}

#[test]
fn reopen_then_reverify_finish_and_rearchive_keeps_both_generations() {
    let directory = archived();
    let path = directory.path();
    reopen(path, &receipt(path)).expect("reopen");
    fs::remove_file(path.join("ci-failure.log")).expect("remove log");
    record_verification(
        path,
        ID,
        &json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("fresh verification");
    finish_work_item(path, ID).expect("finish");
    archive_work_item(path, ID).expect("re-archive");
    assert!(
        path.join(format!(".ai/work-items/archive/{ID}.archive.json"))
            .is_file()
    );
    assert!(
        path.join(format!(".ai/work-items/archive-history/{ID}/1"))
            .is_dir()
    );
}

#[test]
fn unauthorized_reopen_is_refused_without_mutation() {
    let directory = archived();
    let path = directory.path();
    for (field, replacement, needle) in [
        ("actor", json!(""), "actor"),
        ("authoritySource", json!("  "), "authoritySource"),
        ("reason", json!(""), "reason"),
        ("decidedAt", json!("yesterday"), "RFC 3339"),
        ("trigger", json!("because"), "trigger"),
        ("failureEvidenceRefs", json!([]), "failure evidence"),
        ("failureEvidenceRefs", json!(["missing.log"]), "missing.log"),
        ("failureEvidenceRefs", json!(["../escape"]), "../escape"),
        ("decidedAt", json!("2999-01-01T00:00:00Z"), "in the future"),
        ("runtimeDigest", json!("sha256:00"), "Runtime identity"),
        ("workItemId", json!("WI-OTHER"), "identity"),
        ("repositoryId", json!("sha256:11"), "identity"),
        (
            "archiveManifestDigest",
            json!("sha256:22"),
            "binds archive manifest",
        ),
    ] {
        let mut value = receipt(path);
        value[field] = replacement;
        rejected(path, &value, needle);
    }
    let mut unknown = receipt(path);
    unknown["extra"] = json!(true);
    rejected(path, &unknown, "invalid reopen decision");
}

#[test]
fn archive_already_on_default_branch_is_never_reopened() {
    let directory = archived();
    let path = directory.path();
    git(path, &["add", "-A", ".ai"]);
    git(path, &["commit", "-q", "-m", "archive"]);
    git(path, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    rejected(path, &receipt(path), "default branch");
}

#[test]
fn closed_or_finalized_work_item_is_never_reopened() {
    for suffix in ["close", "retirement", "finalize"] {
        let directory = archived();
        let path = directory.path();
        let decisions = path.join(".ai/decisions");
        fs::create_dir_all(&decisions).expect("decisions");
        fs::write(decisions.join(format!("{ID}.{suffix}.json")), b"{}").expect("record");
        rejected(path, &receipt(path), "refused");
    }
}

#[test]
fn existing_history_is_never_overwritten() {
    let directory = archived();
    let path = directory.path();
    let history = path.join(format!(".ai/work-items/archive-history/{ID}/1"));
    fs::create_dir_all(&history).expect("history");
    fs::write(history.join("sentinel"), b"original").expect("sentinel");
    reopen(path, &receipt(path)).expect("reopen uses next sequence");
    assert_eq!(
        fs::read(history.join("sentinel")).expect("sentinel"),
        b"original"
    );
    assert!(
        path.join(format!(".ai/work-items/archive-history/{ID}/2"))
            .is_dir()
    );
}

#[test]
fn tampered_archive_is_refused() {
    let directory = archived();
    let path = directory.path();
    let value = receipt(path);
    let contract = path.join(format!(".ai/work-items/archive/{ID}.contract.json"));
    let mut bytes = fs::read(&contract).expect("contract");
    bytes.push(b' ');
    fs::write(&contract, bytes).expect("tamper");
    let error = reopen(path, &value).expect_err("tamper");
    assert!(!error.to_string().is_empty());
    assert!(!path.join(".ai/work-items/archive-history").exists());
}

#[test]
fn active_work_item_is_not_reopenable() {
    let directory = archived();
    let path = directory.path();
    let value = receipt(path);
    reopen(path, &value).expect("first reopen");
    let error = reopen(path, &value).expect_err("second");
    assert!(!error.to_string().is_empty());
}

fn fail_at(step: &'static str) -> impl Fn(&str) -> std::io::Result<()> {
    move |name| {
        if name == step {
            Err(std::io::Error::other(format!("injected failure at {name}")))
        } else {
            Ok(())
        }
    }
}

#[test]
fn migration_failure_restores_the_archive_and_leaves_no_partial_state() {
    let directory = archived();
    let path = directory.path();
    let before = archive_bytes(path);
    let error = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &receipt(path),
        &runtime(),
        &fail_at("after_archive_removed"),
        &fake(path, vec![]),
    )
    .expect_err("injected migration failure")
    .to_string();
    assert!(error.contains("injected failure"), "{error}");
    assert_eq!(
        before,
        archive_bytes(path),
        "archive restored byte-for-byte"
    );
    assert!(
        !path
            .join(format!(".ai/work-items/active/{ID}.contract.json"))
            .exists()
    );
    assert!(
        !path
            .join(".ai/work-items/archive-history")
            .join(ID)
            .join("1")
            .exists()
    );
}

#[test]
fn failed_restore_keeps_the_history_backup_and_says_where_it_is() {
    let directory = archived();
    let path = directory.path();
    let before = archive_bytes(path);
    let hook = |name: &str| match name {
        "after_archive_removed" | "rollback_restore" => {
            Err(std::io::Error::other(format!("injected failure at {name}")))
        }
        _ => Ok(()),
    };
    let error = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &receipt(path),
        &runtime(),
        &hook,
        &fake(path, vec![]),
    )
    .expect_err("migration and restore both fail")
    .to_string();
    assert!(
        error.contains("automatic restore also failed") && error.contains("archive-history"),
        "{error}"
    );
    let history = path.join(format!(".ai/work-items/archive-history/{ID}/1"));
    for (name, bytes) in &before {
        assert_eq!(
            &fs::read(history.join(name)).expect("backup kept"),
            bytes,
            "{name}"
        );
    }
}

#[test]
fn retry_failure_after_reopen_keeps_the_active_state_and_reports_it() {
    let directory = archived();
    let path = directory.path();
    let result = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &receipt(path),
        &runtime(),
        &fail_at("before_retry"),
        &fake(path, vec![]),
    )
    .expect("the reopen itself completed");
    assert_eq!(result["lifecycle"], "restored_retry_pending");
    assert!(
        result["retryError"]
            .as_str()
            .expect("retry error")
            .contains("injected failure")
    );
    assert!(
        result["nextAction"]
            .as_str()
            .expect("next action")
            .contains("work-item recover")
    );
    assert!(
        path.join(format!(".ai/work-items/active/{ID}.contract.json"))
            .is_file()
    );
    assert!(
        path.join(format!(".ai/work-items/archive-history/{ID}/1"))
            .is_dir()
    );
    assert!(
        path.join(result["receiptPath"].as_str().expect("receipt"))
            .is_file()
    );
}

fn refused_by_observation(
    path: &Path,
    overrides: Vec<(&'static str, Answer)>,
    tag: &str,
    needle: &str,
) {
    let before = archive_bytes(path);
    let mut value = receipt(path);
    value["releaseTag"] = json!(tag);
    let error = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &value,
        &runtime(),
        &|_| Ok(()),
        &fake(path, overrides),
    )
    .expect_err("observation must refuse the reopen")
    .to_string();
    assert!(error.contains(needle), "expected `{needle}` in `{error}`");
    assert_eq!(before, archive_bytes(path), "archive must be untouched");
    assert!(!path.join(".ai/work-items/archive-history").exists());
}

#[test]
fn a_different_default_branch_than_github_reports_is_refused() {
    let directory = archived();
    let path = directory.path();
    refused_by_observation(
        path,
        vec![
            ("repos/example/ai-cockpit", Answer::Ok("develop".into())),
            ("/branches/develop", Answer::Ok("1".repeat(40))),
        ],
        "v1.1.3",
        "origin/develop is missing",
    );
    refused_by_observation(
        path,
        vec![("/branches/main", Answer::Ok("2".repeat(40)))],
        "v1.1.3",
        "fetch and retry",
    );
}

#[test]
fn a_tag_that_is_not_this_work_items_candidate_is_refused() {
    let directory = archived();
    let path = directory.path();
    git(path, &["tag", "v7.7.7", "HEAD"]);
    git(
        path,
        &["commit", "-q", "--allow-empty", "-m", "later finish"],
    );
    git(path, &["tag", "-f", "v1.1.3", "HEAD"]);
    refused_by_observation(path, vec![], "v8.8.8", "exists neither here nor on GitHub");
    refused_by_observation(path, vec![], "v7.7.7", "does not belong to this Work Item");
    refused_by_observation(
        path,
        vec![("/commits/refs/tags/v1.1.3", Answer::Ok("3".repeat(40)))],
        "v1.1.3",
        "GitHub tag `v1.1.3` peels to",
    );
    refused_by_observation(path, vec![], "-bad", "malformed");
}

#[test]
fn local_tag_object_changes_after_observation_refuse_before_archive_writes() {
    let directory = archived();
    let path = directory.path();
    let before = archive_bytes(path);
    let response = fake(path, vec![]);
    let input = receipt(path);
    let query = |endpoint: &str, jq: &str| {
        let answer = response(endpoint, jq);
        if endpoint.ends_with("/commits/refs/tags/v1.1.3") {
            git(
                path,
                &[
                    "tag",
                    "-f",
                    "-a",
                    "v1.1.3",
                    "HEAD",
                    "-m",
                    "changed tag object",
                ],
            );
        }
        answer
    };
    let error = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &input,
        &runtime(),
        &|_| panic!("no archive mutation hook may run"),
        &query,
    )
    .expect_err("same peeled commit cannot substitute the original tag object")
    .to_string();
    assert!(
        error.contains("references changed after observation"),
        "{error}"
    );
    assert_eq!(before, archive_bytes(path));
    assert!(!path.join(".ai/work-items/archive-history").exists());
    assert!(
        !path
            .join(format!(".ai/work-items/active/{ID}.contract.json"))
            .exists()
    );
}

#[test]
fn existing_non_commit_tag_is_not_absent_and_never_queries_the_provider() {
    let directory = archived();
    let path = directory.path();
    let before = archive_bytes(path);
    let tree = git(path, &["rev-parse", "HEAD^{tree}"]);
    git(
        path,
        &["tag", "-f", "-a", "v1.1.3", &tree, "-m", "tree tag"],
    );
    let error = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &receipt(path),
        &runtime(),
        &|_| panic!("no archive mutation hook may run"),
        &|_, _| panic!("invalid local tag must not query the provider"),
    )
    .expect_err("an existing tree tag cannot be treated as absent")
    .to_string();
    assert!(error.contains("existing local release tag"), "{error}");
    assert_eq!(before, archive_bytes(path));
    assert!(!path.join(".ai/work-items/archive-history").exists());
    assert!(
        !path
            .join(format!(".ai/work-items/active/{ID}.contract.json"))
            .exists()
    );
}

#[test]
fn an_existing_release_or_any_unanswered_query_stops_the_reopen() {
    let directory = archived();
    let path = directory.path();
    refused_by_observation(
        path,
        vec![("/releases/tags/v1.1.3", Answer::Ok("v1.1.3".into()))],
        "v1.1.3",
        "existing GitHub Release",
    );
    for (key, label) in [
        ("repos/example/ai-cockpit", "default branch query"),
        ("/branches/main", "default branch commit query"),
        ("/releases/tags/v1.1.3", "Release lookup"),
        ("/git/ref/tags/v1.1.3", "tag query"),
        ("/commits/refs/tags/v1.1.3", "tag commit query"),
    ] {
        refused_by_observation(path, vec![(key, Answer::Unknown)], "v1.1.3", "is unknown");
        let _ = label;
    }
}

fn git_stdin(path: &Path, args: &[&str], input: &str) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .args(args)
        .current_dir(path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("git");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn an_unreadable_default_branch_object_stops_instead_of_reading_as_unmerged() {
    let directory = archived();
    let path = directory.path();
    let blob = git_stdin(path, &["hash-object", "-w", "--stdin"], "content\n");
    let tree = git_stdin(path, &["mktree"], &format!("100644 blob {blob}\tREADME\n"));
    let commit = git(
        path,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "commit-tree",
            &tree,
            "-m",
            "default",
        ],
    );
    git(path, &["update-ref", "refs/remotes/origin/main", &commit]);
    let object = path.join(".git/objects").join(&tree[..2]).join(&tree[2..]);
    let mut permissions = fs::metadata(&object).expect("loose tree").permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&object, permissions).expect("writable");
    fs::write(&object, b"damaged").expect("damage");
    refused_by_observation(path, vec![], "v1.1.3", "cannot be read");
}

#[test]
fn an_unused_tag_is_accepted_only_when_it_is_the_release_the_finish_commit_declares() {
    let directory = archived();
    let path = directory.path();
    fs::write(
        path.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.1.4\"\n",
    )
    .expect("manifest");
    git(path, &["add", "Cargo.toml"]);
    git(path, &["commit", "-q", "-m", "declare 1.1.4"]);
    refused_by_observation(
        path,
        vec![],
        "v1.1.5",
        "declared by the finish commit (1.1.4)",
    );
    let mut value = receipt(path);
    value["releaseTag"] = json!("v1.1.4");
    let result = reopen(path, &value).expect("the declared, unused release tag is accepted");
    assert_eq!(result["lifecycle"], "checkpointed");
}

fn days_from_now(days: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::days(days))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn delegation_receipt(path: &Path) -> Value {
    json!({
        "schemaVersion": 1,
        "decisionId": "work-item-reopen-delegation",
        "workItemId": ID,
        "repositoryId": repository_id(path).to_string(),
        "releaseTag": "v1.1.3",
        "triggers": ["hosted_ci_failure"],
        "maxReopens": 2,
        "expiresAt": days_from_now(7),
        "actor": "TEST-OWNER",
        "authoritySource": "TEST-AUTHORITY",
        "reason": "allow repair of hosted CI failures before release",
        "decidedAt": minutes_ago(1),
        "runtimeVersion": "test-runtime",
        "runtimeDigest": Digest::sha256_bytes(b"test-runtime").to_string(),
    })
}

fn commit_archive(path: &Path) {
    git(path, &["add", "-A", ".ai"]);
    git(path, &["commit", "-q", "-m", "archive"]);
}

const FAILED_EXECUTION: &str =
    "completed\tfailure\thttps://github.com/example/ai-cockpit/actions/runs/101";

fn fake_ci(
    path: &Path,
    listing: Answer,
    overrides: Vec<(&'static str, Answer)>,
) -> impl Fn(&str, &str) -> Result<String, QueryFailure> {
    let base = fake(path, overrides);
    move |api, jq| {
        if api.contains("/actions/runs?head_sha=") {
            return match &listing {
                Answer::Ok(text) => Ok(text.clone()),
                Answer::NotFound => Err(QueryFailure::NotFound),
                Answer::Unknown => Err(QueryFailure::Unknown("injected query failure".into())),
            };
        }
        base(api, jq)
    }
}

fn delegated(
    path: &Path,
    query: &dyn Fn(&str, &str) -> Result<String, QueryFailure>,
) -> Result<Value, impl std::fmt::Debug + std::fmt::Display> {
    reopen_archived_work_item_delegated_with_test_hooks(path, ID, &runtime(), &|_| Ok(()), query)
}

fn delegated_refused(
    path: &Path,
    query: &dyn Fn(&str, &str) -> Result<String, QueryFailure>,
    needle: &str,
) {
    let before = archive_bytes(path);
    let error = delegated(path, query)
        .expect_err("the delegated reopen must be refused")
        .to_string();
    assert!(error.contains(needle), "expected `{needle}` in `{error}`");
    assert_eq!(before, archive_bytes(path), "archive must be untouched");
    assert!(!path.join(".ai/work-items/archive-history").exists());
}

#[cfg(unix)]
#[test]
fn strict_delegated_reopen_cannot_reuse_a_preapproved_candidate_with_an_old_timestamp() {
    const FIXTURE: &str = "COCKPIT_STRICT_DELEGATED_REOPEN_FIXTURE";
    if let Some(data) = std::env::var_os(FIXTURE) {
        let input: Value = serde_json::from_slice(&fs::read(data).unwrap()).unwrap();
        let root = Path::new(input["root"].as_str().unwrap());
        let trace = Path::new(input["trace"].as_str().unwrap());
        let caller: cockpit_protocol::TaskAuthorizationCaller =
            serde_json::from_value(input["caller"].clone()).unwrap();
        let apply = |receipt| {
            cockpit_repository::reopen_archived_work_item_with_caller(
                root,
                ID,
                receipt,
                &runtime(),
                Some(&caller),
            )
        };
        let before = archive_bytes(root);
        for _ in 0..2 {
            let blocked = apply(None)
                .expect_err("strict delegated reopen cannot use speculative preapproval")
                .to_string();
            assert!(
                blocked.contains("typed approved target")
                    && blocked.contains("prepare_delegated_archived_reopen"),
                "{blocked}"
            );
            assert!(
                !trace.exists(),
                "unapproved strict target must not reach the provider"
            );
            assert_eq!(archive_bytes(root), before);
            assert!(!root.join(".ai/work-items/archive-history").exists());
            assert!(
                !root
                    .join(format!(".ai/work-items/active/{ID}.contract.json"))
                    .exists()
            );
        }
        let submitted = apply(Some(&input["preapproved"]))
            .expect_err("ordinary input cannot impersonate the runtime delegated route")
            .to_string();
        assert!(
            submitted.contains("only when the Runtime decided it itself"),
            "{submitted}"
        );
        assert!(
            !trace.exists(),
            "ordinary input must not reach the provider"
        );
        assert_eq!(archive_bytes(root), before);

        let ordinary = receipt(root);
        let request = json!({"operation":"reopen", "input":ordinary});
        let controls = |value: Value, caller| {
            cockpit_repository::record_work_item_governance_controls_with_caller(
                root,
                ID,
                &value,
                &runtime(),
                caller,
            )
        };
        let plan = controls(json!({"archivedRecoveryPlan":request}), None).unwrap();
        assert_eq!(plan["decisionPolicy"], "local_self_declared");
        controls(
            json!({"archivedRecoveryDecision": {
                "schemaVersion":1, "request":request, "bindingDigest":plan["bindingDigest"],
                "decision":"approve", "recordedBy":"fixture-recorder",
                "reason":"separately authorize the stable ordinary input",
                "expiresAt":(chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339()
            }}),
            Some(&caller),
        )
        .unwrap();
        let result = apply(Some(&ordinary))
            .expect_err("exact ordinary authorization does not fabricate a hosted target")
            .to_string();
        assert!(
            result.contains("legacy_reopen_destination_unavailable"),
            "{result}"
        );
        assert!(!result.contains("no current approval"), "{result}");
        assert!(
            !trace.exists(),
            "an unbound approved request must not call the provider"
        );
        assert_eq!(archive_bytes(root), before);
        assert!(!root.join(".ai/work-items/archive-history").exists());
        assert!(
            !root
                .join(format!(".ai/work-items/active/{ID}.contract.json"))
                .exists()
        );
        return;
    }

    let (directory, caller) = protected_archive();
    let root = directory.path();
    let base = git(root, &["rev-parse", "HEAD"]);
    git(root, &["update-ref", "refs/remotes/origin/main", &base]);
    git(root, &["tag", "v1.1.3", &base]);
    git(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/example/ai-cockpit.git",
        ],
    );
    fs::write(
        root.join("ci-failure.log"),
        b"fixture: archived contract gate failed\n",
    )
    .unwrap();
    fs::write(root.join(".ai/policy.json"), serde_json::to_vec_pretty(&json!({
        "schemaVersion":1, "project":{"policyId":"fixture-strict-reopen", "layer":"project", "rules":[{
            "operation":cockpit_protocol::REOPEN_ARCHIVED_WORK_ITEM_ACTION,
            "approvalMode":"no_human_approval_for_low_risk",
            "requiredEvidence":[cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE]
        }]}
    })).unwrap()).unwrap();
    let delegated = delegation_receipt(root);
    let recorded = record_reopen_delegation(root, ID, &delegated, &runtime()).unwrap();
    git(root, &["add", "-f", "--", ".ai/policy.json"]);
    commit_archive(root);
    let head = git(root, &["rev-parse", "HEAD"]);
    let preapproved = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-reopen",
        "workItemId": ID,
        "repositoryId": repository_id(root),
        "archiveManifestDigest": manifest_digest(root),
        "trigger": "hosted_ci_failure",
        "failureEvidenceRefs": ["https://github.com/example/ai-cockpit/actions/runs/101"],
        "releaseTag": delegated["releaseTag"],
        "actor": "runtime:delegated-reopen",
        "authoritySource": format!(
            "{}@{} (delegated by {}: {})",
            recorded["delegationPath"].as_str().unwrap(), recorded["delegationDigest"].as_str().unwrap(),
            delegated["actor"].as_str().unwrap(), delegated["authoritySource"].as_str().unwrap(),
        ),
        "reason": format!(
            "Reopen under the standing delegation after a verified hosted CI failure for commit {head}"
        ),
        "resumeCondition": "The failure is repaired in the same Work Item and re-verified; scope changes still need their own review, and no tag or Release is touched",
        "decidedAt": minutes_ago(1),
        "runtimeVersion": runtime().runtime_version,
        "runtimeDigest": runtime().runtime_digest,
        "delegation": {
            "path": recorded["delegationPath"],
            "digest": recorded["delegationDigest"],
            "actor": delegated["actor"],
            "authoritySource": delegated["authoritySource"],
            "decidedAt": delegated["decidedAt"],
            "expiresAt": delegated["expiresAt"],
            "maxReopens": delegated["maxReopens"],
            "headCommit": head,
        },
    });
    let controls = |value: Value, caller| {
        cockpit_repository::record_work_item_governance_controls_with_caller(
            root,
            ID,
            &value,
            &runtime(),
            caller,
        )
    };
    let request = json!({"operation":"reopen", "input":preapproved});
    let plan_for = |request| controls(json!({"archivedRecoveryPlan":request}), None).unwrap();
    let previous = plan_for(&request);
    assert_eq!(previous["decisionPolicy"], "local_self_declared");
    controls(
        json!({"archivedRecoveryDecision": {
            "schemaVersion":1, "request":request, "bindingDigest":previous["bindingDigest"],
            "decision":"approve", "recordedBy":"fixture-recorder",
            "reason":"preapprove every field of the synthetic delegated request",
            "expiresAt":(chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339()
        }}),
        Some(&caller),
    )
    .unwrap();
    let recorded_plan = plan_for(&request);
    assert_eq!(recorded_plan["bindingDigest"], previous["bindingDigest"]);
    assert_eq!(recorded_plan["recordedApprovalExists"], true);
    let mut fresh_request = request.clone();
    fresh_request["input"]["decidedAt"] =
        json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    let fresh = plan_for(&fresh_request);
    assert_eq!(fresh["decisionPolicy"], "local_self_declared");
    assert_eq!(fresh["recordedApprovalExists"], false);
    assert_ne!(fresh["bindingDigest"], recorded_plan["bindingDigest"]);
    assert_ne!(
        fresh["binding"]["requestDigest"],
        recorded_plan["binding"]["requestDigest"]
    );
    let without_request_digest = |plan: &Value| {
        let mut binding = plan["binding"].clone();
        binding.as_object_mut().unwrap().remove("requestDigest");
        binding
    };
    assert_eq!(
        without_request_digest(&fresh),
        without_request_digest(&recorded_plan)
    );

    let tools = tempfile::tempdir().unwrap();
    let trace = tools.path().join("provider-reads");
    let input = tools.path().join("input.json");
    fs::write(
        &input,
        serde_json::to_vec(&json!({
            "root":root, "caller":caller, "preapproved":preapproved, "head":head, "trace":trace
        }))
        .unwrap(),
    )
    .unwrap();
    let git_executable = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .unwrap();
    std::os::unix::fs::symlink(
        git_executable.canonicalize().unwrap(),
        tools.path().join("git"),
    )
    .unwrap();
    let source = tools.path().join("local_gh_fixture.rs");
    fs::write(
        &source,
        r#"
use std::{env, fs::OpenOptions, io::Write, process};
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let path = match args.as_slice() {
        [api, path, hostname, host, jq, _]
            if api == "api" && hostname == "--hostname" && host == "github.com" && jq == "--jq" => path,
        _ => process::exit(2),
    };
    let trace = env::var_os("COCKPIT_FIXTURE_PROVIDER_TRACE").unwrap();
    writeln!(OpenOptions::new().create(true).append(true).open(trace).unwrap(), "{path}").unwrap();
    if path.starts_with("repos/example/ai-cockpit/actions/runs?head_sha=") {
        println!("completed\tfailure\thttps://github.com/example/ai-cockpit/actions/runs/101");
    } else if path == "repos/example/ai-cockpit" {
        println!("main");
    } else if path.ends_with("/branches/main") || path.ends_with("/commits/refs/tags/v1.1.3") {
        println!("{}", env::var("COCKPIT_FIXTURE_PROVIDER_BASE").unwrap());
    } else if path.ends_with("/git/ref/tags/v1.1.3") {
        println!("fixture-tag-object");
    } else if path.ends_with("/releases/tags/v1.1.3") {
        eprintln!("HTTP 404");
        process::exit(1);
    } else {
        eprintln!("unexpected local fixture query");
        process::exit(2);
    }
}
"#,
    )
    .unwrap();
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compiled = Command::new(compiler)
        .args(["--edition=2024", "-D", "warnings", "-o"])
        .arg(tools.path().join("gh"))
        .arg(source)
        .output()
        .unwrap();
    assert!(compiled.status.success(), "{compiled:?}");
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "strict_delegated_reopen_cannot_reuse_a_preapproved_candidate_with_an_old_timestamp",
            "--nocapture",
        ])
        .env(FIXTURE, input)
        .env("PATH", tools.path())
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("COCKPIT_FIXTURE_PROVIDER_TRACE", trace)
        .env("COCKPIT_FIXTURE_PROVIDER_BASE", base)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
}

#[test]
fn delegated_reopen_derives_every_fact_and_keeps_the_origin() {
    let directory = archived();
    let path = directory.path();
    record_reopen_delegation(path, ID, &delegation_receipt(path), &runtime()).expect("delegation");
    commit_archive(path);
    let before = archive_bytes(path);
    let result = delegated(
        path,
        &fake_ci(path, Answer::Ok(FAILED_EXECUTION.into()), vec![]),
    )
    .expect("delegated reopen");
    assert_eq!(result["lifecycle"], "checkpointed");
    let history = path.join(format!(".ai/work-items/archive-history/{ID}/1"));
    for (name, bytes) in &before {
        assert_eq!(
            &fs::read(history.join(name)).expect("history copy"),
            bytes,
            "{name}"
        );
    }
    let receipt: Value = serde_json::from_slice(
        &fs::read(path.join(result["receiptPath"].as_str().expect("receipt"))).expect("receipt"),
    )
    .expect("json");
    assert_eq!(receipt["actor"], "runtime:delegated-reopen");
    assert_eq!(receipt["trigger"], "hosted_ci_failure");
    assert_eq!(
        receipt["failureEvidenceRefs"],
        json!(["https://github.com/example/ai-cockpit/actions/runs/101"])
    );
    assert_eq!(receipt["delegation"]["actor"], "TEST-OWNER");
    assert!(
        receipt["authoritySource"]
            .as_str()
            .expect("source")
            .contains("TEST-AUTHORITY")
    );
    assert_eq!(receipt["observed"]["releaseLookup"], "not_found");
}

#[test]
fn delegated_reopen_without_a_valid_delegation_needs_a_human() {
    let directory = archived();
    let path = directory.path();
    commit_archive(path);
    delegated_refused(
        path,
        &fake_ci(path, Answer::Ok(FAILED_EXECUTION.into()), vec![]),
        "no valid, unexpired reopen delegation",
    );
    let mut expired = delegation_receipt(path);
    expired["decidedAt"] = json!(days_from_now(-5));
    expired["expiresAt"] = json!(days_from_now(-1));
    let digest = cockpit_protocol::digest_json(&expired)
        .expect("digest")
        .to_string();
    fs::write(
        path.join(format!(
            ".ai/decisions/{ID}.reopen-delegation.{}.json",
            &digest["sha256:".len()..]
        )),
        serde_json::to_vec(&expired).expect("json"),
    )
    .expect("write");
    git(path, &["add", "-A", ".ai"]);
    git(path, &["commit", "-q", "-m", "expired delegation"]);
    delegated_refused(
        path,
        &fake_ci(path, Answer::Ok(FAILED_EXECUTION.into()), vec![]),
        "no valid, unexpired reopen delegation",
    );
}

#[test]
fn delegated_reopen_needs_a_verified_and_complete_ci_failure() {
    let directory = archived();
    let path = directory.path();
    record_reopen_delegation(path, ID, &delegation_receipt(path), &runtime()).expect("delegation");
    let url = "https://github.com/example/ai-cockpit/actions/runs/";
    delegated_refused(
        path,
        &fake_ci(path, Answer::Ok(FAILED_EXECUTION.into()), vec![]),
        "not committed at HEAD",
    );
    commit_archive(path);
    for (listing, needle) in [
        (Answer::Unknown, "hosted CI query is unknown"),
        (Answer::Ok(String::new()), "no hosted CI execution"),
        (
            Answer::Ok(format!("in_progress\t\t{url}1")),
            "still in_progress",
        ),
        (
            Answer::Ok(format!("completed\tsuccess\t{url}1")),
            "nothing to repair",
        ),
        (
            Answer::Ok(format!("completed\tfailure\t{url}1\nqueued\t\t{url}2")),
            "still queued",
        ),
        (
            Answer::Ok("completed\tfailure\thttps://example.com/elsewhere/1".into()),
            "unexpected address",
        ),
        (Answer::Ok("garbled".into()), "malformed"),
    ] {
        delegated_refused(path, &fake_ci(path, listing, vec![]), needle);
    }
}

#[test]
fn delegation_never_extends_to_tags_releases_or_a_used_up_count() {
    let directory = archived();
    let path = directory.path();
    record_reopen_delegation(path, ID, &delegation_receipt(path), &runtime()).expect("delegation");
    commit_archive(path);
    let failed = || Answer::Ok(FAILED_EXECUTION.into());
    delegated_refused(
        path,
        &fake_ci(
            path,
            failed(),
            vec![("/releases/tags/v1.1.3", Answer::Ok("v1.1.3".into()))],
        ),
        "existing GitHub Release",
    );
    delegated_refused(
        path,
        &fake_ci(
            path,
            failed(),
            vec![
                ("repos/example/ai-cockpit", Answer::Ok("develop".into())),
                ("/branches/develop", Answer::Ok("1".repeat(40))),
            ],
        ),
        "origin/develop is missing",
    );
    let delegation_file = fs::read_dir(path.join(".ai/decisions"))
        .expect("decisions")
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains("reopen-delegation")
        })
        .expect("delegation file");
    let digest = cockpit_protocol::digest_json(
        &serde_json::from_slice::<Value>(&fs::read(delegation_file.path()).expect("read"))
            .expect("json"),
    )
    .expect("digest")
    .to_string();
    for number in 0..2 {
        fs::write(
            path.join(format!(".ai/decisions/{ID}.reopen.used{number}.json")),
            serde_json::to_vec(&json!({"delegation": {"digest": digest}})).expect("json"),
        )
        .expect("prior receipt");
    }
    git(path, &["add", "-A", ".ai"]);
    git(path, &["commit", "-q", "-m", "prior delegated reopens"]);
    delegated_refused(path, &fake_ci(path, failed(), vec![]), "were already used");
}

#[test]
fn a_human_decision_cannot_claim_a_delegation_and_a_delegation_is_validated() {
    let directory = archived();
    let path = directory.path();
    let mut forged = receipt(path);
    forged["delegation"] = json!({"digest": "sha256:00", "actor": "someone"});
    rejected(path, &forged, "only when the Runtime decided it itself");

    let bad = |mutate: &dyn Fn(&mut Value), needle: &str| {
        let mut value = delegation_receipt(path);
        mutate(&mut value);
        let error = record_reopen_delegation(path, ID, &value, &runtime())
            .expect_err("invalid delegation must be refused")
            .to_string();
        assert!(error.contains(needle), "expected `{needle}` in `{error}`");
        assert!(delegation_count(path) == 0);
    };
    bad(&|v| v["actor"] = json!(" "), "actor");
    bad(
        &|v| v["triggers"] = json!(["release_gate_failure"]),
        "may only cover",
    );
    bad(&|v| v["triggers"] = json!([]), "may only cover");
    bad(&|v| v["maxReopens"] = json!(0), "maxReopens");
    bad(&|v| v["maxReopens"] = json!(6), "maxReopens");
    bad(
        &|v| v["expiresAt"] = json!(days_from_now(30)),
        "within 14 days",
    );
    bad(&|v| v["expiresAt"] = json!(minutes_ago(5)), "expire after");
    bad(&|v| v["workItemId"] = json!("WI-OTHER"), "identity");
    bad(&|v| v["repositoryId"] = json!("sha256:11"), "identity");
    bad(&|v| v["releaseTag"] = json!("-bad"), "malformed");
    bad(
        &|v| v["runtimeDigest"] = json!("sha256:00"),
        "Runtime identity",
    );
    bad(&|v| v["extra"] = json!(true), "invalid reopen delegation");
    fs::write(path.join(format!(".ai/decisions/{ID}.close.json")), b"{}").expect("close record");
    let error = record_reopen_delegation(path, ID, &delegation_receipt(path), &runtime())
        .expect_err("closed")
        .to_string();
    assert!(error.contains("already closed"), "{error}");
}

fn delegation_count(path: &Path) -> usize {
    fs::read_dir(path.join(".ai/decisions"))
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains("reopen-delegation")
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn two_valid_delegations_are_ambiguous_and_a_repeat_is_refused() {
    let directory = archived();
    let path = directory.path();
    let first = delegation_receipt(path);
    record_reopen_delegation(path, ID, &first, &runtime()).expect("first");
    let error = record_reopen_delegation(path, ID, &first, &runtime())
        .expect_err("the same delegation twice")
        .to_string();
    assert!(error.contains("already recorded"), "{error}");
    let mut second = delegation_receipt(path);
    second["maxReopens"] = json!(1);
    record_reopen_delegation(path, ID, &second, &runtime()).expect("second");
    commit_archive(path);
    delegated_refused(
        path,
        &fake_ci(path, Answer::Ok(FAILED_EXECUTION.into()), vec![]),
        "ambiguous",
    );
}

fn scope_delegation(path: &Path, mutate: &dyn Fn(&mut Value)) -> Value {
    let mut value = delegation_receipt(path);
    value["triggers"] = json!([]);
    value["scopeReview"] = json!({
        "allowedScopePatterns": ["docs/**", "tests/release/*.sh"],
        "maxPathsPerAmendment": 2,
        "maxReviews": 1,
    });
    mutate(&mut value);
    value
}

fn amended(paths: &[&str]) -> tempfile::TempDir {
    let directory = archived();
    let path = directory.path();
    reopen(path, &receipt(path)).expect("reopen");
    fs::remove_file(path.join("ci-failure.log")).expect("remove log");
    amend_work_item_contract(path, ID, &json!({"scopeAppend": paths}), "scope fix").expect("amend");
    let contract = path.join(format!(".ai/work-items/active/{ID}.contract.json"));
    preflight_work_item_with_runtime_report(path, &contract, &runtime()).expect("preflight");
    directory
}

fn summary_of(path: &Path) -> Value {
    serde_json::from_slice(
        &fs::read(path.join(format!(".ai/work-items/active/{ID}.summary.json"))).expect("summary"),
    )
    .expect("json")
}

#[test]
fn a_granted_additive_scope_amendment_is_reviewed_with_the_origin_recorded() {
    let directory = amended(&["docs/own.md", "tests/release/check.sh"]);
    let path = directory.path();
    record_reopen_delegation(path, ID, &scope_delegation(path, &|_| {}), &runtime())
        .expect("delegation");
    let result = review_scope_amendment_delegated(path, ID, &runtime()).expect("scope review");
    assert_eq!(result["state"], "scope_review_recorded");
    assert_eq!(
        result["addedPaths"],
        json!(["docs/own.md", "tests/release/check.sh"])
    );
    let evidence = &summary_of(path)["decisionEvidence"];
    assert_eq!(evidence["recordedBy"], "runtime:delegated-scope-review");
    let reason = evidence["reason"].as_str().expect("reason");
    assert!(
        reason.contains("TEST-OWNER") && reason.contains("not evidence that any"),
        "{reason}"
    );
}

#[test]
fn a_scope_review_never_goes_beyond_the_grant() {
    let refused = |paths: &[&str], mutate: &dyn Fn(&mut Value), needle: &str| {
        let directory = amended(paths);
        let path = directory.path();
        record_reopen_delegation(path, ID, &scope_delegation(path, mutate), &runtime())
            .expect("delegation");
        let error = review_scope_amendment_delegated(path, ID, &runtime())
            .expect_err("the review must be refused")
            .to_string();
        assert!(error.contains(needle), "expected `{needle}` in `{error}`");
        assert!(
            summary_of(path)
                .get("decisionEvidence")
                .is_none_or(Value::is_null)
        );
    };
    refused(
        &["src/lib.rs"],
        &|_| {},
        "not a concrete path inside the granted patterns",
    );
    refused(
        &["docs/own.md", "src/lib.rs"],
        &|_| {},
        "not a concrete path inside the granted patterns",
    );
    refused(
        &["docs/**"],
        &|_| {},
        "not a concrete path inside the granted patterns",
    );
    refused(
        &["docs/a.md", "docs/b.md", "docs/c.md"],
        &|_| {},
        "the grant allows 1..=2",
    );
    refused(
        &["docs/own.md"],
        &|v| {
            v["triggers"] = json!(["hosted_ci_failure"]);
            v.as_object_mut().expect("object").remove("scopeReview");
        },
        "carries no scope review grant",
    );
}

#[test]
fn a_scope_review_needs_a_delegation_a_fresh_preflight_and_a_remaining_count() {
    let directory = amended(&["docs/own.md"]);
    let path = directory.path();
    let error = review_scope_amendment_delegated(path, ID, &runtime())
        .expect_err("no delegation")
        .to_string();
    assert!(
        error.contains("no valid, unexpired reopen delegation"),
        "{error}"
    );

    record_reopen_delegation(path, ID, &scope_delegation(path, &|_| {}), &runtime())
        .expect("delegation");
    amend_work_item_contract(path, ID, &json!({"scopeAppend": ["docs/two.md"]}), "more")
        .expect("second amendment");
    let error = review_scope_amendment_delegated(path, ID, &runtime())
        .expect_err("stale preflight")
        .to_string();
    assert!(error.contains("missing, stale, or red"), "{error}");

    let contract = path.join(format!(".ai/work-items/active/{ID}.contract.json"));
    preflight_work_item_with_runtime_report(path, &contract, &runtime()).expect("preflight");
    review_scope_amendment_delegated(path, ID, &runtime()).expect("first review");
    amend_work_item_contract(
        path,
        ID,
        &json!({"scopeAppend": ["docs/three.md"]}),
        "again",
    )
    .expect("third amendment");
    preflight_work_item_with_runtime_report(path, &contract, &runtime()).expect("preflight");
    let error = review_scope_amendment_delegated(path, ID, &runtime())
        .expect_err("count used up")
        .to_string();
    assert!(error.contains("were already used"), "{error}");
}

#[test]
fn a_scope_review_grant_is_validated() {
    let directory = archived();
    let path = directory.path();
    let bad = |mutate: &dyn Fn(&mut Value), needle: &str| {
        let error = record_reopen_delegation(path, ID, &scope_delegation(path, mutate), &runtime())
            .expect_err("invalid grant")
            .to_string();
        assert!(error.contains(needle), "expected `{needle}` in `{error}`");
        assert!(delegation_count(path) == 0);
    };
    for pattern in [
        "**",
        "*",
        ".ai/**",
        ".github/**",
        "/etc/**",
        "../x/**",
        " docs/**",
        "",
    ] {
        bad(
            &|v| v["scopeReview"]["allowedScopePatterns"] = json!([pattern]),
            "too broad, unsafe, or reaches governance",
        );
    }
    bad(
        &|v| v["scopeReview"]["allowedScopePatterns"] = json!([]),
        "1..=20 allowedScopePatterns",
    );
    bad(
        &|v| v["scopeReview"]["maxPathsPerAmendment"] = json!(0),
        "limits must be",
    );
    bad(
        &|v| v["scopeReview"]["maxPathsPerAmendment"] = json!(21),
        "limits must be",
    );
    bad(
        &|v| v["scopeReview"]["maxReviews"] = json!(11),
        "limits must be",
    );
    bad(
        &|v| v["scopeReview"]["extra"] = json!(1),
        "invalid reopen delegation",
    );
    bad(
        &|v| {
            v.as_object_mut()
                .expect("object")
                .remove("scopeReview")
                .map(|_| ())
                .unwrap_or(())
        },
        "may only cover",
    );
}

#[test]
fn a_required_repair_reopens_only_with_a_stated_repository_requirement() {
    let directory = archived();
    let path = directory.path();
    let evidence_dir = path.join(format!(".ai/evidence/{ID}"));
    fs::create_dir_all(&evidence_dir).expect("evidence dir");
    let mut value = receipt(path);
    value["trigger"] = json!("required_runtime_repair");

    value["failureEvidenceRefs"] = json!(["https://github.com/example/ai-cockpit/issues/1"]);
    rejected(
        path,
        &value,
        "required_runtime_repair reopen needs a repository evidence file",
    );
    value["failureEvidenceRefs"] = json!(["ci-failure.log"]);
    rejected(
        path,
        &value,
        "required_runtime_repair reopen needs a repository evidence file",
    );
    let short = format!(".ai/evidence/{ID}/short.md");
    fs::write(path.join(&short), b"fix it").expect("short");
    value["failureEvidenceRefs"] = json!([short]);
    rejected(
        path,
        &value,
        "required_runtime_repair reopen needs a repository evidence file",
    );

    let statement = format!(".ai/evidence/{ID}/requirement.md");
    fs::write(
        path.join(&statement),
        "Requirement: ship the delegated reopen and scope review in this release. \
         Source: the owner's explicit instruction, relayed in the session.\n",
    )
    .expect("statement");
    value["failureEvidenceRefs"] = json!([statement]);
    value["actor"] = json!("Claude Code agent (executing the owner's relayed instruction)");
    let result = reopen(path, &value).expect("reopen for a required repair");
    assert_eq!(result["lifecycle"], "checkpointed");
    let stored: Value = serde_json::from_slice(
        &fs::read(path.join(result["receiptPath"].as_str().expect("receipt"))).expect("receipt"),
    )
    .expect("json");
    assert_eq!(stored["trigger"], "required_runtime_repair");
    assert!(
        stored["actor"]
            .as_str()
            .expect("actor")
            .contains("Claude Code agent")
    );
    assert!(
        path.join(format!(".ai/work-items/archive-history/{ID}/1"))
            .is_dir()
    );
}

fn bind_reopen_test_destination(path: &Path, remote: &str, provider: &str, review: &str) {
    let context = cockpit_protocol::ResourceFinalizationContext {
        provider: provider.into(),
        base_remote: remote.into(),
        base_branch: "main".into(),
        branch: "feature/test".into(),
        worktree: path.to_string_lossy().into_owned(),
        pull_request: review.into(),
    };
    cockpit_repository::plan_resource_finalization_with_runtime(path, ID, &context, &runtime())
        .expect("publish the archive's resource context via finalize-plan");
}

#[test]
fn legacy_reopen_uses_the_exact_bound_remote_never_guesses() {
    let directory = archive_with_destination(Some((
        "upstream",
        "github",
        "https://github.com/example/ai-cockpit/pull/1",
    )));
    let path = directory.path();
    let response = fake_for_remote(path, "upstream", vec![]);
    git(
        path,
        &[
            "remote",
            "add",
            "mirror",
            "https://github.com/example/different.git",
        ],
    );
    let result = reopen_archived_work_item_with_test_hooks(
        path,
        ID,
        &receipt(path),
        &runtime(),
        &|_| Ok(()),
        &response,
    )
    .expect("configured historical upstream remains usable despite the unrelated second remote");
    assert_eq!(result["state"], "reopened");
    assert_eq!(result["lifecycle"], "checkpointed");
    fs::remove_file(path.join("ci-failure.log")).expect("remove synthetic failure evidence");
    let contract = path.join(format!(".ai/work-items/active/{ID}.contract.json"));
    preflight_work_item(path, &contract).expect("the original WI still accepts preflight");
    let runtime = runtime();
    let request = cockpit_repository::RepositoryVerificationRequest {
        policy: cockpit_repository::RepositoryVerificationPolicy::ProfileAuthorized,
        ..crate::declared_verification_fixture::declared_verification_request(path, ID, &runtime)
    };
    let verification = crate::declared_verification_fixture::run_declared_request(
        path,
        &request,
        &runtime,
        None,
        |_, _, _| Ok(()),
    )
    .expect("the original WI still accepts native verification after reopening");
    assert!(verification.receipt.passed);

    for variant in [
        "unbound",
        "gitlab",
        "wrong-project",
        "multiple-fetch-urls",
        "post-archive-only",
    ] {
        let destination = match variant {
            "gitlab" => Some((
                "origin",
                "gitlab",
                "https://gitlab.com/example/ai-cockpit/-/merge_requests/1",
            )),
            "wrong-project" | "multiple-fetch-urls" => Some((
                "origin",
                "github",
                "https://github.com/example/ai-cockpit/pull/1",
            )),
            _ => None,
        };
        let directory = archive_with_destination(destination);
        let path = directory.path();
        git(
            path,
            &[
                "remote",
                "add",
                "mirror",
                "https://github.com/example/different.git",
            ],
        );
        let sidecar = path.join(format!(".ai/decisions/{ID}.resource-context.json"));
        match variant {
            "post-archive-only" => bind_reopen_test_destination(
                path,
                "origin",
                "github",
                "https://github.com/example/ai-cockpit/pull/1",
            ),
            "wrong-project" | "multiple-fetch-urls" => {
                if variant == "wrong-project" {
                    git(
                        path,
                        &[
                            "remote",
                            "set-url",
                            "origin",
                            "https://github.com/example/different.git",
                        ],
                    );
                } else {
                    git(
                        path,
                        &[
                            "remote",
                            "set-url",
                            "--add",
                            "origin",
                            "https://github.com/example/different.git",
                        ],
                    );
                }
            }
            _ => {}
        }
        let query_count = std::cell::Cell::new(0);
        let query = |_: &str, _: &str| {
            query_count.set(query_count.get() + 1);
            Err(QueryFailure::Unknown("observation must not occur".into()))
        };
        let original_digest = manifest_digest(path);
        let original_sidecar = fs::read(&sidecar).ok();
        let denied = reopen_archived_work_item_with_test_hooks(
            path,
            ID,
            &receipt(path),
            &runtime,
            &|_| Ok(()),
            &query,
        )
        .expect_err("the compatibility adapter must not guess a destination");
        assert!(
            denied
                .to_string()
                .contains("legacy_reopen_destination_unavailable"),
            "{denied}",
        );
        assert_eq!(query_count.get(), 0);
        assert_eq!(manifest_digest(path), original_digest);
        assert_eq!(fs::read(&sidecar).ok(), original_sidecar);
        assert!(
            !path
                .join(format!(".ai/work-items/active/{ID}.contract.json"))
                .exists()
        );
    }
}
