use super::*;
use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{ENVIRONMENT_DRIFT_CAPABILITY, RuntimeCapabilityBinding};
use serde_json::json;

fn runtime() -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "fixture-runtime".into(),
        runtime_digest: Digest::sha256_bytes(b"composition invocation runtime"),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

fn local_store() -> (tempfile::TempDir, CoordinationStore) {
    let repo = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(["init", "--quiet"])
            .status()
            .unwrap()
            .success()
    );
    let git = GitRepository::discover(repo.path()).unwrap();
    let store = CoordinationStore::open_read_only(&git, runtime()).unwrap();
    (repo, store)
}

fn refusal() -> CompositionAttempt {
    serde_json::from_value(json!({
        "schemaVersion": 3, "attemptId": "synthetic-composition-refusal",
        "binding": {
            "schemaVersion": 1, "repositoryId": Digest::sha256_bytes(b"fixture repository"),
            "bindingId": "fixture", "targetBranch": "main", "targetSha": "0".repeat(40),
            "participantWorkItems": ["WI-001-fixture"], "participantHeads": ["0".repeat(40)],
            "contractDigests": [Digest::sha256_bytes(b"fixture Contract")],
            "verifier": runtime(),
        },
        "identity": cockpit_verification::composition::CompositionIdentity::default(),
        "preconditions": [], "isolatedWorktree": "", "textConflicts": [],
        "executionRecords": [], "processesSpawned": 0,
        "reuseDecision": {"kind":"execute","reason":"not reusable"},
        "passed": false, "failure": "unsafe_deferred_cleanup_retry:unconfirmed original worktree",
        "executionOutcome": "failed", "executionEvidenceComplete": true,
        "cleanupDisposition": "cleaned", "cleanup":{"attempted":false,"removed":true,"error":null},
    }))
    .unwrap()
}

#[test]
fn known_composition_refusal_is_typed_and_preserves_the_exact_attempt() {
    let (_repo, store) = local_store();
    let attempt = refusal();
    let response = composition_mutation_response(&store, &attempt, "WI-001-fixture").unwrap();
    assert_eq!(response["result"], serde_json::to_value(&attempt).unwrap());
    assert_eq!(
        response["invocationStatus"]["state"],
        "blocked_before_execution"
    );
    assert_eq!(
        response["invocationStatus"]["reason"],
        "unsafe_deferred_cleanup_retry"
    );
    assert_eq!(
        response["invocationStatus"]["attemptId"],
        attempt.attempt_id
    );
    assert_eq!(response["invocationStatus"]["automaticRetry"], false);
    assert_eq!(response["invocationStatus"]["workItemId"], "WI-001-fixture");
    assert_eq!(
        response["invocationStatus"]["outcomeMcpTool"],
        "work_item_outcome"
    );
    assert!(composition_invocation_refused(&response));
    assert_eq!(
        response["invocationStatus"]["nextAction"],
        "inspect_work_item_outcome"
    );
}

#[test]
fn ordinary_plan_diagnostics_keep_their_published_refusal_reasons() {
    let (_repo, store) = local_store();
    for reason in ["required_checks_empty", "invalid_composition_command_graph"] {
        let mut attempt = refusal();
        attempt.failure = Some(reason.into());
        let response = composition_mutation_response(&store, &attempt, "WI-001-fixture").unwrap();
        let status = &response["invocationStatus"];
        assert_eq!(status["state"], "blocked_before_execution");
        assert_eq!(status["reason"], reason);
        assert_eq!(status["attemptId"], attempt.attempt_id);
        assert_eq!(status["automaticRetry"], false);
    }
}

