use cockpit_core::Digest;
use cockpit_repository::{
    archive_work_item, attach, checkpoint_work_item, close_work_item_with_decision,
    finish_work_item, generate_knowledge, generate_knowledge_v2, preflight_work_item,
    record_verification, start_work_item,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

fn runtime() -> cockpit_protocol::RuntimeContext {
    cockpit_protocol::RuntimeContext {
        protocol_version: 1,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        runtime_digest: Digest::sha256_bytes(b"synthetic runtime"),
    }
}

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

fn commit_empty_baseline(path: &std::path::Path) {
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit test fixture",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "test fixture baseline",
            ])
            .current_dir(path)
            .status()
            .expect("git baseline commit")
            .success()
    );
}

fn repository(name: &str) -> PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "cockpit-knowledge-projection-{name}-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("directory");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&path)
            .status()
            .expect("git init")
            .success()
    );
    commit_empty_baseline(&path);
    attach(&path).expect("attach");
    path
}

fn archive_one(path: &Path, id: &str) {
    archive_one_with_context(path, id, "projection topic", &[".ai/**".into()]);
}

fn archive_one_with_context(path: &Path, id: &str, intent: &str, scope: &[String]) {
    archive_one_unclosed(path, id, intent, scope);
    close_work_item_with_decision(path, id, "approved").expect("close");
}

fn archive_one_unclosed(path: &Path, id: &str, intent: &str, scope: &[String]) {
    start_work_item(path, id, intent, "projection goal", scope).expect("start");
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{id}.contract.json"));
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    assert!(contract.get("resourceContext").is_none());
    preflight_work_item(path, &contract_path).expect("preflight");
    checkpoint_work_item(path, id).expect("checkpoint");
    record_verification(
        path,
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(path, id).expect("finish");
    archive_work_item(path, id).expect("archive");
}

fn collect_files(root: &Path, directory: &str, files: &mut Vec<(String, Vec<u8>)>) {
    let path = root.join(directory);
    let Ok(entries) = fs::read_dir(&path) else {
        return;
    };
    for entry in entries {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .expect("relative path")
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            collect_files(root, &relative, files);
        } else {
            files.push((relative, fs::read(path).expect("authority file")));
        }
    }
}

