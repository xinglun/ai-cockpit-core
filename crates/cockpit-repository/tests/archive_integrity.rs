use cockpit_repository as repository;
#[path = "support/unbound_verification_fixture.rs"]
mod unbound_verification_fixture;
use crate::unbound_verification_fixture::run_unbound_verification;

use cockpit_core::{Digest, EvidenceState};
use cockpit_git::GitRepository;
use cockpit_protocol::{
    AssuranceLevel, ConcurrencyBoundary, DataClassification, DelegatedEvidence,
    EvidencePersistence, EvidenceRetention, EvidenceValidity, HumanDecision,
    ResourceFinalizationContext, RuntimeContext, VerificationStage, VerificationTier,
};
use cockpit_repository::{
    ActiveArtifactReconciliationReceipt, ArchivedVerificationRecoveryRequest, WorkItemStartOptions,
    acquire_parallel_slot, amend_work_item_contract, archive_historical_work_item_with_runtime,
    archive_work_item, attach, checkpoint_work_item, close_work_item_with_decision,
    close_work_item_with_structured_decision, evidence_purge_plan, evidence_state_for_contract,
    export_audit_events, finish_work_item, governance_decision_for_contract,
    implementation_approach, import_delegated_evidence, plan_resource_finalization,
    preflight_work_item, reconcile_active_artifacts,
    record_archived_verification_recovery_with_runtime, record_verification,
    record_verification_with_runtime, record_work_item_governance_controls, release_parallel_slot,
    render_human_outcome, set_evidence_retention_policy, set_work_item_concurrency_boundary,
    set_work_item_intelligence, start_work_item, start_work_item_with_options, status,
};
use cockpit_verification::{VerificationCoverageManifest, VerificationPlanReceipt};
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

fn require_fixture_git(command: &mut Command, action: &str) {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{action}: {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{action}: {command:?}: {}; stdout={}; stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_commit(path: &std::path::Path, files: &[&str], message: &str) {
    if !files.is_empty() {
        let mut add = Command::new("git");
        add.args(["add", "--"]).args(files).current_dir(path);
        require_fixture_git(&mut add, "git add fixture");
    }

    let mut commit = Command::new("git");
    commit
        .args([
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
        ])
        .current_dir(path);
    if files.is_empty() {
        commit.arg("--allow-empty");
    }
    require_fixture_git(commit.args(["-m", message]), "git commit fixture");
}

fn repository() -> std::path::PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "cockpit-archive-integrity-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("directory");
    require_fixture_git(
        Command::new("git").args(["init", "-q"]).current_dir(&path),
        "git init fixture",
    );
    git_commit(&path, &[], "fixture baseline");
    attach(&path).expect("attach");
    path
}

fn prepare_for_verification(path: &std::path::Path, work_item_id: &str) {
    plan_resource_finalization(
        path,
        work_item_id,
        &ResourceFinalizationContext {
            branch: format!("feature/{work_item_id}"),
            worktree: path.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{work_item_id}"),
        },
    )
    .expect("finalization plan");
    prepare_without_finalization_plan(path, work_item_id);
}

fn prepare_without_finalization_plan(path: &std::path::Path, work_item_id: &str) {
    let contract = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let decision = preflight_work_item(path, &contract).expect("preflight");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "preflight blocked archive-integrity fixture: {decision:#?}"
    );
    checkpoint_work_item(path, work_item_id).expect("checkpoint");
}