fn verified_execution_with_cleanup() -> CompositionAttempt {
    use cockpit_verification::{CompositionExecutionOutcome, CompositionExecutionRecord};
    let mut attempt = refusal();
    attempt.isolated_worktree = "synthetic-managed-isolated-worktree".into();
    attempt.owner_pid = Some(22);
    attempt.execution_outcome = CompositionExecutionOutcome::Passed;
    attempt.execution_records = vec![CompositionExecutionRecord {
        node_id: "check".into(),
        program: "synthetic-verifier".into(),
        args: Vec::new(),
        identity_digest: Digest::sha256_bytes(b"fixture check identity"),
        spawned: false,
        reused: true,
        passed: true,
        exit_code: Some(0),
        termination_signal: None,
        stdout: String::new(),
        stderr: String::new(),
        output_digest: Digest::sha256_bytes(b"fixture output"),
        timed_out: false,
        predecessor_attempt_id: Some("synthetic-predecessor".into()),
    }];
    let digest = Digest::sha256_bytes(b"fixture composition effects");
    let process = |id| {
        json!({
            "processId": id, "startTimeTicks": 1, "processGroupId": id, "sessionId": id,
        })
    };
    attempt.supervisor_receipt = Some(serde_json::from_value(json!({
        "schemaVersion":1, "backend":"linux_subreaper","attemptId":attempt.attempt_id,
        "runNonce":"fixture","generation":1,"owner":process(11), "supervisor":process(22),
        "linuxBootId":"synthetic-boot","environmentDigest":digest,
        "runtimeVersion":attempt.binding.verifier.runtime_version,
        "runtimeDigest":attempt.binding.verifier.runtime_digest,
        "repositoryId":attempt.binding.repository_id,"targetSha":attempt.binding.target_sha,
        "snapshotDigest":digest,"commandPlanDigest":attempt.identity.command_digest,
        "inputEnvironmentDigest":digest,"executionRecordsDigest":cockpit_verification::execution_records_digest(&attempt.execution_records),
        "descendantsReapedToEchild":true
    })).unwrap());
    attempt
}

#[test]
fn verified_execution_and_cleanup_are_distinct_and_reused_zero_spawn_is_not_refused() {
    use cockpit_verification::CompositionCleanupDisposition;
    use cockpit_verification::composition::CompositionCleanup;
    let (_repo, store) = local_store();
    let mut attempt = verified_execution_with_cleanup();
    attempt.cleanup_disposition = CompositionCleanupDisposition::Deferred;
    attempt.cleanup = Some(CompositionCleanup {
        attempted: true,
        removed: false,
        error: Some("synthetic cleanup could not run".into()),
    });
    attempt.failure = Some("composition_cleanup_deferred".into());
    assert!(attempt.has_verified_execution_success());
    let response = composition_mutation_response(&store, &attempt, "WI-001-fixture").unwrap();
    assert_eq!(
        response["invocationStatus"]["state"],
        "execution_passed_cleanup_pending"
    );
    assert_eq!(response["invocationStatus"]["automaticRetry"], false);
    assert_eq!(response["result"]["cleanupDisposition"], "deferred");
    assert_eq!(response["result"]["passed"], false);
    assert!(!composition_invocation_refused(&response));

    attempt.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
    attempt.cleanup = Some(CompositionCleanup {
        attempted: true,
        removed: true,
        error: None,
    });
    attempt.passed = true;
    attempt.failure = None;
    assert!(attempt.is_coherent_successful_terminal());
    let response = composition_mutation_response(&store, &attempt, "WI-001-fixture").unwrap();
    assert_eq!(response["result"]["processesSpawned"], 0);
    assert_eq!(response["invocationStatus"]["state"], "passed");
    assert!(!composition_invocation_refused(&response));
}

#[test]
fn zero_spawn_unknown_and_other_failures_are_not_a_known_pre_execution_refusal() {
    use cockpit_verification::CompositionExecutionOutcome;
    let (_repo, store) = local_store();
    let mut attempt = refusal();
    attempt.execution_outcome = CompositionExecutionOutcome::Unknown;
    attempt.execution_evidence_complete = false;
    let response = composition_mutation_response(&store, &attempt, "WI-001-fixture").unwrap();
    assert_eq!(response["invocationStatus"]["state"], "execution_unknown");
    assert_eq!(response["invocationStatus"]["automaticRetry"], false);
    assert!(!composition_invocation_refused(&response));
    attempt.execution_outcome = CompositionExecutionOutcome::Failed;
    attempt.execution_evidence_complete = true;
    attempt.failure = Some("worktree_add_failed: synthetic cleanup boundary".into());
    let response = composition_mutation_response(&store, &attempt, "WI-001-fixture").unwrap();
    assert_eq!(response["invocationStatus"]["state"], "execution_failed");
    assert!(!composition_invocation_refused(&response));
}