fn authority_snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for directory in [".ai/work-items/archive", ".ai/evidence", ".ai/decisions"] {
        collect_files(root, directory, &mut files);
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

#[test]
fn attach_knowledge_directory_is_idempotent_and_empty() {
    let path = repository("attach");
    let knowledge = path.join(".ai/knowledge");
    assert!(knowledge.is_dir());
    assert_eq!(fs::read_dir(&knowledge).expect("knowledge").count(), 0);
    let protocol_before = ["cockpit.toml", "project.json", "agent-interface.json"]
        .map(|name| fs::read(path.join(".ai").join(name)).expect("protocol"));
    attach(&path).expect("idempotent attach");
    let protocol_after = ["cockpit.toml", "project.json", "agent-interface.json"]
        .map(|name| fs::read(path.join(".ai").join(name)).expect("protocol"));
    assert_eq!(protocol_before, protocol_after);
    assert_eq!(fs::read_dir(&knowledge).expect("knowledge").count(), 0);
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn projections_rebuild_explicitly_without_mutating_authority() {
    let path = repository("authority");
    archive_one(&path, "WI-KNOWLEDGE");
    let authority_before = authority_snapshot(&path);
    let first = generate_knowledge(&path).expect("legacy projection");
    let legacy_bytes = fs::read(path.join(".ai/knowledge/index.json")).expect("legacy index");
    let v2 = generate_knowledge_v2(&path).expect("v2 projection");
    assert_eq!(v2.len(), 1);
    assert_eq!(
        v2[0].repository_id,
        cockpit_repository::repository_id(&path).to_string()
    );
    assert_eq!(authority_before, authority_snapshot(&path));

    fs::write(path.join(".ai/knowledge/index.json"), b"{malformed\n").expect("tamper index");
    let rebuilt = generate_knowledge(&path).expect("rebuild projection");
    assert_eq!(rebuilt, first);
    assert_eq!(
        fs::read(path.join(".ai/knowledge/index.json")).expect("rebuilt index"),
        legacy_bytes
    );
    assert_eq!(authority_before, authority_snapshot(&path));
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn knowledge_v2_projection_is_repository_isolated() {
    let left = repository("left");
    let right = repository("right");
    archive_one(&left, "WI-LEFT");
    archive_one(&right, "WI-RIGHT");
    let left_records = generate_knowledge_v2(&left).expect("left projection");
    let right_records = generate_knowledge_v2(&right).expect("right projection");
    assert_eq!(left_records.len(), 1);
    assert_eq!(right_records.len(), 1);
    assert_eq!(left_records[0].work_item_id, "WI-LEFT");
    assert_eq!(right_records[0].work_item_id, "WI-RIGHT");
    assert_ne!(
        left_records[0].repository_id,
        right_records[0].repository_id
    );
    assert!(!left.join(".ai/knowledge/WI-RIGHT.v2.json").exists());
    assert!(!right.join(".ai/knowledge/WI-LEFT.v2.json").exists());
    fs::remove_dir_all(left).expect("left cleanup");
    fs::remove_dir_all(right).expect("right cleanup");
}

#[test]
fn projections_derive_topic_and_component_from_contract_context() {
    let path = repository("context");
    archive_one_with_context(
        &path,
        "WI-CONTEXT",
        "Improve knowledge cache correctness",
        &["crates/cockpit-repository/src/lib.rs".into()],
    );
    let v1 = generate_knowledge(&path).expect("legacy projection");
    assert_eq!(v1.records[0].topic, "knowledge");
    assert_eq!(v1.records[0].component, "cockpit-repository");
    let v2 = generate_knowledge_v2(&path).expect("v2 projection");
    assert_eq!(v2[0].topic, v1.records[0].topic);
    assert_eq!(v2[0].component, v1.records[0].component);
    assert!(v2[0].unknowns.is_empty());
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn experience_isolates_invalid_archives_without_changing_authority_bytes() {
    let root = repository("experience");
    archive_one(&root, "WI-VALID-LEGACY");
    let archive = root.join(".ai/work-items/archive");
    fs::write(
        archive.join("WI-BROKEN.archive.json"),
        br#"{"workItemId":"WI-OTHER","state":"archived"}"#,
    )
    .unwrap();
    let before = authority_snapshot(&root);
    let query = cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: None,
        context_work_item_id: None,
        limit: 8,
    };
    let result = serde_json::to_value(
        cockpit_repository::query_archive_experience(&root, &query, &runtime()).unwrap(),
    )
    .unwrap();
    assert_eq!(result["coverage"]["state"], "partial");
    assert_eq!(result["coverage"]["unavailableCount"], 1);
    assert_eq!(result["records"].as_array().unwrap().len(), 1);
    assert_eq!(result["records"][0]["workItemId"], "WI-VALID-LEGACY");
    assert!(result["records"][0].get("historicalVerification").is_none());
    assert_eq!(authority_snapshot(&root), before);

    let exact = cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: Some("WI-VALID-LEGACY".into()),
        ..query
    };
    let result = serde_json::to_value(
        cockpit_repository::query_archive_experience(&root, &exact, &runtime()).unwrap(),
    )
    .unwrap();
    assert_eq!(result["coverage"]["state"], "complete");
    assert_eq!(result["coverage"]["examinedCount"], 1);
    assert_eq!(result["records"][0]["workItemId"], "WI-VALID-LEGACY");
    assert_eq!(authority_snapshot(&root), before);
}

#[test]
fn experience_exact_lookup_is_not_blocked_by_the_directory_entry_budget() {
    let root = repository("experience-budget");
    archive_one(&root, "WI-EXACT");
    let archive = root.join(".ai/work-items/archive");
    for n in 0..4097 {
        fs::write(archive.join(format!("candidate-{n:05}")), "").unwrap();
    }
    let mut query = cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: None,
        context_work_item_id: None,
        limit: 8,
    };
    let scan = serde_json::to_value(
        cockpit_repository::query_archive_experience(&root, &query, &runtime()).unwrap(),
    )
    .unwrap();
    assert_eq!(scan["coverage"]["state"], "partial");
    assert_eq!(scan["coverage"]["examinedCount"], 0);
    query.work_item_id = Some("WI-EXACT".into());
    let exact = serde_json::to_value(
        cockpit_repository::query_archive_experience(&root, &query, &runtime()).unwrap(),
    )
    .unwrap();
    assert_eq!(exact["coverage"]["examinedCount"], 1);
    assert_eq!(exact["records"][0]["workItemId"], "WI-EXACT");
}

#[test]
fn experience_context_uses_current_generic_scope_and_same_head_amendments() {
    use cockpit_repository::{
        WorkItemStartOptions, amend_work_item_contract_with_runtime, start_work_item_with_options,
    };
    let root = repository("generic-context");
    archive_one_with_context(&root, "WI-API", "application", &["src/api.py".into()]);
    archive_one_with_context(&root, "WI-ROOT-FILE", "tooling", &["Makefile".into()]);
    archive_one_with_context(
        &root,
        "WI-NOT-PREFIX",
        "similar name",
        &["src-old/api.py".into()],
    );
    archive_one_with_context(
        &root,
        "WI-ROOT-POSITIVE",
        "root file match",
        &["Projectfile".into()],
    );
    let current = "WI-CURRENT-GENERIC";
    start_work_item_with_options(
        &root,
        current,
        "current multi-root project",
        "query effective scope",
        &[
            "src/**".into(),
            "Makefile".into(),
            "Projectfile".into(),
            "packages/web/index.ts".into(),
        ],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            out_of_scope: vec!["Makefile".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{current}.contract.json"));
    preflight_work_item(&root, &contract_path).unwrap();
    checkpoint_work_item(&root, current).unwrap();
    let query = cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: None,
        context_work_item_id: Some(current.into()),
        limit: 8,
    };
    let run = |query: &cockpit_knowledge::experience::ArchiveExperienceQuery| {
        serde_json::to_value(
            cockpit_repository::query_archive_experience(&root, query, &runtime()).unwrap(),
        )
        .unwrap()
    };
    let before = authority_snapshot(&root);
    let first = run(&query);
    assert_eq!(first["coverage"]["state"], "complete", "{first:#}");
    assert_eq!(first["records"].as_array().unwrap().len(), 2);
    assert_eq!(first["records"][0]["workItemId"], "WI-API");
    assert_eq!(first["records"][1]["workItemId"], "WI-ROOT-POSITIVE");
    assert_eq!(first["contextWorkItemId"], current);
    assert!(first["contextContractDigest"].is_string());
    assert_eq!(authority_snapshot(&root), before);
    assert_eq!(fs::read_dir(root.join(".ai/knowledge")).unwrap().count(), 0);

    let runtime = runtime();
    let amendment = amend_work_item_contract_with_runtime(
        &root,
        current,
        &serde_json::json!({"outOfScopeAppend":["src/api.py"]}),
        "fixture updates scope with unchanged HEAD",
        &runtime,
    )
    .expect("native contract amendment");
    assert_eq!(amendment["policyReviewRequired"], true);
    let pending = run(&query);
    assert_eq!(pending["queryHead"], first["queryHead"]);
    assert_eq!(pending["coverage"]["state"], "partial", "{pending:#}");
    assert!(pending["records"].as_array().unwrap().is_empty());
    assert!(pending.get("contextContractDigest").is_none());
    let approve = || {
        let preflight = cockpit_repository::preflight_work_item_with_runtime_report(
            &root,
            &contract_path,
            &runtime,
        )
        .unwrap();
        assert!(preflight.decision.human_decision_request.is_some());
        assert!(
            serde_json::to_value(&preflight.execution_checklist)
                .unwrap()
                .get("knowledgeRecommendation")
                .is_none()
        );
        let summary: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join(format!(".ai/work-items/active/{current}.summary.json"))).unwrap(),
        )
        .unwrap();
        let decision = serde_json::json!({"decisionEvidence": {
            "schemaVersion": 1,
            "decision": "confirm_review",
            "decisionId": "contract-preflight-review",
            "recordedBy": "human:Fixture",
            "recordedAt": chrono::Utc::now().to_rfc3339(),
            "reason": "approve the exact fixture amendment",
            "repositoryId": cockpit_repository::repository_id(&root),
            "workItemId": current,
            "contractDigest": summary["preflightContractDigest"],
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"]
        }});
        let accepted = cockpit_repository::record_work_item_governance_controls_with_runtime(
            &root, current, &decision, &runtime,
        )
        .unwrap();
        let advice = &accepted["knowledgeRecommendation"];
        assert_eq!(advice["contextWorkItemId"], current, "{accepted:#}");
        assert_eq!(advice["queryRequired"], false);
        let id = advice["scopeTransitionId"].as_str().unwrap().to_owned();
        let replay = cockpit_repository::record_work_item_governance_controls_with_runtime(
            &root, current, &decision, &runtime,
        );
        if let Ok(replay) = replay {
            assert!(
                replay.get("knowledgeRecommendation").is_none(),
                "{replay:#}"
            );
        }
        id
    };
    let first_notice = approve();
    let second = run(&query);
    assert_eq!(second["queryHead"], first["queryHead"]);
    assert_ne!(
        second["contextContractDigest"],
        first["contextContractDigest"]
    );
    assert_eq!(second["coverage"]["state"], "complete", "{second:#}");
    assert_eq!(second["records"].as_array().unwrap().len(), 1);
    assert_eq!(second["records"][0]["workItemId"], "WI-ROOT-POSITIVE");
    let no_match = run(&cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: Some("WI-API".into()),
        context_work_item_id: Some(current.into()),
        limit: 8,
    });
    assert_eq!(no_match["coverage"]["state"], "complete");
    assert_eq!(no_match["records"], serde_json::json!([]));
    let unknown = run(&cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: None,
        context_work_item_id: Some("WI-NOT-FOUND".into()),
        limit: 8,
    });
    assert_eq!(unknown["coverage"]["state"], "partial");
    assert!(unknown.get("contextContractDigest").is_none());
    assert_eq!(unknown["records"], serde_json::json!([]));

    let archived = run(&cockpit_knowledge::experience::ArchiveExperienceQuery {
        work_item_id: Some("WI-API".into()),
        context_work_item_id: None,
        limit: 8,
    });
    assert_eq!(archived["records"][0]["workItemId"], "WI-API");
    assert!(archived.get("contextWorkItemId").is_none());
    let return_to_original: cockpit_protocol::ContractAmendmentRequest =
        serde_json::from_value(serde_json::json!({
            "schemaVersion": 1,
            "changeId": "restore-original-effective-scope",
            "reason": "A to B to A on the same HEAD",
            "expectedContractDigest": amendment["newContractDigest"],
            "changes": [{"path":"/outOfScope","operation":"replace","value":["Makefile"]}]
        }))
        .unwrap();
    let restoration = cockpit_repository::apply_work_item_contract_amendment(
        &root,
        current,
        &return_to_original,
        &runtime,
    )
    .unwrap();
    assert!(restoration.policy_review_required);
    let second_notice = approve();
    assert_ne!(second_notice, first_notice);
    let restored = run(&query);
    assert_eq!(restored["records"], first["records"]);
    assert_eq!(restored["queryHead"], first["queryHead"]);
    let replay = cockpit_repository::apply_work_item_contract_amendment(
        &root,
        current,
        &return_to_original,
        &runtime,
    )
    .unwrap();
    assert_eq!(replay.journal_digest, restoration.journal_digest);
    let summary_path = root.join(format!(".ai/work-items/active/{current}.summary.json"));
    let mut synthetic_summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    synthetic_summary["preflightState"] = "red".into();
    fs::write(
        &summary_path,
        serde_json::to_vec(&synthetic_summary).unwrap(),
    )
    .unwrap();
    let red_context = run(&query);
    assert_eq!(red_context["coverage"]["state"], "partial");
    assert_eq!(red_context["records"], serde_json::json!([]));
    assert!(red_context.get("contextContractDigest").is_none());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn experience_scope_review_delegation_forwards_accepted_advice() {
    use cockpit_repository::{
        QueryFailure, amend_work_item_contract_with_runtime,
        preflight_work_item_with_runtime_report, record_reopen_delegation,
        reopen_archived_work_item_with_test_hooks, repository_id, review_scope_amendment_delegated,
    };
    use serde_json::{Value, json};
    let root = repository("delegated-scope-advice");
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/example/ai-cockpit.git",
    ]);
    git(&["tag", "v1.1.3", "HEAD"]);
    let id = "WI-DELEGATED-SCOPE-ADVICE";
    let runtime = runtime();
    start_work_item(
        &root,
        id,
        "reopened scope fixture",
        "projection goal",
        &[".ai/**".into()],
    )
    .expect("start");
    cockpit_repository::plan_resource_finalization_with_runtime(
        &root,
        id,
        &cockpit_protocol::ResourceFinalizationContext {
            provider: "github".into(),
            base_remote: "origin".into(),
            base_branch: "main".into(),
            branch: "feature/scope-fixture".into(),
            worktree: root.to_string_lossy().into_owned(),
            pull_request: "https://github.com/example/ai-cockpit/pull/1".into(),
        },
        &runtime,
    )
    .expect("bind the exact synthetic archived destination using finalize-plan");
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(&root, &contract).expect("preflight");
    checkpoint_work_item(&root, id).expect("checkpoint");
    record_verification(
        &root,
        id,
        &json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&root, id).expect("finish");
    archive_work_item(&root, id).expect("archive");
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/archive/{id}.archive.json"))).unwrap(),
    )
    .unwrap();
    let now = chrono::Utc::now();
    let head = git(&["rev-parse", "HEAD"]);
    fs::write(root.join("ci-failure.log"), "scope_exceeded: docs/x.md\n").unwrap();
    let reopened = json!({
        "schemaVersion": 1, "decisionId": "work-item-reopen", "workItemId": id,
        "repositoryId": repository_id(&root), "archiveManifestDigest": cockpit_protocol::digest_json(&manifest).unwrap(),
        "trigger": "contract_gate_failure", "failureEvidenceRefs": ["ci-failure.log"],
        "releaseTag": "v1.1.3", "actor": "TEST-ACTOR", "authoritySource": "TEST-AUTHORITY",
        "reason": "fixture scope change", "resumeCondition": "scope corrected",
        "decidedAt": (now-chrono::Duration::minutes(1)).to_rfc3339(),
        "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime.runtime_digest,
    });
    reopen_archived_work_item_with_test_hooks(
        &root,
        id,
        &reopened,
        &runtime,
        &|_| Ok(()),
        &|route, _| {
            if route == "repos/example/ai-cockpit" {
                Ok("main".into())
            } else if route.ends_with("/branches/main")
                || route.ends_with("/commits/refs/tags/v1.1.3")
            {
                Ok(head.clone())
            } else if route.ends_with("/git/ref/tags/v1.1.3") {
                Ok("tagobject".into())
            } else {
                Err(QueryFailure::NotFound)
            }
        },
    )
    .unwrap();
    fs::remove_file(root.join("ci-failure.log")).unwrap();
    let path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let amendment = amend_work_item_contract_with_runtime(
        &root,
        id,
        &json!({"scopeAppend":["docs/own.md"]}),
        "scope fixture",
        &runtime,
    )
    .unwrap();
    assert_eq!(amendment["policyReviewRequired"], true);
    let pending = preflight_work_item_with_runtime_report(&root, &path, &runtime).unwrap();
    assert!(
        serde_json::to_value(pending.execution_checklist)
            .unwrap()
            .get("knowledgeRecommendation")
            .is_none()
    );
    let delegation = json!({
        "schemaVersion":1,"decisionId":"work-item-reopen-delegation","workItemId":id,
        "repositoryId":repository_id(&root),"releaseTag":"v1.1.3","triggers":[],"maxReopens":2,
        "scopeReview":{"allowedScopePatterns":["docs/**"],"maxPathsPerAmendment":2,"maxReviews":1},
        "expiresAt":(now+chrono::Duration::days(7)).to_rfc3339(),
        "decidedAt":(now-chrono::Duration::minutes(1)).to_rfc3339(),
        "actor":"TEST-OWNER","authoritySource":"TEST-AUTHORITY","reason":"fixture scope delegation",
        "runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,
    });
    record_reopen_delegation(&root, id, &delegation, &runtime).unwrap();
    let receipt = review_scope_amendment_delegated(&root, id, &runtime).unwrap();
    assert_eq!(receipt["state"], "scope_review_recorded");
    assert_eq!(
        receipt["knowledgeRecommendation"]["contextWorkItemId"], id,
        "{receipt:#}"
    );
    assert!(receipt["knowledgeRecommendation"]["scopeTransitionId"].is_string());
    if let Ok(replay) = review_scope_amendment_delegated(&root, id, &runtime) {
        assert!(replay.get("knowledgeRecommendation").is_none());
    }
    fs::remove_dir_all(root).unwrap();
}

