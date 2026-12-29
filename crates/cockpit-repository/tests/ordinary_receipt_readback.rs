//! In-memory observations only. No fixture is admitted or persisted.
#[path = "../src/verification_use_case/ordinary_execution_outcome_rule.rs"]
mod core_rule;
#[path = "../src/lifecycle_lock_guard/verification_recording_resume_rule.rs"]
mod resume;
#[path = "../src/verification_use_case/ordinary_route_metadata_rule.rs"]
mod route;

use cockpit_core::Digest;
use cockpit_protocol::{EvidenceAssurance, VerificationStage, VerificationTier};
use cockpit_verification::{
    ObservedCommandResult, VerificationCostConfidence, VerificationPlanReceipt, VerificationReceipt,
};
use core_rule::ordinary_receipt_core_exact;
use resume::{RecordingResume, decide_recording_resume};
use route::{
    ordinary_base_context_exact, ordinary_local_route_context_exact,
    ordinary_receipt_route_metadata_exact,
};
use serde_json::json;

// Only the private recording identity's two equality fields are mirrored.
// The included production decision and its original unit test both use this pair.
#[derive(Clone, PartialEq, Eq)]
struct OriginalVerificationRecording {
    attempt_id: Digest,
    receipt_digest: Digest,
}

fn receipt() -> VerificationReceipt {
    let digest = Digest::sha256_bytes(b"fixture").to_string();
    let mut receipt: VerificationReceipt = serde_json::from_value(json!({
        "workItemId":"WI-READ", "repositoryId":digest, "runtimeVersion":"fixture", "runtimeDigest":Digest::sha256_bytes(b"runtime fixture").to_string(),
        "timeoutSeconds":60,
        "results":[{"nodeId":"check","passed":false,"reused":false,"protected":false,
            "action":"execute","state":"unknown","reason":"fixture","outputTruncated":false,
            "timedOut":false,"satisfiedBy":"execution"}],
        "executionRecords":[{"nodeId":"check","commandDigest":digest,"spawned":false,
            "passed":false,"stdout":"","stderr":"","stdoutTruncated":false,
            "stderrTruncated":false,"timedOut":false,"elapsedMs":0}],
        "receiptCandidates":[], "nodesPlanned":1,"nodesExecuted":0,"nodesReused":0,
        "rerunStale":0,"rerunUnknown":1,"protectedNodesExecuted":0,"protectedNodesSkipped":0,
        "planningElapsedMs":0,"executionElapsedMs":0,"processesSpawned":0,
        "processSpawnFailures":1,"gitCalls":0,"filesRead":0,"filesHashed":0,"elapsedMs":0,"passed":false
    })).unwrap();
    receipt.plan_receipt = Some(
        VerificationPlanReceipt::new(
            VerificationStage::Task,
            VerificationTier::T0,
            VerificationTier::T0,
            EvidenceAssurance::SelfDeclared,
            vec![],
            vec![],
        )
        .unwrap(),
    );
    receipt
}

fn same_core(a: &VerificationReceipt, b: &VerificationReceipt) -> bool {
    ordinary_receipt_core_exact!(a, b, PartialEq::eq)
}

#[test]
fn readback_never_promotes_missing_failed_or_unknown_results() {
    for result in [
        None,
        Some(ObservedCommandResult::Failed),
        Some(ObservedCommandResult::Unknown),
    ] {
        let mut original = receipt();
        original.execution_records[0].command_result = result;
        let bytes = serde_json::to_vec(&original).unwrap();
        let mut read: VerificationReceipt = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(original, read);
        assert!(same_core(&original, &read));
        assert!(!read.passed && !read.results[0].passed && !read.execution_records[0].passed);
        read.execution_records[0].command_result = Some(ObservedCommandResult::Succeeded);
        assert!(!same_core(&original, &read));
    }
}

#[test]
fn each_core_observation_matters_independently() {
    let original = receipt();
    let mut value = serde_json::to_value(&original).unwrap();
    let digest = Digest::sha256_bytes(b"untrusted fixture only").to_string();
    let candidate = json!({
        "schemaVersion":2,"receiptId":digest,"nodeId":"check","passed":false,
        "context":{"contentDigest":digest,"diff":{"baseCommit":"a","headCommit":"b","changedPathsDigest":digest},
            "environmentDigest":digest,"commandDigest":digest,"scopeDigest":digest,"governanceDigest":digest,
            "toolchainDigest":digest,"policyDigest":digest,"profileDigest":digest,"stage":"task","runner":"local"},
        "outputDigest":digest,"createdAtEpochSeconds":1,"expiresAtEpochSeconds":2
    });
    for (field, change) in [
        ("results", json!([])),
        ("executionRecords", json!([])),
        ("receiptCandidates", json!([candidate])),
        ("nodesPlanned", json!(2)),
        ("nodesExecuted", json!(1)),
        ("nodesReused", json!(1)),
        ("rerunStale", json!(1)),
        ("rerunUnknown", json!(0)),
        ("protectedNodesExecuted", json!(1)),
        ("protectedNodesSkipped", json!(1)),
        ("processesSpawned", json!(1)),
        ("processSpawnFailures", json!(0)),
        ("timeoutSeconds", json!(null)),
        ("passed", json!(true)),
    ] {
        let previous = std::mem::replace(&mut value[field], change);
        let changed: VerificationReceipt = serde_json::from_value(value.clone()).unwrap();
        assert!(!same_core(&original, &changed), "{field}");
        value[field] = previous;
    }
    assert_eq!(
        serde_json::from_value::<VerificationReceipt>(value).unwrap(),
        original
    );
}