#[test]
fn finish_rejects_provisional_resource_context_before_finish_ready() {
    let path = repository();
    let work_item_id = "WI-FINISH-REQUIRES-PLAN";
    start_work_item(
        &path,
        work_item_id,
        "require explicit resource finalization",
        "fail closed before finish creates an unarchivable state",
        &[".ai/**".into()],
    )
    .expect("start");
    plan_resource_finalization(
        &path,
        work_item_id,
        &ResourceFinalizationContext {
            branch: format!("feature/{work_item_id}"),
            worktree: path.display().to_string(),
            base_branch: "unknown".into(),
            base_remote: "unknown".into(),
            provider: "unknown".into(),
            pull_request: "unknown".into(),
        },
    )
    .expect("record the explicitly applicable but provisional resource context");
    prepare_without_finalization_plan(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let error = finish_work_item(&path, work_item_id)
        .expect_err("provisional resource context must block finish");
    assert!(error.to_string().contains("non-provisional"));
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            path.join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
        )
        .expect("summary"),
    )
    .expect("summary JSON");
    assert_eq!(summary["state"], "checkpointed");
    assert!(
        !path
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.task-report.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn no_resource_context_can_finish_archive_and_close_without_provider_evidence() {
    let path = repository();
    let work_item_id = "WI-NO-EXTERNAL-RESOURCE";
    start_work_item(
        &path,
        work_item_id,
        "local object-engineering change",
        "complete without a provider release resource",
        &[".ai/**".into()],
    )
    .expect("start");

    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    assert!(contract.get("resourceContext").is_none());

    let decision = preflight_work_item(&path, &contract_path).expect("preflight");
    assert_ne!(decision.state, cockpit_core::DecisionState::Red);
    checkpoint_work_item(&path, work_item_id).expect("checkpoint");
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish without external resource");
    archive_work_item(&path, work_item_id).expect("archive without external resource");
    close_work_item_with_decision(&path, work_item_id, "approved")
        .expect("close without external resource finalization");

    assert!(
        path.join(".ai/decisions")
            .join(format!("{work_item_id}.close.json"))
            .is_file()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

fn finish_ordinary_for_discovery_fixture(path: &std::path::Path, id: &str) {
    start_work_item(
        path,
        id,
        "preserve archive while cleanup discovery is busy",
        "retain ordinary finish evidence without relying on discovery indexing",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_without_finalization_plan(path, id);
    record_verification(
        path,
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(path, id).expect("finish");
}

#[test]
fn archive_is_not_blocked_by_the_live_cleanup_discovery_publisher() {
    let path = repository();
    let id = "WI-CLEANUP-DISCOVERY-CONTENTION";
    finish_ordinary_for_discovery_fixture(&path, id);
    cockpit_repository::refresh_local_cleanup_discovery(&path)
        .expect("prime backfill at the old HEAD");
    let live = path.join(".git/cockpit-cleanup-live-v1");
    fs::create_dir_all(&live).expect("live discovery directory");
    let held = fs::File::create(live.join("publisher.lock")).expect("publisher lock");
    held.lock().expect("hold the live discovery publisher lock");
    let receipt = archive_work_item(&path, id).expect("archive despite busy discovery publisher");
    assert_eq!(receipt.state, "archived");
    let output = serde_json::to_value(receipt).expect("archive result JSON");
    assert_eq!(
        output["cleanupDiscovery"],
        "pending_reindex_after_primary_commit"
    );
    let archive = path.join(".ai/work-items/archive");
    let manifest = archive.join(format!("{id}.archive.json"));
    let archived_bytes = fs::read(&manifest).expect("canonical archive despite held lock");
    let verification_path = path.join(format!(".ai/evidence/{id}.verification.json"));
    let verification_bytes = fs::read(&verification_path).expect("retained evidence");
    assert!(!live.join("published").exists());
    assert!(!cockpit_repository::local_cleanup_discovery_needs_refresh(
        &path
    ));
    assert!(!path.join(format!(".ai/decisions/{id}.close.json")).exists());

    git_commit(
        &path,
        &[
            ".ai/work-items/archive",
            &format!(".ai/evidence/{id}.verification.json"),
        ],
        "land the canonical ordinary archive",
    );
    assert!(cockpit_repository::local_cleanup_discovery_needs_refresh(
        &path
    ));
    let runtime = RuntimeContext {
        runtime_version: "0.2.23".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime"),
    };
    let calls = std::cell::Cell::new(0);
    let options = WorkItemStartOptions {
        authority: "authorized".into(),
        acceptance_criteria: vec!["continue independent work after the archive lands".into()],
        ..WorkItemStartOptions::default()
    };
    let mut declaration = cockpit_repository::WorkItemStartDeclaration {
        work_item_id: "WI-CLEANUP-DISCOVERY-NEXT",
        intent: "start the next normal work item",
        goal: "schedule bounded local cleanup discovery after the archive lands",
        scope: &["later.rs".into()],
        options: &options,
        sources: &[],
        prepare: false,
    };
    let discover = |root: &std::path::Path| {
        assert!(cockpit_repository::local_cleanup_discovery_needs_refresh(
            root
        ));
        cockpit_repository::refresh_local_cleanup_discovery(root)
            .expect("scheduled committed-archive discovery");
        calls.set(calls.get() + 1);
    };
    let draft = cockpit_repository::start_work_item_with_preparation_and_cleanup_discovery(
        &path,
        &declaration,
        &runtime,
        None,
        &discover,
    )
    .expect("start ordinary next work item");
    assert_eq!(draft["state"], "implementation_active");
    assert_eq!(calls.get(), 0);
    assert!(cockpit_repository::local_cleanup_discovery_needs_refresh(
        &path
    ));
    assert!(
        !live.join("published").exists(),
        "live publisher still held"
    );

    declaration.prepare = true;
    let prepared = cockpit_repository::start_work_item_with_preparation_and_cleanup_discovery(
        &path,
        &declaration,
        &runtime,
        None,
        &discover,
    )
    .expect("checkpoint the next ordinary work item");
    assert_eq!(prepared["state"], "checkpointed", "{prepared:#}");
    assert_eq!(calls.get(), 1);
    assert!(!cockpit_repository::local_cleanup_discovery_needs_refresh(
        &path
    ));
    let backfill = path.join(".git/cockpit-cleanup-backfill-v1");
    let page: serde_json::Value = serde_json::from_slice(
        &fs::read(backfill.join("page-00000000000000000001.json")).expect("first backfill page"),
    )
    .expect("backfill page JSON");
    assert_eq!(page["ids"], serde_json::json!([id]));
    assert!(
        !live.join("published").exists(),
        "live publisher still held"
    );
    assert_eq!(fs::read(manifest).unwrap(), archived_bytes);
    assert_eq!(
        cockpit_repository::outcome_v2(&path, id)
            .expect("validate intact canonical archive")
            .state,
        cockpit_protocol::OutcomeState::Verified
    );
    assert_eq!(fs::read(verification_path).unwrap(), verification_bytes);
    assert!(!path.join(format!(".ai/decisions/{id}.close.json")).exists());
    assert!(
        !path
            .join(format!(".ai/decisions/{id}.finalize.json"))
            .exists()
    );
    drop(held);
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn ordinary_archive_refuses_non_contention_cleanup_discovery_errors() {
    for (expected, dir) in [("Invalid", true), ("Unavailable", false)] {
        let path = repository();
        let id = "WI-CLEANUP-DISCOVERY-INVALID";
        finish_ordinary_for_discovery_fixture(&path, id);
        let active = path.join(format!(".ai/work-items/active/{id}.contract.json"));
        let original = fs::read(&active).unwrap();
        let live = path.join(".git/cockpit-cleanup-live-v1");
        if dir {
            fs::create_dir_all(&live).unwrap();
            fs::write(live.join("published"), b"invalid publication").unwrap();
        } else {
            fs::write(live, b"not an index directory").unwrap();
        }
        let failure = archive_work_item(&path, id).expect_err(expected);
        assert!(
            failure.to_string().contains(&format!(
                "cleanup candidate could not be recorded: {expected}"
            )),
            "{failure}"
        );
        assert_eq!(fs::read(active).unwrap(), original);
        assert!(
            !path
                .join(format!(".ai/work-items/archive/{id}.archive.json"))
                .exists()
        );
        fs::remove_dir_all(path).expect("cleanup");
    }
}

#[test]
fn busy_archive_refuses_unreadable_or_non_new_primary_rediscovery() {
    for source in ["corrupt", "current", "backfill_checkpoint"] {
        let path = repository();
        let id = "WI-CLEANUP-DISCOVERY-UNCONFIRMED";
        finish_ordinary_for_discovery_fixture(&path, id);
        let live = path.join(".git/cockpit-cleanup-live-v1");
        fs::create_dir_all(&live).unwrap();
        let held = fs::File::create(live.join("publisher.lock")).unwrap();
        held.lock().unwrap();
        let expected = if source != "corrupt" {
            let archive = path.join(".ai/work-items/archive");
            fs::create_dir_all(&archive).unwrap();
            let name = format!("{id}.contract.json");
            let existing = archive.join(&name);
            fs::write(&existing, b"prior archived Contract path").unwrap();
            git_commit(
                &path,
                &[&format!(".ai/work-items/archive/{name}")],
                "commit an already-discovered archive path",
            );
            if source == "backfill_checkpoint" {
                cockpit_repository::refresh_local_cleanup_discovery(&path)
                    .expect("index the previous HEAD");
            }
            fs::remove_file(existing).unwrap();
            if source == "backfill_checkpoint" {
                git_commit(
                    &path,
                    &[&format!(".ai/work-items/archive/{name}")],
                    "remove archive path from primary but not from indexed HEAD",
                );
            }
            "landing is not a new discovery path"
        } else {
            let backfill = path.join(".git/cockpit-cleanup-backfill-v1");
            fs::create_dir_all(&backfill).unwrap();
            fs::write(backfill.join("published"), b"invalid backfill publication").unwrap();
            "rediscovery proof unavailable: Invalid"
        };
        let failure = archive_work_item(&path, id).expect_err(expected);
        assert!(failure.to_string().contains("Busy"), "{failure}");
        assert!(failure.to_string().contains(expected), "{failure}");
        assert!(
            !path
                .join(format!(".ai/work-items/archive/{id}.archive.json"))
                .exists()
        );
        drop(held);
        fs::remove_dir_all(path).expect("cleanup");
    }
}

#[test]
fn archive_defers_later_external_evidence_but_close_remains_blocked() {
    let path = repository();
    let work_item_id = "WI-ARCHIVE-DEFERS-EXTERNAL-EVIDENCE";
    start_work_item_with_options(
        &path,
        work_item_id,
        "archive evidence boundary",
        "allow archival before reviewed provider actions create their required evidence",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec![
                "verification".into(),
                "external_evidence".into(),
                "delegated:github".into(),
            ],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    prepare_without_finalization_plan(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.103",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    finish_work_item(&path, work_item_id).expect("finish defers later external evidence");
    archive_work_item(&path, work_item_id)
        .expect("archive defers later external and delegated evidence");

    let error = close_work_item_with_decision(&path, work_item_id, "approved")
        .expect_err("close must still require the declared external evidence");
    assert!(
        error.to_string().contains("required_evidence_missing"),
        "unexpected close error: {error}"
    );
    fs::remove_dir_all(path).expect("cleanup");
}

fn record_old_typed_verification(
    path: &std::path::Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) {
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    preflight_work_item(path, &contract_path).expect("preflight");
    checkpoint_work_item(path, work_item_id).expect("checkpoint");
    let snapshot = GitRepository::discover(path)
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_unbound_verification(
        path,
        &cockpit_repository::RepositoryVerificationRequest {
            node_id: format!("{work_item_id}-verification"),
            program: "true".into(),
            args: Vec::new(),
            scope: vec![".ai/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("old verification");
    record_verification_with_runtime(
        path,
        work_item_id,
        &serde_json::to_value(run.receipt).expect("verification receipt JSON"),
        runtime,
        &snapshot,
    )
    .expect("record old verification");
    finish_work_item(path, work_item_id).expect("finish");
}

#[test]
fn explicit_historical_archive_preserves_typed_old_runtime_evidence() {
    let path = repository();
    let work_item_id = "WI-HISTORICAL-ARCHIVE";
    let old_runtime = RuntimeContext {
        runtime_version: "0.2.90".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"old-runtime"),
    };
    let current_runtime = RuntimeContext {
        runtime_version: "0.2.91".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"current-runtime"),
    };
    start_work_item(
        &path,
        work_item_id,
        "historical archive",
        "reconcile old evidence",
        &[".ai/**".into()],
    )
    .expect("start");
    record_old_typed_verification(&path, work_item_id, &old_runtime);
    let evidence_path = path
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence_before = fs::read(&evidence_path).expect("evidence before archive");

    archive_historical_work_item_with_runtime(&path, work_item_id, &current_runtime)
        .expect("explicit historical archive");

    assert_eq!(
        fs::read(&evidence_path).expect("evidence after archive"),
        evidence_before
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(
            path.join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
        )
        .expect("archive manifest"),
    )
    .expect("manifest JSON");
    assert_eq!(
        manifest["archiveRoute"],
        "historical_evidence_compatibility"
    );
    assert_eq!(
        manifest["historicalEvidence"]["path"],
        format!(".ai/evidence/{work_item_id}.verification.json")
    );
    assert_eq!(manifest["historicalEvidence"]["runtimeVersion"], "0.2.90");
    assert_eq!(
        manifest["historicalEvidence"]["runtimeDigest"],
        old_runtime.runtime_digest.to_string()
    );
    assert_eq!(
        manifest["historicalEvidence"]["fileDigest"],
        Digest::sha256_bytes(&evidence_before).to_string()
    );
    reconcile_active_artifacts(&path, work_item_id).expect("historical manifest validates");
    let outcome =
        cockpit_repository::outcome_v2_with_runtime(&path, work_item_id, &current_runtime)
            .expect("explicit historical Outcome remains readable without a current typed report");
    assert_eq!(
        outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert!(!outcome.unknowns.contains(&"outcome_report_invalid".into()));
    fs::write(&evidence_path, b"tampered").expect("tamper historical evidence");
    let error = reconcile_active_artifacts(&path, work_item_id)
        .expect_err("tampered historical evidence must fail closed");
    assert!(error.to_string().contains("digest"));

    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn historical_archive_rejects_current_runtime_and_invalid_evidence_without_mutation() {
    let path = repository();
    let current_runtime = RuntimeContext {
        runtime_version: "0.2.91".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"current-runtime"),
    };
    let work_item_id = "WI-HISTORICAL-ARCHIVE-REJECT";
    start_work_item(
        &path,
        work_item_id,
        "reject invalid archive",
        "preserve active state",
        &[".ai/**".into()],
    )
    .expect("start");
    record_old_typed_verification(&path, work_item_id, &current_runtime);
    let active_contract = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let active_contract_before = fs::read(&active_contract).expect("active Contract");
    let error = archive_historical_work_item_with_runtime(&path, work_item_id, &current_runtime)
        .expect_err("current Runtime evidence must use normal archive");
    assert!(error.to_string().contains("different Runtime identity"));
    assert_eq!(
        fs::read(&active_contract).expect("Contract after rejection"),
        active_contract_before
    );
    assert!(
        !path
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"))
            .exists()
    );

    let invalid_id = "WI-HISTORICAL-ARCHIVE-MALFORMED";
    start_work_item(
        &path,
        invalid_id,
        "reject malformed archive",
        "preserve malformed evidence",
        &[".ai/**".into()],
    )
    .expect("start malformed");
    record_old_typed_verification(
        &path,
        invalid_id,
        &RuntimeContext {
            runtime_version: "0.2.90".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"old-runtime"),
        },
    );
    let invalid_evidence = path
        .join(".ai/evidence")
        .join(format!("{invalid_id}.verification.json"));
    fs::write(&invalid_evidence, b"{\"passed\":true}").expect("malformed evidence");
    let error = archive_historical_work_item_with_runtime(&path, invalid_id, &current_runtime)
        .expect_err("malformed evidence must be rejected");
    assert!(
        error.to_string().contains("typed schema-v2") || error.to_string().contains("complete")
    );
    assert!(
        !path
            .join(".ai/work-items/archive")
            .join(format!("{invalid_id}.archive.json"))
            .exists()
    );

    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn finalize_plan_after_checkpoint_and_verification_is_rejected_without_mutation() {
    let path = repository();
    let work_item_id = "WI-LATE-FINALIZE-PLAN";
    start_work_item(
        &path,
        work_item_id,
        "preserve verification identity",
        "reject a late resource plan instead of invalidating a completed receipt silently",
        &[".ai/**".into()],
    )
    .expect("start");
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let summary_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let evidence_path = path
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    preflight_work_item(&path, &contract_path).expect("preflight");
    checkpoint_work_item(&path, work_item_id).expect("checkpoint");
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    let before_contract = fs::read(&contract_path).expect("contract before late plan");
    let before_summary = fs::read(&summary_path).expect("summary before late plan");
    let before_evidence = fs::read(&evidence_path).expect("evidence before late plan");

    let error = plan_resource_finalization(
        &path,
        work_item_id,
        &ResourceFinalizationContext {
            branch: format!("feature/{work_item_id}"),
            worktree: path.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/900".into(),
        },
    )
    .expect_err("late finalize-plan must be rejected");
    assert!(error.to_string().contains("before verification"));
    assert_eq!(
        fs::read(&contract_path).expect("contract after late plan"),
        before_contract
    );
    assert_eq!(
        fs::read(&summary_path).expect("summary after late plan"),
        before_summary
    );
    assert_eq!(
        fs::read(&evidence_path).expect("evidence after late plan"),
        before_evidence
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn amendment_detects_formal_receipt_when_legacy_summary_has_no_verification_array() {
    let path = repository();
    let work_item_id = "WI-AMEND-FORMAL-RECEIPT";
    start_work_item(
        &path,
        work_item_id,
        "retain formal receipt identity",
        "mark a contract change for revalidation when the receipt is the only verification marker",
        &[".ai/**".into()],
    )
    .expect("start");
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    preflight_work_item(&path, &contract_path).expect("preflight");
    checkpoint_work_item(&path, work_item_id).expect("checkpoint");
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let result = amend_work_item_contract(
        &path,
        work_item_id,
        &serde_json::json!({
            "acceptanceAppend": ["formal receipt is invalidated by a Contract change"]
        }),
        "prove amendment invalidation uses the formal receipt as evidence",
    )
    .expect("amendment");
    assert_eq!(result["verificationStarted"], true);
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            path.join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
        )
        .expect("summary"),
    )
    .expect("summary JSON");
    assert_eq!(
        summary["verificationInvalidatedByContractAmendment"]["contractHash"],
        result["contractHash"]
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn custom_required_evidence_class_projection_requires_digest_bound_regular_files() {
    let path = repository();
    let work_item_id = "WI-CUSTOM-EVIDENCE-CLASS";
    start_work_item_with_options(
        &path,
        work_item_id,
        "bind custom evidence classes",
        "require explicit digest-bound evidence for non-built-in classes",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["performance".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let summary_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let evidence_path = path.join("performance-measurement.txt");
    fs::write(&evidence_path, b"p50=1ms\np95=2ms\n").expect("evidence file");
    let contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract bytes"))
            .expect("contract JSON");
    let contract_digest = cockpit_protocol::digest_json(&contract_value).expect("contract digest");
    let snapshot = GitRepository::discover(&path)
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let contract: cockpit_protocol::Contract =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract bytes"))
            .expect("contract JSON");
    assert_eq!(
        evidence_state_for_contract(&path, &contract, &snapshot).expect("missing projection"),
        EvidenceState::Missing
    );
    let report = cockpit_repository::validate_work_item_governance_controls(&path, work_item_id)
        .expect("validate missing projection");
    assert_eq!(report.evidence_classes, "unknown");
    assert!(
        report
            .unknowns
            .iter()
            .any(|unknown| unknown == "evidence_classes_missing")
    );

    let input = serde_json::json!({
        "evidenceClasses": {
            "schemaVersion": 1,
            "contractDigest": contract_digest.to_string(),
            "items": [{
                "class": "performance",
                "evidence": [{
                    "type": "measurement",
                    "path": "performance-measurement.txt",
                    "locator": "p50,p95",
                    "verification": "passed",
                    "digest": Digest::sha256_bytes(&fs::read(&evidence_path).expect("evidence bytes")).to_string()
                }]
            }]
        }
    });
    record_work_item_governance_controls(&path, work_item_id, &input)
        .expect("record digest-bound evidence projection");
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary")).expect("summary JSON");
    assert!(summary["evidenceClasses"].is_object());
    let contract: cockpit_protocol::Contract =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract bytes"))
            .expect("contract JSON");
    let state = evidence_state_for_contract(&path, &contract, &snapshot).expect("valid projection");
    assert_eq!(
        state,
        EvidenceState::Complete,
        "summary={summary:#?} contract_digest={contract_digest} file_digest={}",
        Digest::sha256_bytes(&fs::read(&evidence_path).expect("evidence bytes"))
    );
    let report = cockpit_repository::validate_work_item_governance_controls(&path, work_item_id)
        .expect("validate complete projection");
    assert_eq!(report.evidence_classes, "verified");

    fs::write(&evidence_path, b"p50=9ms\np95=20ms\n").expect("changed evidence file");
    assert_eq!(
        evidence_state_for_contract(&path, &contract, &snapshot).expect("stale projection"),
        EvidenceState::Stale
    );
    let report = cockpit_repository::validate_work_item_governance_controls(&path, work_item_id)
        .expect("validate stale projection");
    assert_eq!(report.evidence_classes, "unknown");
    assert!(
        report
            .unknowns
            .iter()
            .any(|unknown| unknown == "evidence_classes_stale")
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn custom_evidence_rejects_a_symlinked_parent_directory() {
    let path = repository();
    let work_item_id = "WI-CUSTOM-EVIDENCE-PARENT-SYMLINK";
    start_work_item_with_options(
        &path,
        work_item_id,
        "reject foreign custom evidence paths",
        "ensure parent directory symlinks cannot escape the repository root",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["performance".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract bytes"))
            .expect("contract JSON");
    let contract_digest = cockpit_protocol::digest_json(&contract_value).expect("contract digest");
    let outside = tempfile::tempdir().expect("outside directory");
    let outside_file = outside.path().join("measurement.txt");
    fs::write(&outside_file, b"p50=1ms\n").expect("outside evidence");
    let repository_file = path.join("performance-measurement.txt");
    fs::write(&repository_file, b"p50=1ms\n").expect("repository evidence");
    let snapshot = GitRepository::discover(&path)
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let contract: cockpit_protocol::Contract =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract bytes"))
            .expect("contract JSON");
    let input = serde_json::json!({
        "evidenceClasses": {
            "schemaVersion": 1,
            "contractDigest": contract_digest.to_string(),
            "items": [{
                "class": "performance",
                "evidence": [{
                    "type": "measurement",
                    "path": "performance-measurement.txt",
                    "locator": "p50",
                    "verification": "passed",
                    "digest": Digest::sha256_bytes(&fs::read(&repository_file).expect("evidence bytes")).to_string()
                }]
            }]
        }
    });
    record_work_item_governance_controls(&path, work_item_id, &input)
        .expect("record regular evidence projection");
    let summary_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary bytes"))
            .expect("summary JSON");
    summary["evidenceClasses"]["items"][0]["evidence"][0]["path"] =
        serde_json::json!("foreign-evidence/measurement.txt");
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("summary JSON"),
    )
    .expect("rewrite evidence path for read-side regression");
    std::os::unix::fs::symlink(outside.path(), path.join("foreign-evidence"))
        .expect("parent symlink");
    assert_eq!(
        evidence_state_for_contract(&path, &contract, &snapshot).expect("projection state"),
        EvidenceState::Contradictory
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archived_source_recovery_preserves_history_and_replaces_only_stale_projection() {
    let path = repository();
    let work_item_id = "WI-ARCHIVED-SOURCE-RECOVERY";
    for (name, contents, message) in [
        ("base.txt", "base\n", "base"),
        ("second.txt", "second\n", "second"),
    ] {
        fs::write(path.join(name), contents).expect("source file");
        assert!(
            Command::new("git")
                .args(["add", name])
                .current_dir(&path)
                .status()
                .expect("git add")
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=AI Cockpit Test",
                    "-c",
                    "user.email=ai-cockpit-test@example.invalid",
                    "commit",
                    "-m",
                    message,
                ])
                .current_dir(&path)
                .status()
                .expect("git commit")
                .success()
        );
    }
    start_work_item_with_options(
        &path,
        work_item_id,
        "recover stale archived source evidence",
        "prove current integration verification can replace one stale projection",
        &[
            ".ai/**".into(),
            "base.txt".into(),
            "second.txt".into(),
            "performance-measurement.txt".into(),
        ],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["performance".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let measurement_path = path.join("performance-measurement.txt");
    fs::write(&measurement_path, b"p50=1ms\np95=2ms\n").expect("measurement");
    git_commit(
        &path,
        &["performance-measurement.txt"],
        "measurement fixture",
    );
    let contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract")).expect("contract");
    let contract_digest = cockpit_protocol::digest_json(&contract_value).expect("contract digest");
    record_work_item_governance_controls(
        &path,
        work_item_id,
        &serde_json::json!({
            "evidenceClasses": {
                "schemaVersion": 1,
                "contractDigest": contract_digest,
                "items": [{
                    "class": "performance",
                    "evidence": [{
                        "type": "measurement",
                        "path": "performance-measurement.txt",
                        "locator": "p50,p95",
                        "verification": "passed",
                        "digest": Digest::sha256_bytes(&fs::read(&measurement_path).expect("measurement bytes"))
                    }]
                }]
            }
        }),
    )
    .expect("record projection");
    let old_runtime = RuntimeContext {
        runtime_version: "0.2.90".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"old-runtime"),
    };
    let current_runtime = RuntimeContext {
        runtime_version: "0.2.91".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"current-runtime"),
    };
    let preflight = preflight_work_item(&path, &contract_path).expect("preflight");
    assert_ne!(
        preflight.state,
        cockpit_core::DecisionState::Red,
        "preflight blocked archived source recovery: {preflight:#?}"
    );
    checkpoint_work_item(&path, work_item_id).expect("checkpoint");
    let old_snapshot = GitRepository::discover(&path)
        .expect("git repository")
        .snapshot()
        .expect("old snapshot");
    let old_run = run_unbound_verification(
        &path,
        &cockpit_repository::RepositoryVerificationRequest {
            node_id: "project-command-0-package-fixture".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec![
                ".ai/**".into(),
                "base.txt".into(),
                "second.txt".into(),
                "performance-measurement.txt".into(),
            ],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: old_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("old verification");
    record_verification_with_runtime(
        &path,
        work_item_id,
        &serde_json::to_value(old_run.receipt).expect("old receipt JSON"),
        &old_runtime,
        &old_snapshot,
    )
    .expect("record old verification");
    finish_work_item(&path, work_item_id).expect("finish");
    archive_work_item(&path, work_item_id).expect("archive");

    let archive_root = path.join(".ai/work-items/archive");
    let historical_contract = fs::read(archive_root.join(format!("{work_item_id}.contract.json")))
        .expect("historical contract");
    let historical_summary = fs::read(archive_root.join(format!("{work_item_id}.summary.json")))
        .expect("historical summary");
    let historical_outcome = fs::read(archive_root.join(format!("{work_item_id}.outcome.json")))
        .expect("historical outcome");
    let historical_evidence = fs::read(
        path.join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json")),
    )
    .expect("historical verification");
    fs::write(&measurement_path, b"p50=9ms\np95=20ms\n").expect("changed measurement");
    let current_snapshot = GitRepository::discover(&path)
        .expect("git repository")
        .snapshot()
        .expect("current snapshot");
    let current_request = cockpit_repository::RepositoryVerificationRequest {
        node_id: "project-command-0-package-fixture".into(),
        program: "true".into(),
        args: Vec::new(),
        scope: vec![
            ".ai/**".into(),
            "base.txt".into(),
            "second.txt".into(),
            "performance-measurement.txt".into(),
        ],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: current_runtime.runtime_digest.to_string(),
        base_commit: None,
        workers: 1,
        work_item_id: None,
        timeout_seconds: None,
        policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
    };
    let mut current_run =
        run_unbound_verification(&path, &current_request).expect("current verification");
    let command_digest = current_run
        .receipt
        .execution_records
        .first()
        .expect("current execution record")
        .command_digest
        .clone();
    let coverage_manifest = VerificationCoverageManifest {
        schema_version: 1,
        source_program: "true".into(),
        source_args: Vec::new(),
        planning_program: "test-planner".into(),
        planning_args: Vec::new(),
        planning_processes_spawned: 1,
        metadata_digest: Digest::sha256_bytes(b"metadata").to_string(),
        workspace_members: vec!["fixture".into()],
        node_ids: vec![current_request.node_id.clone()],
        command_digests: vec![command_digest],
    };
    coverage_manifest.validate().expect("coverage manifest");
    let mut plan = VerificationPlanReceipt::new(
        VerificationStage::Task,
        VerificationTier::T0,
        VerificationTier::T0,
        cockpit_protocol::EvidenceAssurance::SelfDeclared,
        vec!["archived_source_recovery_test".into()],
        Vec::new(),
    )
    .expect("plan receipt");
    plan.work_item_id = Some(work_item_id.into());
    plan.repository_id = Some(cockpit_repository::repository_id(&path).to_string());
    plan.repository_snapshot_digest = Some(
        cockpit_repository::snapshot_digest(&current_run.final_snapshot)
            .expect("current snapshot digest")
            .to_string(),
    );
    plan.executed_nodes = vec![current_request.node_id.clone()];
    plan.coverage_manifest = Some(coverage_manifest);
    current_run.receipt.plan_receipt = Some(plan);
    let recovery = ArchivedVerificationRecoveryRequest {
        reason: "reviewed source integration changed the recorded measurement".into(),
        actor: "human:test".into(),
        authority_source: "test contract".into(),
        evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
        policy_refs: Vec::new(),
        verification_receipt: serde_json::to_value(current_run.receipt).expect("receipt JSON"),
    };
    let archive_contract_path = archive_root.join(format!("{work_item_id}.contract.json"));
    let mut protected: serde_json::Value = serde_json::from_slice(&historical_contract).unwrap();
    protected["governanceProfile"]["taskAuthorization"] = serde_json::json!({
        "schemaVersion":1, "agentActor":"agent:fixture", "authoritySource":"conversation:fixture",
        "allowedActions":["run_verification"], "closeoutActions":[], "publicTarget":null
    });
    fs::write(
        &archive_contract_path,
        serde_json::to_vec_pretty(&protected).unwrap(),
    )
    .unwrap();
    let denied = record_archived_verification_recovery_with_runtime(
        &path,
        work_item_id,
        &recovery,
        &current_runtime,
        &current_snapshot,
    )
    .unwrap_err();
    assert!(
        denied
            .to_string()
            .contains("task_authorization_caller_required"),
        "{denied}"
    );
    fs::write(archive_contract_path, &historical_contract).unwrap();

    record_archived_verification_recovery_with_runtime(
        &path,
        work_item_id,
        &recovery,
        &current_runtime,
        &current_snapshot,
    )
    .expect("record archived recovery");

    assert_eq!(
        historical_contract,
        fs::read(archive_root.join(format!("{work_item_id}.contract.json")))
            .expect("contract after recovery")
    );
    assert_eq!(
        historical_summary,
        fs::read(archive_root.join(format!("{work_item_id}.summary.json")))
            .expect("summary after recovery")
    );
    assert_eq!(
        historical_outcome,
        fs::read(archive_root.join(format!("{work_item_id}.outcome.json")))
            .expect("outcome after recovery")
    );
    assert_eq!(
        historical_evidence,
        fs::read(
            path.join(".ai/evidence")
                .join(format!("{work_item_id}.verification.json"))
        )
        .expect("evidence after recovery")
    );
    let recovery_path = path
        .join(".ai/decisions")
        .join(format!("{work_item_id}.verification-recovery.json"));
    let recovery: serde_json::Value =
        serde_json::from_slice(&fs::read(&recovery_path).expect("recovery receipt"))
            .expect("recovery JSON");
    assert_eq!(recovery["replacedJudgment"], "evidence_class_projection");
    assert_eq!(
        recovery["currentSourceRevision"],
        current_snapshot.head.clone().unwrap()
    );

    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn public_close_rejects_bound_resource_without_finalization_receipt() {
    let path = repository();
    let work_item_id = "WI-CLOSE-REQUIRES-FINALIZATION";
    start_work_item(
        &path,
        work_item_id,
        "enforce resource finalization at close",
        "prevent the public no-runtime API from bypassing cleanup evidence",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");
    archive_work_item(&path, work_item_id).expect("archive");

    let error = close_work_item_with_decision(&path, work_item_id, "approved")
        .expect_err("bound resources require finalization before close");
    assert!(error.to_string().contains("resource finalization"));
    assert!(
        !path
            .join(".ai/decisions")
            .join(format!("{work_item_id}.close.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn finalize_plan_replaces_partial_provisional_context_before_finish() {
    let path = repository();
    let work_item_id = "WI-PARTIAL-FINALIZATION-PLAN";
    start_work_item(
        &path,
        work_item_id,
        "bind a reviewed resource",
        "replace a partially observed finalization context",
        &[".ai/**".into()],
    )
    .expect("start");

    plan_resource_finalization(
        &path,
        work_item_id,
        &ResourceFinalizationContext {
            branch: format!("feature/{work_item_id}"),
            worktree: path.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "unknown".into(),
        },
    )
    .expect("partial context remains provisional");

    let complete = ResourceFinalizationContext {
        branch: format!("feature/{work_item_id}"),
        worktree: path.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/ai-cockpit/pull/423".into(),
    };
    plan_resource_finalization(&path, work_item_id, &complete)
        .expect("complete context replaces the provisional observation");

    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(
            path.join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
        )
        .expect("contract"),
    )
    .expect("contract JSON");
    assert_eq!(
        contract["resourceContext"]["pullRequest"],
        complete.pull_request
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_rejects_provisional_resource_context_without_moving_active_bytes() {
    let path = repository();
    let work_item_id = "WI-ARCHIVE-REQUIRES-PLAN";
    start_work_item(
        &path,
        work_item_id,
        "require explicit resource finalization",
        "fail closed before archive moves active bytes",
        &[".ai/**".into()],
    )
    .expect("start");

    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");

    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract["resourceContext"]["baseBranch"] = serde_json::json!("unknown");
    contract["resourceContext"]["baseRemote"] = serde_json::json!("unknown");
    contract["resourceContext"]["provider"] = serde_json::json!("unknown");
    contract["resourceContext"]["pullRequest"] = serde_json::json!("unknown");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract bytes"),
    )
    .expect("tamper contract to provisional context");

    let active = path.join(".ai/work-items/active");
    let before = ["contract.json", "summary.json", "outcome.json"].map(|suffix| {
        fs::read(active.join(format!("{work_item_id}.{suffix}")))
            .unwrap_or_else(|error| panic!("read active {suffix}: {error}"))
    });

    let error = archive_work_item(&path, work_item_id)
        .expect_err("provisional resource context must block archive");
    assert!(error.to_string().contains("non-provisional"));
    for (suffix, expected) in ["contract.json", "summary.json", "outcome.json"]
        .into_iter()
        .zip(before)
    {
        assert_eq!(
            fs::read(active.join(format!("{work_item_id}.{suffix}"))).expect("active bytes"),
            expected,
            "archive rejection changed active {suffix} bytes"
        );
        assert!(
            !path
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.{suffix}"))
                .exists(),
            "archive rejection created {suffix}"
        );
    }
    assert!(
        !path
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn finish_rejects_pending_provider_context_without_moving_active_bytes() {
    let path = repository();
    let work_item_id = "WI-FINISH-REJECTS-PENDING";
    start_work_item(
        &path,
        work_item_id,
        "reject pending provider context",
        "keep unfinished Work Items recoverable",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract["resourceContext"]["pullRequest"] =
        serde_json::json!("pending:WI-FINISH-REJECTS-PENDING");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract bytes"),
    )
    .expect("tamper contract to pending context");

    let error = finish_work_item(&path, work_item_id)
        .expect_err("pending provider context must block finish");
    assert!(error.to_string().contains("non-provisional"));
    assert!(
        path.join(".ai/work-items/active")
            .join(format!("{work_item_id}.summary.json"))
            .exists()
    );
    assert!(
        !path
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn finish_rejects_bare_pending_provider_context_without_moving_active_bytes() {
    let path = repository();
    let work_item_id = "WI-FINISH-REJECTS-BARE-PENDING";
    start_work_item(
        &path,
        work_item_id,
        "reject bare pending provider context",
        "keep unfinished Work Items recoverable",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract["resourceContext"]["pullRequest"] = serde_json::json!("pending");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract bytes"),
    )
    .expect("tamper contract to bare pending context");

    let error = finish_work_item(&path, work_item_id)
        .expect_err("bare pending provider context must block finish");
    assert!(error.to_string().contains("non-provisional"));
    assert!(
        path.join(".ai/work-items/active")
            .join(format!("{work_item_id}.summary.json"))
            .exists()
    );
    assert!(
        !path
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn successful_finish_clears_stale_failed_projection_after_recovery() {
    let path = repository();
    let work_item_id = "WI-FINISH-CLEARS-STALE-FAILURE";
    start_work_item(
        &path,
        work_item_id,
        "clear stale finish projection",
        "allow repaired Work Items to pass the CI lifecycle gate",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let summary_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary")).expect("summary JSON");
    summary["failedGate"] = serde_json::json!("finish.governance");
    summary["recoveryCondition"] = serde_json::json!("retry after repairing the lifecycle gate");
    summary["outcomeState"] = serde_json::json!("blocked");
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("summary bytes"),
    )
    .expect("seed stale failure projection");

    finish_work_item(&path, work_item_id).expect("fresh successful finish");
    let repaired: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("repaired summary"))
            .expect("repaired summary JSON");
    assert_eq!(repaired["state"], "finish_ready");
    assert!(repaired.get("failedGate").is_none());
    assert!(repaired.get("recoveryCondition").is_none());
    assert!(repaired.get("outcomeState").is_none());
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_accepts_explicit_non_provisional_resource_finalization_plan() {
    let path = repository();
    let work_item_id = "WI-ARCHIVE-WITH-PLAN";
    start_work_item(
        &path,
        work_item_id,
        "bind resource finalization",
        "archive only after the reviewed resource is identified",
        &[".ai/**".into()],
    )
    .expect("start");

    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");
    archive_work_item(&path, work_item_id).expect("archive after finalization plan");

    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(
            path.join(".ai/work-items/archive")
                .join(format!("{work_item_id}.contract.json")),
        )
        .expect("archived contract"),
    )
    .expect("contract JSON");
    assert_eq!(contract["resourceContext"]["baseBranch"], "main");
    assert_eq!(contract["resourceContext"]["baseRemote"], "origin");
    assert_eq!(contract["resourceContext"]["provider"], "github");
    assert!(
        contract["resourceContext"]["pullRequest"]
            .as_str()
            .expect("pull request")
            .contains(work_item_id)
    );
    assert!(
        !path
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn close_rejects_tampered_archived_artifacts() {
    let path = repository();
    start_work_item(
        &path,
        "WI-INTEGRITY",
        "integrity",
        "verify",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, "WI-INTEGRITY");
    record_verification(
        &path,
        "WI-INTEGRITY",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-INTEGRITY").expect("finish");
    archive_work_item(&path, "WI-INTEGRITY").expect("archive");
    fs::write(
        path.join(".ai/work-items/archive/WI-INTEGRITY.outcome.json"),
        br#"{"tampered":true}"#,
    )
    .expect("tamper");
    let error = close_work_item_with_decision(&path, "WI-INTEGRITY", "approved")
        .expect_err("tampered archive must be rejected");
    assert!(error.to_string().contains("digest does not match manifest"));
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_rejects_tampered_verification_even_without_declared_requirement() {
    let path = repository();
    start_work_item(
        &path,
        "WI-EVIDENCE-TAMPER",
        "tamper",
        "verify",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, "WI-EVIDENCE-TAMPER");
    record_verification(
        &path,
        "WI-EVIDENCE-TAMPER",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-EVIDENCE-TAMPER").expect("finish");
    let evidence_path = path.join(".ai/evidence/WI-EVIDENCE-TAMPER.verification.json");
    let mut evidence: serde_json::Value =
        serde_json::from_slice(&fs::read(&evidence_path).expect("evidence"))
            .expect("evidence JSON");
    evidence["passed"] = serde_json::Value::Bool(false);
    fs::write(
        &evidence_path,
        serde_json::to_vec_pretty(&evidence).expect("tampered evidence"),
    )
    .expect("write tampered evidence");
    let error = archive_work_item(&path, "WI-EVIDENCE-TAMPER")
        .expect_err("archive must fail closed on tampered evidence");
    assert!(error.to_string().contains("valid verification evidence"));
    assert!(
        path.join(".ai/work-items/active/WI-EVIDENCE-TAMPER.contract.json")
            .is_file()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_moves_implementation_approach_and_removes_active_orphan() {
    let path = repository();
    start_work_item(
        &path,
        "WI-APPROACH-ARCHIVE",
        "approach",
        "archive generated approach",
        &[".ai/**".into()],
    )
    .expect("start");
    implementation_approach(&path, "WI-APPROACH-ARCHIVE").expect("approach");
    assert!(
        path.join(".ai/work-items/active/WI-APPROACH-ARCHIVE.approach.json")
            .is_file()
    );
    prepare_for_verification(&path, "WI-APPROACH-ARCHIVE");
    record_verification(
        &path,
        "WI-APPROACH-ARCHIVE",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-APPROACH-ARCHIVE").expect("finish");
    archive_work_item(&path, "WI-APPROACH-ARCHIVE").expect("archive");

    assert!(
        !path
            .join(".ai/work-items/active/WI-APPROACH-ARCHIVE.approach.json")
            .exists()
    );
    let archived = path.join(".ai/work-items/archive/WI-APPROACH-ARCHIVE.approach.json");
    assert!(archived.is_file());
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(path.join(".ai/work-items/archive/WI-APPROACH-ARCHIVE.archive.json"))
            .expect("manifest"),
    )
    .expect("manifest JSON");
    let digest = Digest::sha256_bytes(&fs::read(&archived).expect("archived approach"));
    assert_eq!(manifest["files"]["approachDigest"], digest.to_string());
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_moves_failed_attempt_variants_and_binds_their_digests() {
    let path = repository();
    let work_item_id = "WI-FAILED-ATTEMPT-VARIANTS";
    start_work_item(
        &path,
        work_item_id,
        "preserve failed lifecycle attempts",
        "move historical blocked projections out of active during archive",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");

    let variants = [
        (
            format!("{work_item_id}.outcome.finish-blocked.json"),
            br#"{"state":"blocked","workItemId":"WI-FAILED-ATTEMPT-VARIANTS"}"#.to_vec(),
        ),
        (
            format!("{work_item_id}.events.finish-blocked.jsonl"),
            br#"{"schemaVersion":1,"eventType":"blocked"}
"#
            .to_vec(),
        ),
    ];
    for (name, bytes) in &variants {
        fs::write(path.join(".ai/work-items/active").join(name), bytes).expect("variant");
    }

    archive_work_item(&path, work_item_id).expect("archive");
    let archive = path.join(".ai/work-items/archive");
    let historical = archive.join(format!("{work_item_id}.outcome.finish-blocked.json"));
    assert_eq!(
        fs::read(&historical).expect("archived outcome variant"),
        variants[0].1
    );
    assert_eq!(
        fs::read(archive.join(format!("{work_item_id}.events.finish-blocked.jsonl")))
            .expect("archived events variant"),
        variants[1].1
    );
    for (name, _) in &variants {
        assert!(!path.join(".ai/work-items/active").join(name).exists());
    }
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{work_item_id}.archive.json"))).expect("manifest"),
    )
    .expect("manifest JSON");
    let historical_artifacts = manifest["historicalArtifacts"]
        .as_array()
        .expect("historical artifact manifest");
    assert_eq!(historical_artifacts.len(), variants.len());
    for (name, bytes) in &variants {
        let path_value = format!(".ai/work-items/archive/{name}");
        let item = historical_artifacts
            .iter()
            .find(|item| item["path"] == path_value)
            .expect("variant path bound");
        assert_eq!(
            item["digest"],
            Digest::sha256_bytes(bytes).to_string(),
            "variant digest bound"
        );
    }
    fs::write(
        archive.join(format!("{work_item_id}.outcome.finish-blocked.json")),
        br#"{"tampered":true}"#,
    )
    .expect("tamper historical variant");
    let error = close_work_item_with_decision(&path, work_item_id, "approved")
        .expect_err("tampered historical variant must be rejected");
    assert!(error.to_string().contains("historical artifact digest"));
    fs::remove_dir_all(path).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn archive_rejects_symlinked_failed_attempt_variant() {
    use std::os::unix::fs::symlink;

    let path = repository();
    let work_item_id = "WI-FAILED-ATTEMPT-SYMLINK";
    start_work_item(
        &path,
        work_item_id,
        "reject unsafe historical projection",
        "do not follow a failed-attempt symlink during archive",
        &[".ai/**".into(), "outside-history.json".into()],
    )
    .expect("start");

    let target = path.join("outside-history.json");
    fs::write(&target, br#"{"foreign":true}"#).expect("target");
    git_commit(&path, &["outside-history.json"], "history target fixture");
    let variant = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.outcome.finish-blocked.json"));
    symlink(&target, &variant).expect("variant symlink");

    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");

    let error = archive_work_item(&path, work_item_id)
        .expect_err("archive must reject symlinked historical projection");
    assert!(error.to_string().contains("regular non-symlink"));
    assert!(
        fs::symlink_metadata(&variant)
            .expect("variant metadata")
            .file_type()
            .is_symlink()
    );
    assert!(
        !path
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"))
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn status_reports_orphaned_active_variants_without_counting_them_as_work_items() {
    let path = repository();
    let work_item_id = "WI-ORPHAN-VARIANT-STATUS";
    start_work_item(
        &path,
        work_item_id,
        "report active residue",
        "make orphaned failed attempts visible",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");
    archive_work_item(&path, work_item_id).expect("archive");
    let name = format!("{work_item_id}.outcome.finish-blocked.json");
    fs::write(
        path.join(".ai/work-items/active").join(&name),
        br#"{"state":"blocked"}"#,
    )
    .expect("orphan variant");

    let repository_status = status(&path).expect("status");
    assert_eq!(repository_status.active_work_items, 0);
    assert_eq!(repository_status.active_artifacts, vec![name.clone()]);
    assert_eq!(repository_status.orphaned_active_artifacts, vec![name]);
    assert!(
        repository_status
            .readiness
            .blockers
            .contains(&"orphaned_active_artifacts_present".into())
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn reconcile_moves_variants_for_an_already_archived_work_item() {
    let path = repository();
    let work_item_id = "WI-ORPHAN-VARIANT-RECONCILE";
    start_work_item(
        &path,
        work_item_id,
        "reconcile archived residue",
        "move old failed attempts without rewriting archive truth",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");
    archive_work_item(&path, work_item_id).expect("archive");
    let name = format!("{work_item_id}.events.historical.jsonl");
    let bytes = br#"{"schemaVersion":1,"eventType":"blocked"}
"#;
    fs::write(path.join(".ai/work-items/active").join(&name), bytes).expect("orphan variant");
    let original_manifest = fs::read(
        path.join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json")),
    )
    .expect("manifest before reconcile");

    let receipt: ActiveArtifactReconciliationReceipt =
        reconcile_active_artifacts(&path, work_item_id).expect("reconcile");
    assert_eq!(receipt.state, "reconciled");
    assert_eq!(receipt.moved_artifacts.len(), 1);
    assert!(!path.join(".ai/work-items/active").join(&name).exists());
    assert_eq!(
        fs::read(path.join(".ai/work-items/archive").join(&name)).expect("archived variant"),
        bytes
    );
    assert_eq!(
        fs::read(
            path.join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
        )
        .expect("manifest after reconcile"),
        original_manifest,
        "archive truth remains immutable"
    );
    let receipt_path = path
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.artifact-reconciliation.json"));
    assert!(receipt_path.is_file());
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_rewrites_generated_outcome_references_to_archive_paths() {
    let path = repository();
    let work_item_id = "WI-ARCHIVE-PROJECTION";
    start_work_item(
        &path,
        work_item_id,
        "archive projection",
        "keep generated Outcome references valid after archive",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.15",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, work_item_id).expect("finish");
    archive_work_item(&path, work_item_id).expect("archive");

    let archive = path.join(".ai/work-items/archive");
    let active_reference = format!(".ai/work-items/active/{work_item_id}");
    let archive_reference = format!(".ai/work-items/archive/{work_item_id}");
    for suffix in ["summary.json", "events.jsonl"] {
        let bytes = fs::read(archive.join(format!("{work_item_id}.{suffix}")))
            .unwrap_or_else(|error| panic!("read archived {suffix}: {error}"));
        let text = String::from_utf8(bytes).expect("archived artifact is UTF-8");
        assert!(
            !text.contains(&active_reference),
            "archived {suffix} still references a removed active artifact: {text}"
        );
        if suffix == "events.jsonl" {
            assert!(
                text.contains(&archive_reference),
                "archived {suffix} does not expose its archive reference"
            );
        }
    }

    let archived_outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{work_item_id}.outcome.json"))).expect("archived Outcome"),
    )
    .expect("archived Outcome JSON");
    let archived_report: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{work_item_id}.task-report.json")))
            .expect("separate frozen report"),
    )
    .expect("frozen report JSON");
    assert_eq!(
        archived_outcome["taskOutcomeReport"], archived_report,
        "embedded report remains byte-equivalent in meaning to its frozen separate artifact"
    );
    let mut reader_projection = archived_outcome.clone();
    reader_projection
        .as_object_mut()
        .expect("Outcome object")
        .remove("taskOutcomeReport");
    assert!(
        !reader_projection.to_string().contains(&active_reference),
        "archive-local Outcome envelope must not retain stale active artifact references"
    );

    let handoff = render_human_outcome(
        &cockpit_repository::outcome_render_input(&path, work_item_id).expect("outcome"),
        "en",
    );
    assert!(!handoff.contains(&active_reference));

    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{work_item_id}.archive.json"))).expect("manifest"),
    )
    .expect("manifest JSON");
    for (name, suffix) in [
        ("outcome", "outcome.json"),
        ("summary", "summary.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
        ("events", "events.jsonl"),
    ] {
        let bytes =
            fs::read(archive.join(format!("{work_item_id}.{suffix}"))).expect("archived artifact");
        assert_eq!(
            manifest["files"][format!("{name}Digest")],
            Digest::sha256_bytes(&bytes).to_string(),
            "manifest digest for {name}"
        );
    }

    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_moves_parallel_intelligence_sidecar_and_binds_digest() {
    let path = repository();
    start_work_item(
        &path,
        "WI-INTELLIGENCE-ARCHIVE",
        "intelligence",
        "archive",
        &[".ai/**".into()],
    )
    .expect("start");
    set_work_item_intelligence(
        &path,
        "WI-INTELLIGENCE-ARCHIVE",
        vec!["WI-DEPENDENCY".into()],
        Vec::new(),
        true,
    )
    .expect("intelligence");
    prepare_for_verification(&path, "WI-INTELLIGENCE-ARCHIVE");
    record_verification(
        &path,
        "WI-INTELLIGENCE-ARCHIVE",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-INTELLIGENCE-ARCHIVE").expect("finish");
    archive_work_item(&path, "WI-INTELLIGENCE-ARCHIVE").expect("archive");

    let active = path.join(".ai/work-items/active/WI-INTELLIGENCE-ARCHIVE.intelligence.json");
    let archived = path.join(".ai/work-items/archive/WI-INTELLIGENCE-ARCHIVE.intelligence.json");
    assert!(!active.exists());
    assert!(archived.is_file());
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(path.join(".ai/work-items/archive/WI-INTELLIGENCE-ARCHIVE.archive.json"))
            .expect("manifest"),
    )
    .expect("manifest JSON");
    assert_eq!(
        manifest["files"]["intelligenceDigest"],
        Digest::sha256_bytes(&fs::read(&archived).expect("archived intelligence")).to_string()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn archive_requires_releasing_active_parallel_slot() {
    let path = repository();
    start_work_item(
        &path,
        "WI-LEASE-ARCHIVE",
        "lease",
        "archive",
        &["src/main.rs".into()],
    )
    .expect("start");
    set_work_item_intelligence(&path, "WI-LEASE-ARCHIVE", Vec::new(), Vec::new(), true)
        .expect("intelligence");
    set_work_item_concurrency_boundary(
        &path,
        "WI-LEASE-ARCHIVE",
        ConcurrencyBoundary {
            schema_version: 1,
            implementation_paths: vec!["src/main.rs".into()],
            generated_evidence_paths: vec![
                ".ai/evidence/WI-LEASE-ARCHIVE.verification.json".into(),
            ],
            verification_output_paths: vec!["target/lease-archive".into()],
            serialized_projection_paths: vec![".ai/work-items/active/WI-LEASE-ARCHIVE".into()],
            max_workers: 2,
            reason: "archive lease test".into(),
        },
    )
    .expect("boundary");
    let lease = acquire_parallel_slot(&path, "WI-LEASE-ARCHIVE").expect("lease");
    start_work_item(
        &path,
        "WI-SIBLING-LEASE",
        "sibling",
        "unrelated occupied slot",
        &["src/other.rs".into()],
    )
    .expect("start sibling");
    set_work_item_intelligence(&path, "WI-SIBLING-LEASE", Vec::new(), Vec::new(), true)
        .expect("sibling intelligence");
    set_work_item_concurrency_boundary(
        &path,
        "WI-SIBLING-LEASE",
        ConcurrencyBoundary {
            schema_version: 1,
            implementation_paths: vec!["src/other.rs".into()],
            generated_evidence_paths: vec![
                ".ai/evidence/WI-SIBLING-LEASE.verification.json".into(),
            ],
            verification_output_paths: vec!["target/sibling-lease".into()],
            serialized_projection_paths: vec![".ai/work-items/active/WI-SIBLING-LEASE".into()],
            max_workers: 2,
            reason: "sibling lease test".into(),
        },
    )
    .expect("sibling boundary");
    let sibling = acquire_parallel_slot(&path, "WI-SIBLING-LEASE").expect("sibling lease");
    prepare_for_verification(&path, "WI-LEASE-ARCHIVE");
    record_verification(
        &path,
        "WI-LEASE-ARCHIVE",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-LEASE-ARCHIVE").expect("finish");
    let error =
        archive_work_item(&path, "WI-LEASE-ARCHIVE").expect_err("active lease blocks archive");
    assert!(error.to_string().contains("parallel slot"));
    assert!(
        path.join(".ai/work-items/active/WI-LEASE-ARCHIVE.contract.json")
            .is_file()
    );
    let sibling_path = path.join(format!(
        ".git/.ai-cockpit/parallel-slots/v1/leases/slot-{}.json",
        sibling.slot_id
    ));
    let contract = path.join(".ai/work-items/active/WI-LEASE-ARCHIVE.contract.json");
    let before_archive = fs::read(&contract).expect("original contract");
    let sibling_bytes = fs::read(&sibling_path).expect("original sibling lease");
    let damaged = b"unreadable synthetic sibling lease";
    fs::write(&sibling_path, damaged).expect("damage the sibling row");
    release_parallel_slot(&path, "WI-LEASE-ARCHIVE", &lease.lease_id)
        .expect("the exact healthy lease can be released");
    let blocked = archive_work_item(&path, "WI-LEASE-ARCHIVE")
        .expect_err("unknown ownership does not prove absence of an active lease")
        .to_string();
    assert!(blocked.contains("parallel_slot_archive_ownership_unknown"));
    assert!(blocked.contains("restore verified original lease evidence"));
    assert!(!blocked.contains(&path.display().to_string()));
    assert_eq!(fs::read(&contract).unwrap(), before_archive);
    assert_eq!(fs::read(&sibling_path).unwrap(), damaged);
    fs::write(&sibling_path, &sibling_bytes).expect("restore exact original sibling lease");
    archive_work_item(&path, "WI-LEASE-ARCHIVE").expect("archive with known unrelated lease");
    assert_eq!(fs::read(sibling_path).unwrap(), sibling_bytes);
    fs::remove_dir_all(path).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn archive_rejects_dangling_implementation_approach_symlink() {
    use std::os::unix::fs::symlink;

    let path = repository();
    start_work_item(
        &path,
        "WI-APPROACH-SYMLINK",
        "approach",
        "archive",
        &[".ai/**".into()],
    )
    .expect("start");
    symlink(
        "missing-approach.json",
        path.join(".ai/work-items/active/WI-APPROACH-SYMLINK.approach.json"),
    )
    .expect("symlink");
    prepare_for_verification(&path, "WI-APPROACH-SYMLINK");
    record_verification(
        &path,
        "WI-APPROACH-SYMLINK",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-APPROACH-SYMLINK").expect("finish");
    let error = archive_work_item(&path, "WI-APPROACH-SYMLINK")
        .expect_err("dangling approach symlink must fail closed");
    assert!(error.to_string().contains("Implementation approach"));
    assert!(
        fs::symlink_metadata(path.join(".ai/work-items/active/WI-APPROACH-SYMLINK.approach.json"))
            .is_ok()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn verification_receipt_cannot_cross_work_items() {
    let path = repository();
    start_work_item(&path, "WI-A", "first", "verify", &[".ai/**".into()]).expect("start A");
    start_work_item(&path, "WI-B", "second", "verify", &[".ai/**".into()]).expect("start B");
    prepare_for_verification(&path, "WI-A");
    prepare_for_verification(&path, "WI-B");
    let error = record_verification(
        &path,
        "WI-B",
        &serde_json::json!({"passed": true, "workItemId": "WI-A", "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect_err("cross-work-item evidence must be rejected");
    assert!(error.to_string().contains("another work item"));
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn close_persists_a_structured_human_decision_and_recovery_condition() {
    let path = repository();
    start_work_item(
        &path,
        "WI-DECISION",
        "decision",
        "verify",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_without_finalization_plan(&path, "WI-DECISION");
    record_verification(
        &path,
        "WI-DECISION",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.1.0",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(path.join(".ai/evidence/WI-DECISION.verification.json")).expect("evidence"),
    )
    .expect("evidence JSON");
    assert_eq!(evidence["evidenceSchemaVersion"], 2);
    assert_eq!(
        evidence["repositoryId"],
        cockpit_repository::repository_id(&path).to_string()
    );
    finish_work_item(&path, "WI-DECISION").expect("finish");
    archive_work_item(&path, "WI-DECISION").expect("archive");
    close_work_item_with_structured_decision(
        &path,
        "WI-DECISION",
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "team-policy".into(),
            reason: "bounded change and fresh evidence".into(),
            evidence_refs: vec![".ai/evidence/WI-DECISION.verification.json".into()],
            policy_refs: vec!["team-policy-v1".into()],
            decided_at: "2026-08-21T19:00:00Z".into(),
            resume_condition: Some("rerun verification if the base changes".into()),
        },
    )
    .expect("structured close");
    let decision: serde_json::Value = serde_json::from_slice(
        &fs::read(path.join(".ai/decisions/WI-DECISION.close.json")).expect("decision"),
    )
    .expect("decision JSON");
    assert_eq!(
        decision["repositoryId"],
        cockpit_repository::repository_id(&path).to_string()
    );
    assert_eq!(decision["structuredDecision"]["actor"], "human:owner");
    assert_eq!(
        decision["structuredDecision"]["resumeCondition"],
        "rerun verification if the base changes"
    );
    assert_eq!(decision["finalReport"]["format"], "ai-cockpit.task-outcome");
    assert!(
        !decision["finalReport"]["sections"]["humanDecisions"]
            .as_array()
            .expect("human decision projections")
            .is_empty()
    );
    assert!(decision["finalReportDigest"].as_str().is_some());
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn close_accepts_immutable_archived_evidence_after_a_post_archive_commit() {
    let path = repository();
    start_work_item(
        &path,
        "WI-ARCHIVE-MERGE",
        "archive",
        "close",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_without_finalization_plan(&path, "WI-ARCHIVE-MERGE");
    record_verification(
        &path,
        "WI-ARCHIVE-MERGE",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.9",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-ARCHIVE-MERGE").expect("finish");
    archive_work_item(&path, "WI-ARCHIVE-MERGE").expect("archive");

    fs::write(
        path.join("post-archive-change.txt"),
        b"merged release change\n",
    )
    .expect("post-archive change");
    assert!(
        Command::new("git")
            .args(["add", "post-archive-change.txt"])
            .current_dir(&path)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "-m",
                "post-archive merge",
            ])
            .current_dir(&path)
            .status()
            .expect("git commit")
            .success()
    );

    close_work_item_with_structured_decision(
        &path,
        "WI-ARCHIVE-MERGE",
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "team-policy".into(),
            reason: "archive was reviewed before the merge commit".into(),
            evidence_refs: vec![".ai/evidence/WI-ARCHIVE-MERGE.verification.json".into()],
            policy_refs: Vec::new(),
            decided_at: "2026-08-22T06:00:00Z".into(),
            resume_condition: None,
        },
    )
    .expect("close after merge must use immutable archived evidence");
    assert!(
        path.join(".ai/decisions/WI-ARCHIVE-MERGE.close.json")
            .is_file()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn organization_policy_requires_a_bound_structured_decision_at_close() {
    let path = repository();
    fs::write(
        path.join(".ai/policy.json"),
        r#"{
          "schemaVersion": 1,
          "organization": {
            "policyId": "org-release-v1",
            "layer": "organization",
            "rules": [{
              "operation": "modify_source",
              "approvalMode": "single_authorized_human",
              "requiredEvidence": ["delegated:github"]
            }]
          }
        }"#,
    )
    .expect("policy");
    start_work_item_with_options(
        &path,
        "WI-POLICY",
        "policy",
        "verify",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["verification".into(), "delegated:github".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    prepare_without_finalization_plan(&path, "WI-POLICY");
    let raw = br#"{"run":999}"#;
    import_delegated_evidence(
        &path,
        "WI-POLICY",
        &DelegatedEvidence {
            provider: "github".into(),
            subject: "run:999".into(),
            origin: "https://github.com/example/repo/actions/runs/999".into(),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: "2026-08-21T19:00:00Z".into(),
            digest: cockpit_core::Digest::sha256_bytes(raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/github-run-999.json".into(),
        },
        raw,
        &RuntimeContext {
            runtime_version: "0.2.2".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime"),
        },
    )
    .expect("delegated evidence");
    record_verification(
        &path,
        "WI-POLICY",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.1",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(&path, "WI-POLICY").expect("finish");
    archive_work_item(&path, "WI-POLICY").expect("archive");

    let missing_binding = close_work_item_with_structured_decision(
        &path,
        "WI-POLICY",
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "team-policy".into(),
            reason: "fresh evidence".into(),
            evidence_refs: vec![".ai/evidence/WI-POLICY.verification.json".into()],
            policy_refs: Vec::new(),
            decided_at: "2026-08-21T19:00:00Z".into(),
            resume_condition: None,
        },
    )
    .expect_err("policy close must bind the policy reference");
    assert!(missing_binding.to_string().contains("policy"));

    close_work_item_with_structured_decision(
        &path,
        "WI-POLICY",
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "team-policy".into(),
            reason: "fresh evidence".into(),
            evidence_refs: vec![".ai/evidence/WI-POLICY.verification.json".into()],
            policy_refs: vec!["org-release-v1".into()],
            decided_at: "2026-08-21T19:00:00Z".into(),
            resume_condition: None,
        },
    )
    .expect("bound policy close");
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn preflight_exposes_policy_authority_and_evidence_gaps() {
    let path = repository();
    fs::write(
        path.join(".ai/policy.json"),
        r#"{
          "schemaVersion": 1,
          "organization": {
            "policyId": "org-production-v1",
            "layer": "organization",
            "rules": [{
              "operation": "modify_source",
              "approvalMode": "single_authorized_human",
              "requiredEvidence": ["hosted_ci"]
            }]
          }
        }"#,
    )
    .expect("policy");
    start_work_item(
        &path,
        "WI-PREFLIGHT-POLICY",
        "policy",
        "verify",
        &[".ai/**".into()],
    )
    .expect("start");
    let contract: cockpit_protocol::Contract = serde_json::from_slice(
        &fs::read(path.join(".ai/work-items/active/WI-PREFLIGHT-POLICY.contract.json"))
            .expect("contract"),
    )
    .expect("parse contract");
    let snapshot = GitRepository::discover(&path)
        .expect("git")
        .snapshot()
        .expect("snapshot");
    let decision = governance_decision_for_contract(&path, &contract, &snapshot).expect("decision");
    assert_eq!(decision.state, cockpit_core::DecisionState::Yellow);
    assert!(
        decision
            .unknowns
            .contains(&"human_authority_missing".into())
    );
    assert!(
        decision
            .unknowns
            .contains(&"policy_required_evidence_missing".into())
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn digest_only_retention_never_persists_command_output() {
    let path = repository();
    start_work_item(&path, "WI-DIGEST", "digest", "verify", &[".ai/**".into()]).expect("start");
    prepare_for_verification(&path, "WI-DIGEST");
    set_evidence_retention_policy(
        &path,
        "WI-DIGEST",
        EvidenceRetention {
            classification: DataClassification::Restricted,
            persistence: EvidencePersistence::DigestOnly,
            retention_days: Some(30),
            expires_at: None,
            disposal_action: "purge_after_expiry".into(),
        },
        &RuntimeContext {
            runtime_version: "0.2.2".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime"),
        },
    )
    .expect("retention policy");
    let evidence = record_verification(
        &path,
        "WI-DIGEST",
        &serde_json::json!({
            "passed": true,
            "nodesPlanned": 1,
            "output": "credential=do-not-persist"
        }),
        "0.2.2",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    assert_eq!(evidence["captureMode"], "digest_only");
    assert!(evidence.get("receipt").is_none());
    let bytes = fs::read_to_string(path.join(".ai/evidence/WI-DIGEST.verification.json"))
        .expect("stored evidence");
    assert!(!bytes.contains("do-not-persist"));
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn no_persistence_fails_closed_instead_of_claiming_completion() {
    let path = repository();
    start_work_item(
        &path,
        "WI-NOPERSIST",
        "no persist",
        "verify",
        &[".ai/**".into()],
    )
    .expect("start");
    prepare_for_verification(&path, "WI-NOPERSIST");
    set_evidence_retention_policy(
        &path,
        "WI-NOPERSIST",
        EvidenceRetention {
            classification: DataClassification::SecretProhibited,
            persistence: EvidencePersistence::NoPersistence,
            retention_days: Some(1),
            expires_at: None,
            disposal_action: "external_owner".into(),
        },
        &RuntimeContext {
            runtime_version: "0.2.2".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime"),
        },
    )
    .expect("retention policy");
    let error = record_verification(
        &path,
        "WI-NOPERSIST",
        &serde_json::json!({"passed": true}),
        "0.2.2",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect_err("completion evidence must not be silently discarded");
    assert!(error.to_string().contains("no_persistence"));
    assert!(
        !path
            .join(".ai/evidence/WI-NOPERSIST.verification.json")
            .exists()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn purge_plan_is_deterministic_and_never_deletes_evidence() {
    let path = repository();
    start_work_item(&path, "WI-EXPIRE", "expiry", "verify", &[".ai/**".into()]).expect("start");
    prepare_for_verification(&path, "WI-EXPIRE");
    set_evidence_retention_policy(
        &path,
        "WI-EXPIRE",
        EvidenceRetention {
            classification: DataClassification::Confidential,
            persistence: EvidencePersistence::DigestOnly,
            retention_days: None,
            expires_at: Some("0".into()),
            disposal_action: "purge_after_review".into(),
        },
        &RuntimeContext {
            runtime_version: "0.2.2".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime"),
        },
    )
    .expect("retention policy");
    record_verification(
        &path,
        "WI-EXPIRE",
        &serde_json::json!({"passed": true}),
        "0.2.2",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    let first = evidence_purge_plan(&path, 1_700_000_000).expect("purge plan");
    let second = evidence_purge_plan(&path, 1_700_000_000).expect("purge plan");
    assert_eq!(first, second);
    assert_eq!(
        first[0].disposition,
        cockpit_protocol::EvidenceDisposition::PurgePlanned
    );
    assert!(
        path.join(".ai/evidence/WI-EXPIRE.verification.json")
            .is_file()
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn audit_export_is_deterministic_and_marks_external_retention_boundary() {
    let path = repository();
    start_work_item(&path, "WI-AUDIT", "audit", "export", &[".ai/**".into()]).expect("start");
    prepare_for_verification(&path, "WI-AUDIT");
    record_verification(
        &path,
        "WI-AUDIT",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.2",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    let runtime = RuntimeContext {
        runtime_version: "0.2.2".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime"),
    };
    let first = export_audit_events(&path, &runtime).expect("audit export");
    let second = export_audit_events(&path, &runtime).expect("audit export");
    assert_eq!(first, second);
    assert!(first.external_retention_required);
    assert_eq!(first.events.len(), 1);
    assert_eq!(first.events[0].runtime_version, "0.2.2");
    assert_eq!(first.events[0].work_item_id.as_deref(), Some("WI-AUDIT"));
    assert!(first.events[0].event_id.starts_with("sha256:"));
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn audit_export_accepts_the_canonical_delegated_receipt_filename() {
    let path = repository();
    let id = "WI-AUDIT-DELEGATED";
    start_work_item(&path, id, "audit", "delegated evidence", &[".ai/**".into()]).expect("start");
    let raw = br#"{"provider":"github","run":789}"#;
    let runtime = RuntimeContext {
        runtime_version: "1.0.1".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"audit runtime"),
    };
    let receipt = import_delegated_evidence(
        &path,
        id,
        &DelegatedEvidence {
            provider: "github".into(),
            subject: "run:789".into(),
            origin: "https://github.com/example/repo/actions/runs/789".into(),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: "2026-10-07T00:00:00Z".into(),
            digest: Digest::sha256_bytes(raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/github-run-789.json".into(),
        },
        raw,
        &runtime,
    )
    .expect("import delegated evidence");
    let events = export_audit_events(&path, &runtime)
        .expect("canonical delegated filename must be accepted")
        .events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].work_item_id.as_deref(), Some(id));
    assert_eq!(events[0].event_type, "external_evidence_bound");
    assert_eq!(receipt.work_item_id, id);
    let external = path.join(".ai/evidence/external");
    let original = fs::read_dir(&external)
        .expect("external entries")
        .map(|entry| entry.expect("entry").path())
        .find(|entry| entry.to_string_lossy().ends_with(".delegated.json"))
        .expect("delegated receipt file");
    let mismatched = external.join(format!("{id}.{}.delegated.json", "0".repeat(64)));
    fs::rename(&original, &mismatched).expect("change only receipt filename digest");
    let error = export_audit_events(&path, &runtime)
        .expect_err("filename digest must match parsed delegated evidence");
    assert!(
        error
            .to_string()
            .contains("delegated receipt identity or digest mismatch"),
        "{error}"
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn delegated_evidence_import_binds_raw_digest_and_work_item() {
    let path = repository();
    start_work_item(
        &path,
        "WI-EXTERNAL",
        "external",
        "bind evidence",
        &[".ai/**".into()],
    )
    .expect("start");
    let raw = br#"{"provider":"github","run":123}"#;
    let evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: "run:123".into(),
        origin: "https://github.com/example/repo/actions/runs/123".into(),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: "2026-08-21T19:00:00Z".into(),
        digest: cockpit_core::Digest::sha256_bytes(raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/github-run-123.json".into(),
    };
    let runtime = RuntimeContext {
        runtime_version: "0.2.2".into(),
        protocol_version: 1,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"runtime"),
    };
    let receipt =
        import_delegated_evidence(&path, "WI-EXTERNAL", &evidence, raw, &runtime).expect("import");
    assert_eq!(
        receipt.repository_id,
        cockpit_repository::repository_id(&path).to_string()
    );
    assert_eq!(receipt.work_item_id, "WI-EXTERNAL");
    assert!(
        path.join(".ai/evidence/external/github-run-123.json")
            .is_file()
    );
    assert_eq!(
        fs::read_dir(path.join(".ai/evidence/external"))
            .expect("external evidence")
            .count(),
        2,
        "raw evidence and its binding receipt are both archived"
    );

    let mismatch = DelegatedEvidence {
        digest: cockpit_core::Digest::sha256_bytes(b"different"),
        ..evidence.clone()
    };
    let error = import_delegated_evidence(&path, "WI-EXTERNAL", &mismatch, raw, &runtime)
        .expect_err("digest mismatch must fail closed");
    assert!(error.to_string().contains("digest"));

    let unsafe_ref = DelegatedEvidence {
        raw_evidence_ref: ".ai/evidence/external/../escape.json".into(),
        ..evidence
    };
    let error = import_delegated_evidence(&path, "WI-EXTERNAL", &unsafe_ref, raw, &runtime)
        .expect_err("path escape must fail closed");
    assert!(error.to_string().contains("external"));
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn valid_delegated_evidence_satisfies_a_provider_specific_contract_requirement() {
    let path = repository();
    start_work_item_with_options(
        &path,
        "WI-DELEGATED-REQUIRED",
        "external",
        "require provider evidence",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["delegated:github".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let raw = br#"{"run":456}"#;
    import_delegated_evidence(
        &path,
        "WI-DELEGATED-REQUIRED",
        &DelegatedEvidence {
            provider: "github".into(),
            subject: "run:456".into(),
            origin: "https://github.com/example/repo/actions/runs/456".into(),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: "2026-08-21T19:00:00Z".into(),
            digest: cockpit_core::Digest::sha256_bytes(raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/github-run-456.json".into(),
        },
        raw,
        &RuntimeContext {
            runtime_version: "0.2.2".into(),
            protocol_version: 1,
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"runtime"),
        },
    )
    .expect("import");
    let contract: cockpit_protocol::Contract = serde_json::from_slice(
        &fs::read(path.join(".ai/work-items/active/WI-DELEGATED-REQUIRED.contract.json"))
            .expect("contract"),
    )
    .expect("parse contract");
    let snapshot = GitRepository::discover(&path)
        .expect("git")
        .snapshot()
        .expect("snapshot");
    assert_eq!(
        evidence_state_for_contract(&path, &contract, &snapshot).expect("evidence state"),
        cockpit_core::EvidenceState::Complete
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn verification_and_delegated_requirements_are_both_evaluated() {
    let path = repository();
    let work_item_id = "WI-MULTI-EVIDENCE";
    start_work_item_with_options(
        &path,
        work_item_id,
        "evaluate all evidence requirements",
        "do not let one satisfied class hide another missing class",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["verification".into(), "delegated:github".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    prepare_for_verification(&path, work_item_id);
    record_verification(
        &path,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.2",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    let contract: cockpit_protocol::Contract = serde_json::from_slice(
        &fs::read(
            path.join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
        )
        .expect("contract"),
    )
    .expect("contract JSON");
    let snapshot = GitRepository::discover(&path)
        .expect("git")
        .snapshot()
        .expect("snapshot");
    assert_eq!(
        evidence_state_for_contract(&path, &contract, &snapshot).expect("evidence state"),
        cockpit_core::EvidenceState::Missing,
        "the missing delegated class must remain visible after verification passes"
    );

    let raw = br#"{"run":789}"#;
    import_delegated_evidence(
        &path,
        work_item_id,
        &DelegatedEvidence {
            provider: "github".into(),
            subject: "run:789".into(),
            origin: "https://github.com/example/repo/actions/runs/789".into(),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: "2026-08-21T19:00:00Z".into(),
            digest: cockpit_core::Digest::sha256_bytes(raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/github-run-789.json".into(),
        },
        raw,
        &RuntimeContext {
            runtime_version: "0.2.2".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime"),
        },
    )
    .expect("delegated evidence");
    let snapshot = GitRepository::discover(&path)
        .expect("git")
        .snapshot()
        .expect("snapshot");
    assert_eq!(
        evidence_state_for_contract(&path, &contract, &snapshot).expect("evidence state"),
        cockpit_core::EvidenceState::Complete
    );
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn resource_bound_scope_change_requires_fresh_review_in_an_isolated_repository() {
    let path = repository();
    let id = "WI-SYNTHETIC-RESOURCE-REVIEW";
    start_work_item_with_options(
        &path,
        id,
        "resource review",
        "bind approval to the current resource context",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "fresh review binds changed scope and existing resource".into(),
            ],
            ..Default::default()
        },
    )
    .expect("start isolated work item");
    let contract_path = path.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary_path = path.join(format!(".ai/work-items/active/{id}.summary.json"));
    let context = ResourceFinalizationContext {
        branch: "fixture-resource".into(),
        worktree: fs::canonicalize(&path).unwrap().display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    plan_resource_finalization(&path, id, &context).expect("bind current resource");
    preflight_work_item(&path, &contract_path).expect("initial preflight");
    checkpoint_work_item(&path, id).expect("checkpoint");
    let review = || {
        let summary: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        record_work_item_governance_controls(&path, id, &serde_json::json!({"decisionEvidence": {
            "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
            "workItemId": id, "repositoryId": cockpit_repository::repository_id(&path),
            "contractDigest": cockpit_protocol::digest_json(&serde_json::from_slice::<serde_json::Value>(&fs::read(&contract_path).unwrap()).unwrap()).unwrap(),
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "agent:isolated-fixture",
            "reason": "synthetic fixture approval; no real user authority"
        }})).expect("record exact synthetic review");
    };
    review();
    let initial = preflight_work_item(&path, &contract_path).expect("reviewed initial preflight");
    assert_eq!(initial.review_state.as_deref(), Some("ready"));
    let before_digest = cockpit_protocol::digest_json(
        &serde_json::from_slice::<serde_json::Value>(&fs::read(&contract_path).unwrap()).unwrap(),
    )
    .unwrap();
    let before_summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    amend_work_item_contract(
        &path,
        id,
        &serde_json::json!({"scopeAppend": ["src/extra.rs"]}),
        "synthetic scope amendment requires a fresh review",
    )
    .expect("amend resource-bound scope");
    let after_digest = cockpit_protocol::digest_json(
        &serde_json::from_slice::<serde_json::Value>(&fs::read(&contract_path).unwrap()).unwrap(),
    )
    .unwrap();
    assert_ne!(
        before_digest, after_digest,
        "scope amendment changes the Contract while retaining the resource"
    );
    let decision =
        preflight_work_item(&path, &contract_path).expect("amended resource-bound preflight");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    assert!(decision.human_decision_request.is_some());
    let stale: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(
        stale["decisionEvidence"], before_summary["decisionEvidence"],
        "old review remains historical, not rewritten"
    );
    assert_eq!(
        stale["decisionEvidence"]["contractDigest"],
        before_digest.to_string()
    );
    assert_ne!(
        stale["decisionEvidence"]["contractDigest"],
        after_digest.to_string()
    );
    let runtime = RuntimeContext {
        runtime_version: "fixture".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"fixture"),
    };
    let snapshot = GitRepository::discover(&path).unwrap().snapshot().unwrap();
    let error =
        cockpit_repository::require_verification_preconditions(&path, id, &runtime, &snapshot)
            .expect_err("stale owner review must not authorize verification");
    assert!(
        error.to_string().contains("admission=NeedsHumanDecision"),
        "{error}"
    );
    review();
    let fresh = preflight_work_item(&path, &contract_path).expect("fresh review preflight");
    assert_eq!(
        fresh.review_state.as_deref(),
        Some("human_decision_recorded")
    );
    let reviewed: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(
        reviewed["decisionEvidence"]["contractDigest"],
        after_digest.to_string()
    );
    assert_ne!(
        reviewed["decisionEvidence"],
        before_summary["decisionEvidence"]
    );
    cockpit_repository::require_verification_preconditions(&path, id, &runtime, &snapshot)
        .expect("fresh exact review admits verification");
    let frozen_contract = fs::read(&contract_path).unwrap();
    let mut foreign = context.clone();
    foreign.pull_request = "https://github.com/example/other/pull/2".into();
    let error = plan_resource_finalization(&path, id, &foreign)
        .expect_err("different bound resource cannot replace the reviewed context");
    assert!(error.to_string().contains("already bound"), "{error}");
    assert_eq!(fs::read(&contract_path).unwrap(), frozen_contract);
    fs::remove_dir_all(path).expect("cleanup");
}

#[test]
fn legacy_unjournaled_ordinary_archive_preserves_fragment_for_evidence_review() {
    let path = repository();
    let id = "WI-ARCHIVE-INTERRUPTION";
    finish_ordinary_for_discovery_fixture(&path, id);
    let active = path.join(format!(".ai/work-items/active/{id}.contract.json"));
    let archived = path.join(format!(".ai/work-items/archive/{id}.contract.json"));
    let original = fs::read(&active).expect("capture original Contract");
    fs::create_dir_all(archived.parent().unwrap()).expect("archive directory");
    fs::rename(&active, &archived).expect("persist first unnormalized archive move");
    let root = &path;
    let summary = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let original_summary = fs::read(&summary).expect("original Summary");
    for _ in 0..2 {
        let error = archive_work_item(&path, id)
            .expect_err("unbound split cannot become a completed archive");
        let diagnostic = error.to_string();
        assert!(
            diagnostic.contains("archive_unjournaled_fragment_preserved"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains("git --no-optional-locks status --short"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains(&format!(".ai/work-items/archive/{id}.contract.json")),
            "{diagnostic}"
        );
        assert_eq!(fs::read(&archived).expect("retained Contract"), original);
        assert_eq!(
            fs::read(&summary).expect("retained Summary"),
            original_summary
        );
        assert!(
            !active.exists(),
            "must not overwrite or fabricate the old active Contract"
        );
        assert!(
            !root
                .join(format!(".ai/work-items/archive/{id}.archive.json"))
                .exists()
        );
        assert!(
            !root
                .join(format!(".ai/decisions/{id}.retirement.json"))
                .exists()
        );
    }
}