fn fixture_scope_review_request(root: &Path, id: &str) -> serde_json::Value {
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{id}.summary.json"))).unwrap(),
    )
    .unwrap();
    serde_json::json!({"decisionEvidence": {
        "schemaVersion": 1,
        "decision": "confirm_review",
        "decisionId": "contract-preflight-review",
        "recordedBy": "human:Fixture",
        "recordedAt": chrono::Utc::now().to_rfc3339(),
        "reason": "approve this exact synthetic snapshot",
        "repositoryId": cockpit_repository::repository_id(root),
        "workItemId": id,
        "contractDigest": summary["preflightContractDigest"],
        "preflightDecisionDigest": summary["preflightDecisionDigest"],
        "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"]
    }})
}

fn fixture_amendment_with_pending_review(
    root: &Path,
    id: &str,
    checkpointed: bool,
) -> (PathBuf, serde_json::Value) {
    use cockpit_repository::{
        WorkItemStartOptions, amend_work_item_contract_with_runtime,
        preflight_work_item_with_runtime_report, record_work_item_governance_controls_with_runtime,
        start_work_item_with_options,
    };
    let runtime = runtime();
    start_work_item_with_options(
        root,
        id,
        "fixture scope revision",
        "use effective scope",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let preflight = preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    if preflight.decision.human_decision_request.is_some() {
        let request = fixture_scope_review_request(root, id);
        record_work_item_governance_controls_with_runtime(root, id, &request, &runtime).unwrap();
    }
    if checkpointed {
        checkpoint_work_item(root, id).unwrap();
    }
    let receipt = amend_work_item_contract_with_runtime(
        root,
        id,
        &serde_json::json!({"scopeAppend": ["docs/design.md"]}),
        "exercise a real scope amendment",
        &runtime,
    )
    .unwrap();
    assert_eq!(receipt["checkpointed"], checkpointed);
    assert_eq!(receipt["policyReviewRequired"], true);
    let pending = preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    assert!(pending.decision.human_decision_request.is_some());
    assert!(
        serde_json::to_value(pending.execution_checklist)
            .unwrap()
            .get("knowledgeRecommendation")
            .is_none()
    );
    (contract, fixture_scope_review_request(root, id))
}

#[test]
fn scope_change_before_first_checkpoint_emits_after_native_review_once() {
    let root = repository("scope-before-checkpoint");
    let id = "WI-BEFORE-CHECKPOINT-SCOPE";
    let (_, request) = fixture_amendment_with_pending_review(&root, id, false);
    let apply = || {
        cockpit_repository::record_work_item_governance_controls_with_runtime(
            &root,
            id,
            &request,
            &runtime(),
        )
    };
    let accepted = apply().unwrap();
    assert_eq!(accepted["checkpointCount"], 0);
    assert_eq!(accepted["knowledgeRecommendation"]["contextWorkItemId"], id);
    assert!(accepted["knowledgeRecommendation"]["scopeTransitionId"].is_string());
    if let Ok(replay) = apply() {
        assert!(replay.get("knowledgeRecommendation").is_none());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn scope_change_does_not_consume_advice_for_a_stale_git_snapshot() {
    let root = repository("scope-stale-review");
    let id = "WI-STALE-SNAPSHOT-SCOPE";
    let (contract, request) = fixture_amendment_with_pending_review(&root, id, true);
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/design.md"), "new source snapshot\n").unwrap();
    assert!(
        Command::new("git")
            .args(["add", "--", "docs/design.md"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    commit_empty_baseline(&root);
    let apply = |value: &serde_json::Value| {
        cockpit_repository::record_work_item_governance_controls_with_runtime(
            &root,
            id,
            value,
            &runtime(),
        )
    };
    if let Ok(stale) = apply(&request) {
        assert!(stale.get("knowledgeRecommendation").is_none(), "{stale:#}");
    }
    let refreshed =
        cockpit_repository::preflight_work_item_with_runtime_report(&root, &contract, &runtime())
            .unwrap();
    assert!(refreshed.decision.human_decision_request.is_none());
    assert_eq!(
        refreshed.decision.review_state.as_deref(),
        Some("human_decision_recorded")
    );
    let current_request = fixture_scope_review_request(&root, id);
    assert_ne!(
        current_request["decisionEvidence"]["repositorySnapshotDigest"],
        request["decisionEvidence"]["repositorySnapshotDigest"]
    );
    let accepted = serde_json::to_value(refreshed.execution_checklist).unwrap();
    assert_eq!(accepted["knowledgeRecommendation"]["contextWorkItemId"], id);
    assert!(accepted["knowledgeRecommendation"]["scopeTransitionId"].is_string());
    if let Ok(replay) = apply(&current_request) {
        assert!(replay.get("knowledgeRecommendation").is_none());
    }
    fs::remove_dir_all(root).unwrap();
}