#[test]
fn route_requires_exact_metadata_but_allows_an_omitted_work_item() {
    let expected = receipt();
    for mask in 0..16 {
        for absent in [false, true] {
            for wi in [None, Some("WI-READ"), Some("WI-OTHER")] {
                let mut actual = expected.clone();
                let different = (!absent).then(|| "different".to_owned());
                if mask & 1 != 0 {
                    if absent {
                        actual.plan_receipt = None;
                    } else {
                        actual.plan_receipt.as_mut().unwrap().timeout_seconds = Some(1);
                    }
                }
                if mask & 2 != 0 {
                    actual.repository_id = different.clone();
                }
                if mask & 4 != 0 {
                    actual.runtime_version = different.clone();
                }
                if mask & 8 != 0 {
                    actual.runtime_digest = different;
                }
                actual.work_item_id = wi.map(str::to_owned);
                assert!(same_core(&expected, &actual));
                let matches = ordinary_receipt_route_metadata_exact!(
                    &actual.plan_receipt.as_ref(),
                    &actual.repository_id.as_deref(),
                    &actual.runtime_version.as_deref(),
                    &actual.runtime_digest.as_deref(),
                    &actual.work_item_id.as_deref(),
                    expected.plan_receipt.as_ref().unwrap(),
                    expected.repository_id.as_deref().unwrap(),
                    "fixture",
                    expected.runtime_digest.as_deref().unwrap(),
                    "WI-READ",
                    PartialEq::eq
                );
                assert_eq!(
                    matches,
                    mask == 0 && wi != Some("WI-OTHER"),
                    "{mask} {absent} {wi:?}"
                );
            }
        }
    }
}

#[test]
fn stale_cost_observation_remains_unknown_even_when_core_matches() {
    let expected = receipt();
    let mut actual = expected.clone();
    let mut cached = actual.cost_observation();
    actual.validate_cost_observation(&cached).unwrap();
    cached.nodes_planned += 1;
    assert!(actual.validate_cost_observation(&cached).is_err());
    actual.cost_observation = Some(cached);
    let observed = actual.cost_observation();
    assert_eq!(observed.confidence, VerificationCostConfidence::Unknown);
    assert!(
        observed
            .unknowns
            .iter()
            .any(|s| s == "cost_observation_invalid")
    );
    assert!(same_core(&expected, &actual));
    assert!(!actual.passed);
}

#[test]
fn local_context_requires_current_stage_runner_and_runtime_with_optional_base() {
    struct Context {
        stage: &'static str,
        runner: &'static str,
        runtime_digest: &'static str,
        base_commit: Option<&'static str>,
    }
    for mask in 0..8 {
        for base_commit in [None, Some("base"), Some("other")] {
            let request = Context {
                stage: if mask & 1 == 0 { "task" } else { "merge" },
                runner: if mask & 2 == 0 { "local" } else { "other" },
                runtime_digest: if mask & 4 == 0 { "runtime" } else { "changed" },
                base_commit,
            };
            assert_eq!(
                ordinary_local_route_context_exact!(
                    request,
                    &"task",
                    &"local",
                    &"runtime",
                    PartialEq::eq
                ),
                mask == 0
            );
            for base in [None, Some("base")] {
                assert_eq!(
                    ordinary_base_context_exact!(request, &base, PartialEq::eq),
                    base.is_none() || base == base_commit
                );
            }
        }
    }
}

#[test]
fn read_only_resume_classification_requires_both_identities() {
    let requested = OriginalVerificationRecording {
        attempt_id: Digest::sha256_bytes(b"attempt"),
        receipt_digest: Digest::sha256_bytes(&serde_json::to_vec(&receipt()).unwrap()),
    };
    for mask in 0..4 {
        let mut item = requested.clone();
        if mask & 1 != 0 {
            item.attempt_id = Digest::sha256_bytes(b"other attempt");
        }
        if mask & 2 != 0 {
            item.receipt_digest = Digest::sha256_bytes(b"other receipt");
        }
        for stored in [None, Some(&item)] {
            for selected in [false, true] {
                let route = decide_recording_resume!(stored => &requested,selected);
                let expected = if mask != 0 || stored.is_none() {
                    RecordingResume::Refuse
                } else if selected {
                    RecordingResume::ReleaseSelected
                } else {
                    RecordingResume::RestoreSameGeneration
                };
                assert!(route == expected, "{mask} {selected}");
            }
        }
    }
}
