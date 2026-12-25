#[cfg(unix)]
#[path = "support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

#[cfg(unix)]
#[path = "support/native_fixture.rs"]
mod native_fixture;

use std::collections::BTreeMap;

use cockpit_release::{
    acceptance::{
        AcceptancePath, AcceptanceScope, ArtifactIdentity, EvidenceReference, IsolationRootPolicy,
        PhaseBoundaries, PhaseResult, PhaseStatus, ReleaseIdentity, ReleasePhase, RuntimeIdentity,
        SourceIdentity,
    },
    recovery::{
        BlockReason, FailureKind, PhaseAction, PhaseFailure, RecoveryPlan, RetryStrategy,
        ReuseDecision, evaluate_reuse,
    },
    resume::{PhaseReceiptStore, plan_for_phase},
};

fn identity(seed: &str) -> ReleaseIdentity {
    let mut assets = BTreeMap::new();
    assets.insert(
        format!("ai-cockpit-{seed}-x86_64.tar.gz"),
        format!("sha256:{seed:0<64}"),
    );
    ReleaseIdentity {
        source: SourceIdentity {
            repository: "sha256:repository".into(),
            commit: format!("{seed:0<40}"),
            cargo_lock_digest: format!("sha256:{seed:0<64}"),
        },
        candidate: ArtifactIdentity {
            version: format!("0.2.{seed}"),
            tag: format!("v0.2.{seed}"),
            manifest_digest: format!("sha256:{seed:0<64}"),
            assets,
        },
        previous: Some(ArtifactIdentity {
            version: "0.2.90".into(),
            tag: "v0.2.90".into(),
            manifest_digest: "sha256:previous".into(),
            assets: BTreeMap::new(),
        }),
        runtime: RuntimeIdentity {
            version: "0.2.87".into(),
            digest: "sha256:runtime".into(),
        },
        target: "x86_64-unknown-linux-gnu".into(),
        isolation: IsolationRootPolicy {
            home: "/tmp/acceptance/home".into(),
            xdg_config_home: "/tmp/acceptance/xdg".into(),
            tmp: "/tmp/acceptance/tmp".into(),
            cargo_home: "/tmp/acceptance/cargo".into(),
        },
    }
}

fn boundaries() -> PhaseBoundaries {
    PhaseBoundaries {
        started_at: "2026-09-11T00:00:00Z".into(),
        finished_at: Some("2026-09-11T00:00:01Z".into()),
        elapsed_ms: Some(1_000),
    }
}

fn evidence(phase: ReleasePhase) -> EvidenceReference {
    EvidenceReference {
        id: format!("receipt-{}", phase.as_str()),
        path: format!(".ai/release/{}.json", phase.as_str()),
        digest: format!("sha256:{}", phase.as_str()),
    }
}

fn succeeded(identity: ReleaseIdentity, phase: ReleasePhase) -> PhaseResult {
    PhaseResult::succeeded(phase, identity, 1, boundaries(), evidence(phase))
}

#[test]
fn all_release_phases_are_explicit_and_ordered() {
    assert_eq!(
        ReleasePhase::all(),
        &[
            ReleasePhase::Prepare,
            ReleasePhase::SourceVerificationBuild,
            ReleasePhase::CandidateAcceptance,
            ReleasePhase::Publish,
            ReleasePhase::PublicAcceptance,
            ReleasePhase::Close,
        ]
    );
    assert_eq!(
        ReleasePhase::Close.prerequisite(),
        Some(ReleasePhase::PublicAcceptance)
    );
    assert_eq!(
        ReleasePhase::CandidateAcceptance.parallel_acceptance_paths(),
        &[
            AcceptancePath::CandidateFreshInstall,
            AcceptancePath::CandidateNMinusOneUpgrade,
        ]
    );
    assert_eq!(
        ReleasePhase::PublicAcceptance.parallel_acceptance_paths(),
        &[
            AcceptancePath::PublicFreshInstall,
            AcceptancePath::PublicNMinusOneUpgrade,
            AcceptancePath::PublicVersionConsistency,
        ]
    );
    assert!(
        AcceptancePath::all()
            .iter()
            .all(|path| path.phase() != ReleasePhase::Close)
    );
}

#[test]
fn identity_digest_is_deterministic_and_changes_with_inputs() {
    let first = identity("91");
    let second = identity("92");
    let mut relocated = first.clone();
    relocated.isolation.home = "/runner/work/relocated/home".into();
    relocated.isolation.xdg_config_home = "/runner/work/relocated/xdg".into();
    relocated.isolation.tmp = "/runner/work/relocated/tmp".into();
    relocated.isolation.cargo_home = "/runner/work/relocated/cargo".into();
    assert_eq!(first.digest(), first.digest());
    assert_eq!(first.digest(), relocated.digest());
    assert_ne!(first.digest(), second.digest());
    assert!(first.digest().starts_with("sha256:"));
}

#[test]
fn an_unchanged_six_phase_run_reuses_every_result() {
    let expected = identity("91");
    let results = ReleasePhase::all()
        .iter()
        .copied()
        .map(|phase| succeeded(expected.clone(), phase))
        .collect::<Vec<_>>();

    let plan = RecoveryPlan::from_results(&expected, &results).unwrap();

    assert!(plan.first_execution().is_none());
    assert!(
        plan.actions
            .iter()
            .all(|action| matches!(action, PhaseAction::Reuse { .. }))
    );
}

#[test]
fn candidate_timeout_retries_only_candidate_and_blocks_dependents() {
    let expected = identity("91");
    let mut results = ReleasePhase::all()
        .iter()
        .copied()
        .take(2)
        .map(|phase| succeeded(expected.clone(), phase))
        .collect::<Vec<_>>();
    results.push(PhaseResult::failed(
        ReleasePhase::CandidateAcceptance,
        expected.clone(),
        1,
        boundaries(),
        PhaseFailure::new(
            FailureKind::Timeout,
            "candidate_timeout",
            "runner timed out",
        ),
    ));

    let plan = RecoveryPlan::from_results(&expected, &results).unwrap();

    assert!(matches!(
        plan.actions[2],
        PhaseAction::Retry {
            phase: ReleasePhase::CandidateAcceptance,
            strategy: RetryStrategy::RetryCurrentPhase,
        }
    ));
    assert!(plan.actions[3..].iter().all(|action| matches!(
        action,
        PhaseAction::Blocked {
            reason: BlockReason::FailedPrerequisite {
                phase: ReleasePhase::CandidateAcceptance
            },
            ..
        }
    )));
}

#[test]
fn input_change_invalidates_from_the_first_phase_and_never_reuses_publish() {
    let old = identity("91");
    let expected = identity("92");
    let old_results = ReleasePhase::all()
        .iter()
        .copied()
        .map(|phase| succeeded(old.clone(), phase))
        .collect::<Vec<_>>();

    let plan = RecoveryPlan::from_results(&expected, &old_results).unwrap();

    assert!(matches!(
        plan.actions[0],
        PhaseAction::Retry {
            phase: ReleasePhase::Prepare,
            strategy: RetryStrategy::RestartFromPhase,
        }
    ));
    assert!(plan.actions[3..].iter().all(|action| !matches!(
        action,
        PhaseAction::Reuse {
            phase: ReleasePhase::Publish,
            ..
        }
    )));
}

#[test]
fn scope_change_requires_a_successor_instead_of_a_technical_retry() {
    let expected = identity("91");
    let result = PhaseResult::failed(
        ReleasePhase::SourceVerificationBuild,
        expected.clone(),
        1,
        boundaries(),
        PhaseFailure::new(
            FailureKind::ScopeChanged,
            "scope_changed",
            "contract changed",
        ),
    );

    assert!(matches!(
        evaluate_reuse(&result, &expected),
        ReuseDecision::Blocked {
            reason: BlockReason::SuccessorRequired,
        }
    ));
}

#[test]
fn cleanup_pending_close_is_retried_without_repeating_publish() {
    let expected = identity("91");
    let mut results = ReleasePhase::all()
        .iter()
        .copied()
        .map(|phase| succeeded(expected.clone(), phase))
        .collect::<Vec<_>>();
    results[5].cleanup = cockpit_release::acceptance::CleanupState::Pending;

    let plan = RecoveryPlan::from_results(&expected, &results).unwrap();

    assert!(matches!(
        plan.actions[3],
        PhaseAction::Reuse {
            phase: ReleasePhase::Publish,
            ..
        }
    ));
    assert!(matches!(
        plan.actions[5],
        PhaseAction::Retry {
            phase: ReleasePhase::Close,
            strategy: RetryStrategy::RetryCleanupOnly,
        }
    ));
}

#[test]
fn cleanup_failure_retries_cleanup_only() {
    let expected = identity("91");
    let result = PhaseResult::failed(
        ReleasePhase::Close,
        expected.clone(),
        1,
        boundaries(),
        PhaseFailure::new(
            FailureKind::Cleanup,
            "cleanup_failed",
            "temporary root remains",
        ),
    );

    assert!(matches!(
        evaluate_reuse(&result, &expected),
        ReuseDecision::Retry {
            strategy: RetryStrategy::RetryCleanupOnly,
            ..
        }
    ));
}

#[test]
fn an_already_published_identity_conflict_blocks_public_acceptance() {
    let expected = identity("91");
    let mut results = ReleasePhase::all()
        .iter()
        .copied()
        .take(3)
        .map(|phase| succeeded(expected.clone(), phase))
        .collect::<Vec<_>>();
    results.push(PhaseResult::failed(
        ReleasePhase::Publish,
        expected.clone(),
        1,
        boundaries(),
        PhaseFailure::new(
            FailureKind::AlreadyPublished,
            "release_identity_conflict",
            "provider release has a different manifest",
        ),
    ));

    let plan = RecoveryPlan::from_results(&expected, &results).unwrap();

    assert!(matches!(
        plan.actions[3],
        PhaseAction::Blocked {
            phase: ReleasePhase::Publish,
            reason: BlockReason::AlreadyPublishedConflict,
        }
    ));
    assert!(matches!(
        plan.actions[4],
        PhaseAction::Blocked {
            phase: ReleasePhase::PublicAcceptance,
            reason: BlockReason::FailedPrerequisite {
                phase: ReleasePhase::Publish
            },
        }
    ));
}

#[test]
fn duplicate_phase_receipts_are_rejected_instead_of_picked_arbitrarily() {
    let expected = identity("91");
    let results = vec![
        succeeded(expected.clone(), ReleasePhase::Prepare),
        succeeded(expected, ReleasePhase::Prepare),
    ];

    assert!(RecoveryPlan::from_results(&identity("91"), &results).is_err());
}

#[test]
fn receipt_store_reuses_prepare_build_and_publish_after_interruption() {
    let expected = identity("91");
    let temp = tempfile::tempdir().unwrap();
    let evidence = temp.path().join("evidence.json");
    std::fs::write(
        &evidence,
        br#"{"identity":"release-91"}
"#,
    )
    .unwrap();
    let receipts = temp.path().join("phase-receipts.json");

    let mut store = PhaseReceiptStore::empty(expected.clone());
    store
        .record_success(ReleasePhase::Prepare, 1, "prepare", &evidence)
        .unwrap();
    store
        .record_success(ReleasePhase::SourceVerificationBuild, 1, "build", &evidence)
        .unwrap();
    store
        .record_success(ReleasePhase::CandidateAcceptance, 1, "candidate", &evidence)
        .unwrap();
    store
        .record_success(ReleasePhase::Publish, 1, "publish", &evidence)
        .unwrap();
    store.write_atomic(&receipts).unwrap();

    let resumed = PhaseReceiptStore::load(&receipts, &expected).unwrap();
    let plan = resumed.plan().unwrap();
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::Prepare),
        Some(PhaseAction::Reuse { .. })
    ));
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::SourceVerificationBuild),
        Some(PhaseAction::Reuse { .. })
    ));
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::Publish),
        Some(PhaseAction::Reuse { .. })
    ));
}

#[test]
fn failed_phase_is_recorded_and_success_replaces_only_the_latest_result() {
    let expected = identity("91");
    let temp = tempfile::tempdir().unwrap();
    let evidence = temp.path().join("evidence.json");
    std::fs::write(&evidence, b"recovered evidence").unwrap();

    let mut store = PhaseReceiptStore::empty(expected.clone());
    store
        .record_success(ReleasePhase::Prepare, 1, "prepare", &evidence)
        .unwrap();
    store
        .record_success(ReleasePhase::SourceVerificationBuild, 1, "build", &evidence)
        .unwrap();
    store
        .record_failure(
            ReleasePhase::CandidateAcceptance,
            1,
            PhaseFailure::new(
                FailureKind::Timeout,
                "candidate_timeout",
                "runner timed out",
            ),
        )
        .unwrap();
    assert!(matches!(
        plan_for_phase(&store.plan().unwrap(), ReleasePhase::CandidateAcceptance),
        Some(PhaseAction::Retry { .. })
    ));

    assert!(matches!(
        store.record_success(
            ReleasePhase::CandidateAcceptance,
            1,
            "candidate-repeated",
            &evidence,
        ),
        Err(cockpit_release::resume::ReceiptError::AttemptNotMonotonic)
    ));

    store
        .record_success(
            ReleasePhase::CandidateAcceptance,
            2,
            "candidate-recovered",
            &evidence,
        )
        .unwrap();
    assert_eq!(store.results.len(), 3);
    assert_eq!(store.history.len(), 1);
    assert_eq!(
        store
            .results
            .iter()
            .find(|result| result.phase == ReleasePhase::CandidateAcceptance)
            .unwrap()
            .status,
        PhaseStatus::Succeeded
    );
    assert_eq!(store.history[0].status, PhaseStatus::TimedOut);
    assert!(matches!(
        plan_for_phase(&store.plan().unwrap(), ReleasePhase::CandidateAcceptance),
        Some(PhaseAction::Reuse { .. })
    ));
}

#[test]
fn completed_receipt_is_unchanged_by_replay_or_conflicting_results() {
    use cockpit_release::resume::ReceiptError;

    let directory = tempfile::tempdir().unwrap();
    let original = directory.path().join("prepare.json");
    let conflicting = directory.path().join("other-result.json");
    std::fs::write(&original, b"first result").unwrap();
    std::fs::write(&conflicting, b"different result").unwrap();

    let phase = ReleasePhase::Prepare;
    let mut store = PhaseReceiptStore::empty(identity("stable"));
    store
        .record_success(phase, 1, "prepare", &original)
        .unwrap();
    let completed = store.clone();

    store
        .record_success(phase, 2, "prepare", &original)
        .unwrap();
    assert_eq!(store, completed);

    assert!(matches!(
        store.record_success(phase, 2, "prepare", &conflicting),
        Err(ReceiptError::DuplicatePhase(ReleasePhase::Prepare))
    ));
    assert_eq!(store, completed);

    assert!(matches!(
        store.record_failure(
            phase,
            2,
            PhaseFailure::new(FailureKind::Timeout, "prepare_timeout", "fixture timed out"),
        ),
        Err(ReceiptError::DuplicatePhase(ReleasePhase::Prepare))
    ));
    assert_eq!(store, completed);
}

#[test]
fn receipt_evidence_can_be_revalidated_after_runner_artifact_relocation() {
    let expected = identity("91");
    let old = tempfile::tempdir().unwrap();
    let new = tempfile::tempdir().unwrap();
    let old_evidence = old.path().join("isolation.json");
    let old_receipts = old.path().join("phase-receipts.json");
    std::fs::write(&old_evidence, b"portable evidence").unwrap();

    let mut store = PhaseReceiptStore::empty(expected.clone());
    store
        .record_success(ReleasePhase::Prepare, 1, "prepare", &old_evidence)
        .unwrap();
    store.write_atomic(&old_receipts).unwrap();
    let new_receipts = new.path().join("phase-receipts.json");
    std::fs::copy(&old_receipts, &new_receipts).unwrap();
    std::fs::copy(&old_evidence, new.path().join("isolation.json")).unwrap();
    std::fs::write(&old_evidence, b"unrelated old runner evidence").unwrap();

    let mut relocated = PhaseReceiptStore::load(&new_receipts, &expected).unwrap();
    relocated
        .record_success(
            ReleasePhase::Prepare,
            2,
            "prepare",
            &new.path().join("isolation.json"),
        )
        .unwrap();
    assert!(relocated.history.is_empty());
    assert_eq!(relocated.results.len(), 1);

    let next_evidence = new.path().join("source-verification.json");
    std::fs::write(&next_evidence, b"next phase evidence").unwrap();
    relocated
        .record_success(
            ReleasePhase::SourceVerificationBuild,
            2,
            "source-verification-build",
            &next_evidence,
        )
        .unwrap();
    relocated.write_atomic(&new_receipts).unwrap();
    let reloaded = PhaseReceiptStore::load(&new_receipts, &expected).unwrap();
    assert_eq!(reloaded.results.len(), 2);
}

#[test]
fn receipt_store_rejects_changed_artifact_identity_before_planning() {
    let expected = identity("91");
    let changed = identity("92");
    let temp = tempfile::tempdir().unwrap();
    let evidence = temp.path().join("evidence.json");
    std::fs::write(&evidence, b"release evidence").unwrap();
    let receipts = temp.path().join("phase-receipts.json");

    let mut store = PhaseReceiptStore::empty(expected.clone());
    store
        .record_success(ReleasePhase::Publish, 1, "publish", &evidence)
        .unwrap();
    store.write_atomic(&receipts).unwrap();

    assert!(matches!(
        PhaseReceiptStore::load(&receipts, &changed),
        Err(cockpit_release::resume::ReceiptError::IdentityMismatch)
    ));
}

#[test]
fn receipt_store_rejects_changed_evidence_before_planning() {
    let expected = identity("91");
    let temp = tempfile::tempdir().unwrap();
    let evidence = temp.path().join("evidence.json");
    std::fs::write(&evidence, b"release evidence").unwrap();
    let receipts = temp.path().join("phase-receipts.json");

    let mut store = PhaseReceiptStore::empty(expected.clone());
    store
        .record_success(ReleasePhase::CandidateAcceptance, 1, "candidate", &evidence)
        .unwrap();
    store.write_atomic(&receipts).unwrap();
    std::fs::write(&evidence, b"changed evidence").unwrap();

    assert!(matches!(
        PhaseReceiptStore::load(&receipts, &expected),
        Err(cockpit_release::resume::ReceiptError::EvidenceDigestMismatch)
    ));
}

#[test]
fn receipt_store_rejects_contradictory_success_and_failure_fields() {
    let expected = identity("91");
    let temp = tempfile::tempdir().unwrap();
    let evidence = temp.path().join("evidence.json");
    let receipts = temp.path().join("phase-receipts.json");
    std::fs::write(&evidence, b"release evidence").unwrap();

    let mut store = PhaseReceiptStore::empty(expected.clone());
    store
        .record_success(ReleasePhase::Prepare, 1, "prepare", &evidence)
        .unwrap();
    store.write_atomic(&receipts).unwrap();

    let mut document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&receipts).unwrap()).unwrap();
    document["results"][0]["failure"] = serde_json::json!({
        "kind": "network",
        "strategy": "retry_current_phase",
        "code": "contradictory",
        "diagnostic": "must not coexist with success evidence"
    });
    std::fs::write(&receipts, serde_json::to_vec_pretty(&document).unwrap()).unwrap();

    assert!(matches!(
        PhaseReceiptStore::load(&receipts, &expected),
        Err(cockpit_release::resume::ReceiptError::ContradictoryResult)
    ));
}

#[test]
fn concurrent_receipt_updates_preserve_both_phase_results() {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    let expected = identity("91");
    let temp = tempfile::tempdir().unwrap();
    let evidence = temp.path().join("evidence.json");
    let receipts = temp.path().join("phase-receipts.json");
    std::fs::write(&evidence, b"release evidence").unwrap();
    let (entered, wait_for_first) = mpsc::channel();

    let first_receipts = receipts.clone();
    let first_identity = expected.clone();
    let first_evidence = evidence.clone();
    let first = thread::spawn(move || {
        PhaseReceiptStore::update_atomic(&first_receipts, &first_identity, |store| {
            entered.send(()).unwrap();
            thread::sleep(Duration::from_millis(100));
            store.record_success(ReleasePhase::Prepare, 1, "prepare", &first_evidence)
        })
        .unwrap();
    });
    wait_for_first.recv().unwrap();

    let second_receipts = receipts.clone();
    let second_identity = expected.clone();
    let second_evidence = evidence.clone();
    let second = thread::spawn(move || {
        PhaseReceiptStore::update_atomic(&second_receipts, &second_identity, |store| {
            store.record_success(
                ReleasePhase::SourceVerificationBuild,
                1,
                "source-verification-build",
                &second_evidence,
            )
        })
        .unwrap();
    });
    first.join().unwrap();
    second.join().unwrap();

    let store = PhaseReceiptStore::load(&receipts, &expected).unwrap();
    assert_eq!(store.results.len(), 2);
    assert!(
        store
            .results
            .iter()
            .any(|result| result.phase == ReleasePhase::Prepare)
    );
    assert!(
        store
            .results
            .iter()
            .any(|result| result.phase == ReleasePhase::SourceVerificationBuild)
    );
}

#[test]
fn candidate_scope_reuses_candidate_and_can_continue_to_close_without_publish() {
    let expected = identity("91");
    let results = vec![
        succeeded(expected.clone(), ReleasePhase::Prepare),
        succeeded(expected.clone(), ReleasePhase::SourceVerificationBuild),
        succeeded(expected.clone(), ReleasePhase::CandidateAcceptance),
    ];

    let plan =
        RecoveryPlan::from_results_for_scope(&expected, &results, AcceptanceScope::Candidate)
            .unwrap();

    assert!(
        plan.actions
            .iter()
            .take(3)
            .all(|action| matches!(action, PhaseAction::Reuse { .. }))
    );
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::Close),
        Some(PhaseAction::Run {
            phase: ReleasePhase::Close
        })
    ));
}

#[test]
fn public_scope_reuses_publish_and_public_acceptance_before_close() {
    let expected = identity("91");
    let results = vec![
        succeeded(expected.clone(), ReleasePhase::Prepare),
        succeeded(expected.clone(), ReleasePhase::SourceVerificationBuild),
        succeeded(expected.clone(), ReleasePhase::Publish),
        succeeded(expected.clone(), ReleasePhase::PublicAcceptance),
    ];

    let plan =
        RecoveryPlan::from_results_for_scope(&expected, &results, AcceptanceScope::Public).unwrap();

    for phase in [
        ReleasePhase::Prepare,
        ReleasePhase::SourceVerificationBuild,
        ReleasePhase::Publish,
        ReleasePhase::PublicAcceptance,
    ] {
        assert!(matches!(
            plan_for_phase(&plan, phase),
            Some(PhaseAction::Reuse { .. })
        ));
    }
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::Close),
        Some(PhaseAction::Run {
            phase: ReleasePhase::Close
        })
    ));
}

#[test]
fn injected_publish_failure_reuses_prior_phases_and_retries_only_publish() {
    let expected = identity("91");
    let mut results = vec![
        succeeded(expected.clone(), ReleasePhase::Prepare),
        succeeded(expected.clone(), ReleasePhase::SourceVerificationBuild),
        succeeded(expected.clone(), ReleasePhase::CandidateAcceptance),
    ];
    results.push(PhaseResult::failed(
        ReleasePhase::Publish,
        expected.clone(),
        1,
        boundaries(),
        PhaseFailure::new(
            FailureKind::Network,
            "injected_publish_failure",
            "failure injection stopped publication after prior receipts were persisted",
        ),
    ));

    let plan = RecoveryPlan::from_results(&expected, &results).unwrap();
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::Prepare),
        Some(PhaseAction::Reuse { .. })
    ));
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::SourceVerificationBuild),
        Some(PhaseAction::Reuse { .. })
    ));
    assert!(matches!(
        plan_for_phase(&plan, ReleasePhase::Publish),
        Some(PhaseAction::Retry {
            strategy: RetryStrategy::RetryCurrentPhase,
            ..
        })
    ));
    assert!(plan.actions.iter().any(|action| matches!(
        action,
        PhaseAction::Blocked {
            reason: BlockReason::FailedPrerequisite {
                phase: ReleasePhase::Publish
            },
            ..
        }
    )));
}

#[cfg(unix)]
mod script_regressions {
    use super::identity;
    use cockpit_release::upgrade_acceptance_summary::{
        UpgradeAcceptanceSummaryInput, UpgradeCloseDecision, render,
    };
    use flate2::{Compression, write::GzEncoder};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        os::unix::fs::{MetadataExt, PermissionsExt, symlink},
        path::{Path, PathBuf},
        process::{Command, Output},
    };

    fn run(command: &mut Command) -> Output {
        command.output().expect("run isolated acceptance fixture")
    }

    fn seal_upgrade(
        output: &Path,
        identity: &Path,
        receipts: &Path,
        fail_after_close: bool,
    ) -> Output {
        fs::write(
            output.join("acceptance.json"),
            render(UpgradeAcceptanceSummaryInput {
                started_at: "2026-11-30T10:00:00Z".into(),
                finished_at: "2026-11-30T10:01:00Z".into(),
                exit_code: 0,
                release_published: false,
                staged_candidate: true,
                repository: "fixture/isolated".into(),
                from_tag: "v0.2.89".into(),
                to_tag: "v0.2.90".into(),
                target: "x86_64-unknown-linux-gnu".into(),
                rust_toolchain: None,
                from_runtime_version: None,
                to_runtime_version: None,
                from_runtime_digest: None,
                to_runtime_digest: None,
                repository_id: None,
                source_repository_id: None,
                close_decision: UpgradeCloseDecision {
                    validated: false,
                    work_item_id: None,
                    repository_id: None,
                    artifact_path: None,
                    digest: None,
                },
                steps: Vec::new(),
                failure_reason: None,
            })
            .unwrap(),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .args(["adopter-upgrade-report-finish", "seal", "--output"])
            .arg(output)
            .args([
                "--exit-code",
                "0",
                "--cleanup-result",
                "0",
                "--state",
                "passed",
                "--reason",
                "",
                "--removed",
                "--validated",
                "--close-ready",
                "--target-path",
                "",
                "--target-parent",
                "",
                "--target-basename",
                "",
                "--target-identity",
                "",
                "--prior-state",
                "not_attempted",
                "--prior-reason",
                "",
                "--scope",
                "candidate",
                "--attempt",
                "2",
                "--failure-reason",
                "",
                "--identity",
            ])
            .arg(identity)
            .arg("--receipts")
            .arg(receipts)
            .env_remove("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE");
        if fail_after_close {
            command.env("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE", "close");
        }
        run(&mut command)
    }

    fn success(command: &mut Command) -> Output {
        let output = run(command);
        assert!(output.status.success(), "{command:?}: {output:?}");
        output
    }

    fn read(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).expect("read fixture output")).expect("fixture JSON")
    }

    fn executable(path: &Path, source: &str) {
        let directory = tempfile::tempdir().unwrap();
        let compiled =
            super::native_fixture::compile(directory.path(), "acceptance-fixture", source);
        crate::isolated_executable_copy::copy(compiled, path, std::time::Duration::from_secs(120))
            .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn add_local_tool(tools: &Path, name: &str) {
        let executable = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|directory| directory.join(name))
            .find(|candidate| candidate.is_file())
            .expect("local executable for isolated fixture PATH");
        symlink(executable, tools.join(name)).unwrap();
    }

    fn fixture_repository(root: &Path) -> (PathBuf, String) {
        let repo = root.join("checkout");
        fs::create_dir_all(repo.join(".ai")).unwrap();
        fs::write(
            repo.join(".ai/project.json"),
            json!({"repositoryId": format!("sha256:{}", "a".repeat(64))}).to_string(),
        )
        .unwrap();
        fs::write(repo.join("Cargo.lock"), "# isolated source lockfile\n").unwrap();
        success(
            Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["init", "-q"]),
        );
        success(Command::new("git").arg("-C").arg(&repo).args(["add", "."]));
        success(Command::new("git").arg("-C").arg(&repo).args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "isolated source",
        ]));
        let head = success(
            Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["rev-parse", "HEAD"]),
        );
        (
            repo,
            String::from_utf8(head.stdout).unwrap().trim().to_owned(),
        )
    }

    struct RecoveryRustupFixture {
        path: std::ffi::OsString,
        rustup_home: PathBuf,
        query_marker: PathBuf,
    }

    impl RecoveryRustupFixture {
        fn new(root: &Path) -> Self {
            let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let sysroot = success(Command::new(&compiler).args(["--print", "sysroot"]));
            let install = PathBuf::from(String::from_utf8(sysroot.stdout).unwrap().trim());
            assert!(
                install.is_absolute(),
                "fixture compiler sysroot must be absolute"
            );
            let bin = install.canonicalize().unwrap().join("bin");
            assert_eq!(bin.canonicalize().unwrap(), bin);
            let source_pin: toml::Value =
                toml::from_str(include_str!("../../../rust-toolchain.toml")).unwrap();
            let channel = source_pin["toolchain"]["channel"].as_str().unwrap();
            let tools = root.join("adopter-fixture-tools");
            let rustup_home = root.join("adopter-fixture-rustup-home");
            fs::create_dir(&tools).unwrap();
            fs::create_dir(&rustup_home).unwrap();
            for name in ["cargo", "rustc"] {
                let exact = bin.join(name);
                assert!(fs::symlink_metadata(&exact).unwrap().is_file());
                assert_eq!(exact.canonicalize().unwrap(), exact);
                let reported = success(Command::new(&exact).arg("--version"));
                let reported_version = String::from_utf8_lossy(&reported.stdout);
                assert_eq!(
                    reported_version
                        .split_ascii_whitespace()
                        .take(2)
                        .collect::<Vec<_>>(),
                    [name, channel],
                    "fixture requires the pinned native compiler and Cargo, not a proxy"
                );
                if name == "rustc" {
                    assert_eq!(
                        reported.stdout,
                        success(Command::new(&compiler).arg("--version")).stdout
                    );
                }
                symlink(exact, tools.join(name)).unwrap();
            }
            let query_marker = root.join("adopter-fixture-rustup-query");
            let marker = query_marker.to_str().unwrap();
            executable(
                &tools.join("rustup"),
                &format!(
                    r#"
                    fn main() {{
                        if std::env::args().skip(1).collect::<Vec<_>>() != ["show", "active-toolchain"] {{
                            std::process::exit(96);
                        }}
                        std::fs::write({marker:?}, b"show active-toolchain").unwrap();
                        println!("fixture-toolchain");
                    }}
                "#
                ),
            );
            assert!(!query_marker.exists());
            let inherited = std::env::var_os("PATH").unwrap_or_default();
            let path = std::env::join_paths(
                std::iter::once(tools).chain(std::env::split_paths(&inherited)),
            )
            .unwrap();
            Self {
                path,
                rustup_home,
                query_marker,
            }
        }

        fn adopter(&self, root: &Path, repo: &Path, candidate: &Path, output: &Path) -> Command {
            let mut command = adopter(root, repo, candidate, output);
            command
                .env("PATH", &self.path)
                .env("RUSTUP_HOME", &self.rustup_home);
            command
        }

        fn assert_queried(&self) {
            assert_eq!(
                fs::read(&self.query_marker).unwrap(),
                b"show active-toolchain"
            );
        }
    }

    fn native_adopter_target() -> &'static str {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
            ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
            ("macos", "x86_64") => "x86_64-apple-darwin",
            ("macos", "aarch64") => "aarch64-apple-darwin",
            (os, arch) => panic!("unsupported synthetic adopter host {os}/{arch}"),
        }
    }

    fn staged_candidate(root: &Path, commit: &str, target: &str) -> PathBuf {
        let candidate = root.join("candidate");
        fs::create_dir(&candidate).unwrap();
        let runtime = root.join("synthetic-runtime");
        executable(
            &runtime,
            r##"
        use std::{env, fs::File, process};

        fn main() {
            let args: Vec<_> = env::args_os().skip(1).collect();
            match args.first().and_then(|arg| arg.to_str()) {
                Some("--version") => println!("ai-cockpit 0.2.90"),
                Some("isolation-manifest") => {
                    let output = args.windows(2).find(|pair| pair[0] == "--output")
                        .map(|pair| &pair[1]).expect("synthetic manifest output");
                    File::create(output).unwrap();
                }
                _ => process::exit(99),
            }
        }
            "##,
        );
        let name = format!("ai-cockpit-v0.2.90-{target}.tar.gz");
        let archive = candidate.join(&name);
        let gzip = GzEncoder::new(fs::File::create(&archive).unwrap(), Compression::default());
        let mut tar = tar::Builder::new(gzip);
        tar.append_path_with_name(runtime, "ai-cockpit").unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        let digest = format!("{:x}", Sha256::digest(fs::read(archive).unwrap()));
        fs::write(
            candidate.join("release-manifest.json"),
            json!({
                "version":"0.2.90","tag":"v0.2.90","commit":commit,
                "artifacts":[{"target":target,"archive":{"filename":name,"sha256":digest}}]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(candidate.join("SHA256SUMS"), format!("{digest}  {name}\n")).unwrap();
        candidate
    }

    fn adopter_entry() -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command.arg("adopter-acceptance");
        command
    }

    fn adopter(root: &Path, repo: &Path, candidate: &Path, output: &Path) -> Command {
        let mut command = adopter_entry();
        command
            .args([
                "--repository",
                "fixture/isolated",
                "--tag",
                "v0.2.90",
                "--target",
                native_adopter_target(),
                "--candidate-dir",
            ])
            .arg(candidate)
            .arg("--source-repo")
            .arg(repo)
            .arg("--output")
            .arg(output)
            .env("COCKPIT_RELEASE_BIN", env!("CARGO_BIN_EXE_cockpit-release"))
            .env("TMPDIR", root)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env_remove("AI_COCKPIT_ACCEPTANCE_FAIL_BEFORE_PHASE")
            .env_remove("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE")
            .env_remove("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER")
            .env_remove("ACCEPTANCE_ATTEMPT");
        command
    }

    fn phase(receipts: &Value, name: &str) -> Value {
        let rows: Vec<_> = receipts["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["phase"] == name)
            .collect();
        let [row] = rows.as_slice() else {
            panic!("expected one {name} receipt, got {receipts}")
        };
        (*row).clone()
    }

    #[cfg(target_os = "linux")]
    fn plan_action(plan: &Value, name: &str) -> Value {
        plan["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["phase"] == name)
            .unwrap_or_else(|| panic!("expected a plan action for {name}: {plan}"))
            .clone()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_staged_acceptance_record_refreshes_plan_and_resumes() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let output = root.join("output");
        let counter = root.join("artifact-copy-count");
        let rustup = RecoveryRustupFixture::new(root);
        let run_attempt = |attempt: u32| {
            let mut command = rustup.adopter(root, &repo, &candidate, &output);
            command
                .env("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER", &counter)
                .env("ACCEPTANCE_ATTEMPT", attempt.to_string());
            if attempt > 1 {
                command.arg("--resume");
            }
            run(&mut command)
        };

        let receipts_path = output.join("phase-receipts.json");
        let identity_path = output.join("phase-identity.json");
        let plan_path = root.join("candidate-plan.json");
        let read_candidate_plan = || {
            let planned = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["acceptance-plan", "--scope", "candidate", "--identity"])
                .arg(&identity_path)
                .arg("--receipts")
                .arg(&receipts_path)
                .arg("--output")
                .arg(&plan_path));
            assert!(planned.status.success(), "{planned:?}");
            read(&plan_path)
        };

        let first = run_attempt(1);
        assert_eq!(first.status.code(), Some(99), "{first:?}");
        rustup.assert_queried();
        let first_report = read(&output.join("acceptance.json"));
        assert_eq!(first_report["adopterAcceptance"], "failed");
        assert_eq!(first_report["failureReason"], "attach.json failed");
        assert_eq!(first_report["cleanupState"], "passed");
        let first_receipts = read(&receipts_path);
        let first_plan = read_candidate_plan();
        let original_identity = fs::read(&identity_path).unwrap();
        let reusable_phases = [
            ("prepare", "release-manifest.json"),
            ("source_verification_build", "source-verification.json"),
        ];
        for (name, evidence_file) in reusable_phases {
            let receipt = phase(&first_receipts, name);
            assert_eq!(receipt["status"], "succeeded");
            assert_eq!(receipt["attempt"], 1);
            assert_eq!(receipt["identityDigest"], first_plan["identityDigest"]);
            assert_eq!(
                Path::new(receipt["evidence"]["path"].as_str().unwrap()).file_name(),
                Some(std::ffi::OsStr::new(evidence_file))
            );
            assert_eq!(
                plan_action(&first_plan, name),
                json!({"action": "reuse", "phase": name, "evidence": receipt["evidence"]})
            );
        }
        let first_failure = phase(&first_receipts, "candidate_acceptance");
        assert_eq!(first_failure["status"], "failed");
        assert_eq!(first_failure["attempt"], 1);
        assert_eq!(
            plan_action(&first_plan, "candidate_acceptance"),
            json!({
                "action": "retry",
                "phase": "candidate_acceptance",
                "strategy": "retry_current_phase"
            })
        );

        let resumed = run_attempt(2);
        assert_eq!(resumed.status.code(), Some(99), "{resumed:?}");
        assert_eq!(
            fs::read_to_string(counter).unwrap(),
            "candidate-artifact-copy\n"
        );
        assert_eq!(fs::read(identity_path).unwrap(), original_identity);
        let resumed_receipts = read(&receipts_path);
        let resumed_report = read(&output.join("acceptance.json"));
        for (name, _) in reusable_phases {
            assert_eq!(phase(&resumed_receipts, name), phase(&first_receipts, name));
            let steps = resumed_report["steps"].as_array().unwrap();
            assert!(
                steps.iter().any(|step| {
                    step["name"] == format!("phase-{name}")
                        && step["state"] == "passed"
                        && step["reason"] == "reused identity-bound phase receipt"
                }),
                "{steps:?}"
            );
        }
        let resumed_failure = phase(&resumed_receipts, "candidate_acceptance");
        assert_eq!(resumed_failure["status"], "failed");
        assert_eq!(resumed_failure["attempt"], 2);
        assert_eq!(resumed_failure["failure"], first_failure["failure"]);
        assert_eq!(resumed_report["adopterAcceptance"], "failed");
        assert_eq!(resumed_report["failureReason"], "attach.json failed");
        assert_eq!(resumed_report["cleanupState"], "passed");
    }

    #[test]
    fn adopter_pre_identity_failure_records_recovery_and_valid_inputs_reach_prepare() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, commit) = fixture_repository(root);
        let missing = root.join("missing");
        fs::create_dir(&missing).unwrap();
        let early = root.join("early");
        let output = run(&mut adopter(root, &repo, &missing, &early));
        assert!(!output.status.success(), "{output:?}");
        let failure = read(&early.join("phase-failure.json"));
        assert_eq!(failure["kind"], "release_phase_failure");
        assert_eq!(failure["phase"], "prepare");
        assert_eq!(failure["identityState"], "unavailable");
        assert_eq!(failure["persistedPhaseReceipt"], false);
        assert_eq!(failure["recovery"]["strategy"], "retry_current_phase");
        assert!(!early.join("phase-receipts.json").exists());

        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let pre = root.join("pre");
        let rustup = RecoveryRustupFixture::new(root);
        let output = run(rustup
            .adopter(root, &repo, &candidate, &pre)
            .env("AI_COCKPIT_ACCEPTANCE_FAIL_BEFORE_PHASE", "prepare"));
        assert_eq!(output.status.code(), Some(96), "{output:?}");
        rustup.assert_queried();
        let receipt = phase(&read(&pre.join("phase-receipts.json")), "prepare");
        assert_eq!(receipt["status"], "failed");
        assert_eq!(receipt["failure"]["kind"], "runner");
    }

    #[test]
    fn adopter_rejects_unbound_archive_before_runtime_pin() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let manifest_path = candidate.join("release-manifest.json");
        let mut manifest = read(&manifest_path);
        manifest["artifacts"][0]["archive"]["filename"] = json!("unrelated.tar.gz");
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let output_dir = root.join("output");
        let rustup = RecoveryRustupFixture::new(root);
        let output = run(&mut rustup.adopter(root, &repo, &candidate, &output_dir));
        rustup.assert_queried();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("does not match requested filename")
        );
        assert!(!output_dir.join("runtime.json").exists());
        assert!(!output_dir.join("phase-receipts.json").exists());
        assert!(!output_dir.join(".resume-cache").exists());
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn adopter_runtime_pin_rejects_wrong_target_and_version_without_installing() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (_, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, "x86_64-unknown-linux-gnu");
        let archive = candidate.join("ai-cockpit-v0.2.90-x86_64-unknown-linux-gnu.tar.gz");
        let digest = format!("{:x}", Sha256::digest(fs::read(&archive).unwrap()));
        let destination = root.join("runtime");
        fs::create_dir(&destination).unwrap();
        for (target, version, expected) in [
            (
                "aarch64-unknown-linux-gnu",
                "0.2.90",
                "does not match the adopter host",
            ),
            (
                "x86_64-unknown-linux-gnu",
                "0.2.91",
                "version does not match candidate tag",
            ),
        ] {
            let output = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["pin-adopter-runtime", "--archive"])
                .arg(&archive)
                .args(["--archive-digest", &digest, "--directory"])
                .arg(&destination)
                .args(["--target", target, "--version", version]));
            assert!(!output.status.success(), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(expected),
                "{output:?}"
            );
            assert!(destination.read_dir().unwrap().next().is_none());
        }
    }

    #[test]
    fn adopter_public_plan_rejects_noncanonical_asset_before_download() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, _) = fixture_repository(root);
        let output_dir = root.join("output");
        let tools = root.join("fixture-tools");
        fs::create_dir(&tools).unwrap();
        let metadata = root.join("release.json");
        let marker = root.join("asset-request");
        let archive = "ai-cockpit-v0.2.90-x86_64-unknown-linux-gnu.tar.gz";
        let url = "https://github.com/example/cockpit/releases/download/v0.2.90/";
        fs::write(&metadata, json!({
            "tag_name": "v0.2.90", "draft": false, "prerelease": false,
            "assets": [
                {"name": archive, "browser_download_url": format!("{url}different.tar.gz")},
                {"name": "release-manifest.json", "browser_download_url": format!("{url}release-manifest.json")},
                {"name": "SHA256SUMS", "browser_download_url": format!("{url}SHA256SUMS")},
            ]
        }).to_string()).unwrap();
        executable(
            &tools.join("curl"),
            r##"
        use std::{env, fs::File, io::{self, Read}, os::unix::ffi::OsStrExt, process};

        fn main() -> io::Result<()> {
            if env::var_os("GH_TOKEN").is_some() || env::var_os("GITHUB_TOKEN").is_some() {
                process::exit(82);
            }
            for argument in env::args_os().skip(1) {
                let token = b"fixture-metadata-token";
                if argument.as_bytes().windows(token.len()).any(|part| part == token) {
                    process::exit(83);
                }
                if argument == "https://api.github.com/repos/example/cockpit/releases/tags/v0.2.90" {
                    let mut headers = Vec::new();
                    io::stdin().read_to_end(&mut headers)?;
                    if !headers.split(|byte| *byte == b'\n')
                        .any(|line| line == b"Authorization: Bearer fixture-metadata-token")
                    {
                        process::exit(84);
                    }
                    io::copy(
                        &mut File::open(env::var_os("RELEASE_FIXTURE").expect("release metadata fixture"))?,
                        &mut io::stdout().lock(),
                    )?;
                    return Ok(());
                }
            }
            File::create(env::var_os("ASSET_REQUEST").expect("asset request marker"))?;
            process::exit(98);
        }
            "##,
        );
        add_local_tool(&tools, "git");
        symlink(env!("CARGO"), tools.join("cargo")).unwrap();
        add_local_tool(&tools, "rustup");
        let output = run(adopter_entry()
            .args([
                "--repository",
                "example/cockpit",
                "--tag",
                "v0.2.90",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--source-repo",
            ])
            .arg(&repo)
            .arg("--output")
            .arg(&output_dir)
            .env("PATH", &tools)
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("CARGO_NET_OFFLINE", "true")
            .env("RELEASE_FIXTURE", metadata)
            .env("GH_TOKEN", "fixture-metadata-token")
            .env("GITHUB_TOKEN", "fixture-fallback-token")
            .env("ASSET_REQUEST", &marker)
            .env("COCKPIT_RELEASE_BIN", env!("CARGO_BIN_EXE_cockpit-release"))
            .env("TMPDIR", root));
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("outside its canonical URL"),
            "{output:?}"
        );
        assert!(!marker.exists());
        assert!(!output_dir.join("runtime.json").exists());
        assert!(!output_dir.join("phase-receipts.json").exists());
    }

    #[test]
    fn adopter_native_asset_transport_uses_only_planned_urls_without_tokens() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let names = [
            "ai-cockpit-v0.2.90-x86_64-unknown-linux-gnu.tar.gz",
            "release-manifest.json",
            "SHA256SUMS",
        ];
        let metadata = root.join("release.json");
        let assets: Vec<_> = names.iter().map(|name| json!({
            "name": name,
            "browser_download_url": format!("https://github.com/example/cockpit/releases/download/v0.2.90/{name}"),
        })).collect();
        fs::write(
            &metadata,
            json!({
                "tag_name": "v0.2.90", "draft": false, "prerelease": false, "assets": assets,
            })
            .to_string(),
        )
        .unwrap();
        executable(
            &root.join("curl"),
            r##"
        use std::{env, io::{self, Write}, os::unix::ffi::OsStrExt, process};

        fn main() -> io::Result<()> {
            if env::var_os("GH_TOKEN").is_some() || env::var_os("GITHUB_TOKEN").is_some() {
                process::exit(81);
            }
            let args: Vec<_> = env::args_os().skip(1).collect();
            if args.first().is_none_or(|arg| arg != "--disable") {
                process::exit(82);
            }
            if !args.iter().any(|arg| arg == "--proto-redir") {
                process::exit(83);
            }
            let name = args.last().unwrap().as_bytes().rsplit(|byte| *byte == b'/').next().unwrap();
            io::stdout().write_all(name)
        }
            "##,
        );
        let output = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["fetch-adopter-public-assets", "--release-json"])
            .arg(metadata)
            .args([
                "--repository",
                "example/cockpit",
                "--tag",
                "v0.2.90",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--kind",
                "bundle",
                "--directory",
            ])
            .arg(root)
            .env("PATH", root)
            .env("GH_TOKEN", "fixture-only")
            .env("GITHUB_TOKEN", "fixture-only"));
        assert!(output.status.success(), "{output:?}");
        for name in names {
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), name);
        }
    }

    #[test]
    fn adopter_close_command_blocks_then_retries_cleanup_and_reuses() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let identity_path = root.join("identity.json");
        let receipts = root.join("receipts.json");
        let cleanup = root.join("cleanup.json");
        let plan = root.join("close-phase-plan.json");
        let expected = super::identity("91");
        fs::write(&identity_path, serde_json::to_vec(&expected).unwrap()).unwrap();
        fs::write(&cleanup, br#"{"state":"passed"}"#).unwrap();
        let close =
            |fail_after_close| seal_upgrade(root, &identity_path, &receipts, fail_after_close);
        let acceptance = || read(&root.join("acceptance.json"));
        let output = close(false);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(
            acceptance()["failureReason"],
            "close phase is blocked by an unrecovered prerequisite",
            "{output:?}"
        );
        assert!(!receipts.exists());
        let blocked_plan: serde_json::Value =
            serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
        let blocked_action = blocked_plan["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["phase"] == "close")
            .unwrap();
        assert_eq!(blocked_action["action"], "blocked");
        assert!(blocked_action["reason"]["failed_prerequisite"].is_object());
        super::PhaseReceiptStore::update_atomic(&receipts, &expected, |store| {
            for phase in [
                super::ReleasePhase::Prepare,
                super::ReleasePhase::SourceVerificationBuild,
                super::ReleasePhase::CandidateAcceptance,
            ] {
                store.record_success(phase, 1, phase.as_str(), &cleanup)?;
            }
            store.record_failure(
                super::ReleasePhase::Close,
                1,
                super::PhaseFailure::new(
                    super::FailureKind::Cleanup,
                    "cleanup",
                    "fixture cleanup failed",
                ),
            )
        })
        .unwrap();
        let planned = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["acceptance-plan", "--scope", "candidate", "--identity"])
            .arg(&identity_path)
            .arg("--receipts")
            .arg(&receipts)
            .arg("--output")
            .arg(&plan));
        assert!(planned.status.success(), "{planned:?}");
        let plan_document: serde_json::Value =
            serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
        assert_eq!(
            plan_document["actions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|action| action["phase"] == "close")
                .unwrap(),
            &serde_json::json!({
                "action": "retry",
                "phase": "close",
                "strategy": "retry_cleanup_only"
            })
        );
        let output = close(true);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            acceptance()["failureReason"],
            "injected failure after close receipt"
        );
        assert_eq!(acceptance()["adopterAcceptance"], "failed");
        let recorded = fs::read(&receipts).unwrap();
        let output = close(false);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(acceptance()["adopterAcceptance"], "passed");
        assert_eq!(fs::read(&receipts).unwrap(), recorded);

        let source = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/finish.rs");
        let finish = source
            .split_once("fn finish_with_cleanup(")
            .unwrap()
            .1
            .split_once("pub(super) fn load_close_binding")
            .unwrap()
            .0;
        assert_eq!(finish.matches("report::seal(").count(), 1);
        assert!(!finish.contains("Command::new"));
    }

    #[test]
    fn upgrade_closeout_requires_fresh_cleanup_evidence_before_attempting_close() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        fs::create_dir(root.join("cleanup.json")).unwrap();
        let identity = root.join("identity.json");
        let receipts = root.join("receipts.json");
        let outcome = seal_upgrade(root, &identity, &receipts, false);
        assert_eq!(outcome.status.code(), Some(1), "{outcome:?}");
        let report = read(&root.join("acceptance.json"));
        assert_eq!(report["adopterAcceptance"], "failed");
        assert_eq!(
            report["failureReason"],
            "close receipt prerequisites are missing"
        );
        assert!(!receipts.exists());
        assert!(!root.join("close-phase-plan.json").exists());
        assert!(root.join("SHA256SUMS").is_file());
    }

    #[test]
    fn candidate_native_smoke_runs_all_steps_and_preserves_order() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        for name in [
            "runtime",
            "adopter",
            "home",
            "xdg-config",
            "tmp",
            "cargo-home",
            "output",
        ] {
            fs::create_dir(root.join(name)).unwrap();
        }
        fs::write(root.join("steps.jsonl"), "").unwrap();
        executable(
            &root.join("runtime/ai-cockpit"),
            r##"
        fn main() {
            let args: Vec<_> = std::env::args_os().skip(1).collect();
            let text = match args.as_slice() {
                [inspect, repo, ..] if inspect == "inspect" && repo == "--repo" =>
                    r#"{"runtimeVersion":"fixture","runtimeDigest":"sha256:fixture"}"#,
                [agent, doctor, ..] if agent == "agent" && doctor == "doctor" =>
                    r#"{"state":"VERIFIED","repositoryId":"fixture-repo","problems":[]}"#,
                _ => "{}",
            };
            println!("{text}");
        }
            "##,
        );
        let output = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args([
                "run-adopter-runtime-step",
                "--step",
                "candidate-smoke",
                "--run-root",
            ])
            .arg(root)
            .arg("--rustup-home")
            .arg(root)
            .args([
                "--rustup-toolchain",
                "fixture",
                "--runtime-version",
                "fixture",
                "--runtime-digest",
                "sha256:fixture",
                "--output",
            ])
            .arg(root.join("output")));
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"fixture-repo\n");
        let steps = fs::read_to_string(root.join("steps.jsonl")).unwrap();
        let names: Vec<Value> = steps
            .lines()
            .map(|line| {
                let entry: Value = serde_json::from_str(line).unwrap();
                assert_eq!(entry["state"], "passed");
                entry["name"].clone()
            })
            .collect();
        assert_eq!(
            json!(names),
            json!([
                "attach.json",
                "inspect.json",
                "inspect-runtime-identity",
                "profile-confirm.json",
                "agent-list.json",
                "agent-install.json",
                "agent-doctor.json",
                "agent-doctor-assertion"
            ])
        );
    }

    #[test]
    fn install_stage_keeps_identity_and_evidence_through_archive() {
        for (name, mode, exit) in [
            ("candidate", "candidate", 0),
            ("public", "public", 0),
            ("wrong-evidence", "candidate", 1),
            ("finish-refusal", "public", 31),
        ] {
            let fixture = tempfile::tempdir().unwrap();
            let root = fixture.path().join("ai-cockpit-adopter-acceptance.fixture");
            let repo = root.join("adopter");
            for dir in [
                "adopter/src",
                "runtime",
                "home",
                "xdg-config",
                "tmp",
                "cargo-home",
            ] {
                fs::create_dir_all(root.join(dir)).unwrap();
            }
            let output_dir = fixture.path().join("output");
            fs::create_dir_all(output_dir.join("work-items")).unwrap();
            fs::write(root.join("steps.jsonl"), "").unwrap();
            fs::write(root.join("tmp/case"), name).unwrap();
            fs::write(repo.join("src/lib.rs"), "// ordinary fixture\n").unwrap();
            let git = |args: &[&str]| success(Command::new("git").arg("-C").arg(&repo).args(args));
            git(&["init", "-q"]);
            git(&["config", "--local", "user.name", "Fixture"]);
            git(&["config", "--local", "user.email", "fixture@example.invalid"]);
            git(&["add", "."]);
            git(&["commit", "-qm", "initial adopter scaffold"]);

            executable(
                &root.join("runtime/ai-cockpit"),
                r##"
        use std::{
            env, fs::{self, File}, io::{self, Write}, path::{Path, PathBuf},
            process::{Command, ExitCode},
        };

        const ITEM: &str = "release-adopter-lifecycle";

        fn main() -> io::Result<ExitCode> {
            let args: Vec<_> = env::args().skip(1).collect();
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            if args.first() == Some(&"isolation-manifest") {
                let ["isolation-manifest", "--root", _, "--output", output, ..] = args.as_slice() else {
                    return Ok(ExitCode::from(1));
                };
                File::create(output)?;
                return Ok(ExitCode::SUCCESS);
            }
            let (operation, tail): (_, &[&str]) = match args.as_slice() {
                [kind @ ("work-item" | "profile" | "agent"), subcommand, tail @ ..] => {
                    (format!("{kind} {subcommand}"), tail)
                }
                [command, tail @ ..] => ((*command).into(), tail),
                [] => return Ok(ExitCode::from(1)),
            };
            let ["--repo", repo, tail @ ..] = tail else {
                return Ok(ExitCode::from(1));
            };
            let repo = Path::new(repo);
            let active = repo.join(".ai/work-items/active");
            let tmp = PathBuf::from(env::var_os("TMPDIR").expect("synthetic runtime TMPDIR"));
            let case = fs::read_to_string(tmp.join("case"))?;
            let case = case.trim_end_matches('\n');
            let digest = if case == "wrong-evidence" { "sha256:wrong" } else { "sha256:fixture" };
            match operation.as_str() {
                "inspect" => println!(r#"{{"runtimeVersion":"fixture","runtimeDigest":"sha256:fixture"}}"#),
                "agent doctor" => println!(r#"{{"repositoryId":"fixture-repo","state":"VERIFIED","problems":[]}}"#),
                "work-item new" => {
                    if tail != ["--id", "first-adopter-smoke", "--mode", "code"] {
                        return Ok(ExitCode::from(1));
                    }
                    fs::create_dir_all(&active)?;
                    fs::write(
                        active.join("first-adopter-smoke.contract.json"),
                        concat!(r#"{"state":"not_ready","intent":"","scope":[],"acceptanceCriteria":[],"authority":"unknown"}"#, "\n"),
                    )?;
                }
                "verify" => match tail {
                    ["--workers", "1"] => {
                        let mark = tmp.join("verified");
                        if mark.exists() {
                            println!(r#"{{"passed":true,"nodesExecuted":0,"nodesReused":1,"processesSpawned":0}}"#);
                        } else {
                            File::create(mark)?;
                            println!(r#"{{"passed":true,"nodesExecuted":1,"nodesReused":0,"processesSpawned":1}}"#);
                        }
                    }
                    ["--work-item", ITEM, "--workers", "1"] => {
                        let evidence = repo.join(".ai/evidence");
                        fs::create_dir_all(&evidence)?;
                        writeln!(
                            File::create(evidence.join(format!("{ITEM}.verification.json")))?,
                            r#"{{"runtimeVersion":"fixture","runtimeDigest":"{digest}","passed":true}}"#,
                        )?;
                    }
                    _ => return Ok(ExitCode::from(90)),
                },
                "start" => {
                    if !tail.windows(2).any(|pair| pair == ["--deliverable", "repository_work"]) {
                        eprintln!("intake_unassessed: fixture requires repository_work deliverable");
                        return Ok(ExitCode::from(1));
                    }
                    fs::create_dir_all(&active)?;
                    let head = Command::new("git").arg("-C").arg(repo).args(["rev-parse", "HEAD"])
                        .env("GIT_ALLOW_PROTOCOL", "").output()?;
                    if !head.status.success() {
                        io::stderr().write_all(&head.stderr)?;
                        return Ok(ExitCode::from(1));
                    }
                    let revision = std::str::from_utf8(&head.stdout).expect("fixture Git revision").trim_end_matches('\n');
                    writeln!(
                        File::create(active.join(format!("{ITEM}.contract.json")))?,
                        r#"{{"baseRevision":"{revision}"}}"#,
                    )?;
                }
                "work-item finalize-plan" => println!(r#"{{"state":"planned","workItemId":"{ITEM}"}}"#),
                "finish" if case == "finish-refusal" => {
                    eprintln!("fixture finish refused");
                    return Ok(ExitCode::from(31));
                }
                "archive" => {
                    let archive = repo.join(".ai/work-items/archive");
                    fs::create_dir_all(&archive)?;
                    let name = format!("{ITEM}.contract.json");
                    fs::rename(active.join(&name), archive.join(name))?;
                }
                "attach" | "profile confirm" | "agent list" | "agent install" | "preflight"
                | "checkpoint" | "finish" => {}
                _ => return Ok(ExitCode::from(91)),
            }
            Ok(ExitCode::SUCCESS)
        }
                "##,
            );
            let actual = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["run-adopter-install", "--run-root"])
                .arg(&root)
                .arg("--output")
                .arg(&output_dir)
                .arg("--rustup-home")
                .arg(&root)
                .args([
                    "--rustup-toolchain",
                    "fixture",
                    "--runtime-version",
                    "fixture",
                    "--runtime-digest",
                    "sha256:fixture",
                    "--tag",
                    "v0.2.90",
                    "--target",
                    "x86_64-unknown-linux-gnu",
                    "--mode",
                    mode,
                ]));
            assert_eq!(actual.status.code(), Some(exit), "{name}: {actual:?}");
            let handoff: Value = serde_json::from_slice(&actual.stdout).unwrap();
            assert_eq!(handoff["repositoryId"], "fixture-repo", "{name}");
            let partial = read(&root.join("install-handoff.json"));
            assert_eq!(partial["repositoryId"], handoff["repositoryId"]);
            assert!(partial["lifecycleBaseRevision"].is_null());
            for manifest in ["home", "xdg", "tmp", "cargo"] {
                assert!(
                    root.join(format!("{manifest}-before.manifest")).is_file(),
                    "{name}"
                );
            }
            let mut order: Vec<&str> = vec![
                "attach.json",
                "inspect.json",
                "inspect-runtime-identity",
                "profile-confirm.json",
                "agent-list.json",
                "agent-install.json",
                "agent-doctor.json",
                "agent-doctor-assertion",
                "first-adopter-smoke.json",
                "first-adopter-smoke-assertion",
                "verify-first.json",
                "verify-reuse.json",
                "reuse-assertion",
                "lifecycle-start.json",
                "lifecycle-finalize-plan.json",
                "lifecycle-preflight.json",
                "lifecycle-checkpoint.json",
                "lifecycle-verify.json",
            ];
            if name != "wrong-evidence" {
                order.extend(["lifecycle-runtime-identity", "lifecycle-finish.json"]);
            }
            if exit == 0 {
                order.push("lifecycle-archive.json");
                let revision = read(
                    &repo.join(".ai/work-items/archive/release-adopter-lifecycle.contract.json"),
                );
                assert_eq!(handoff["lifecycleBaseRevision"], revision["baseRevision"]);
                assert!(handoff["failureReason"].is_null());
            } else {
                assert!(handoff["lifecycleBaseRevision"].is_null());
                assert!(!output_dir.join("lifecycle-archive.json").exists());
            }
            let rows = fs::read_to_string(root.join("steps.jsonl")).unwrap();
            let rows: Vec<Value> = rows
                .lines()
                .map(|row| serde_json::from_str(row).unwrap())
                .collect();
            let names: Vec<&str> = rows
                .iter()
                .map(|row| row["name"].as_str().unwrap())
                .collect();
            assert_eq!(names, order, "{name}");
            if name == "finish-refusal" {
                assert_eq!(handoff["failureReason"], "lifecycle-finish.json failed");
                assert_eq!(
                    rows.last().unwrap()["reason"],
                    "runtime command exited with status 31"
                );
                assert_eq!(
                    fs::read_to_string(output_dir.join("lifecycle-finish.stderr")).unwrap(),
                    "fixture finish refused\n"
                );
            }
            if name == "wrong-evidence" {
                assert_eq!(
                    handoff["failureReason"],
                    "Work Item verification evidence is not bound to the downloaded Runtime"
                );
                assert!(!output_dir.join("lifecycle-finish.json").exists());
            }
        }
    }

    #[test]
    fn candidate_runtime_dispatch_uses_fixed_argv_and_propagates_status() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        for name in [
            "runtime",
            "adopter",
            "home",
            "xdg-config",
            "tmp",
            "cargo-home",
        ] {
            fs::create_dir(root.join(name)).unwrap();
        }
        executable(
            &root.join("runtime/ai-cockpit"),
            r##"
        use std::{env, io::{self, Write}, os::unix::ffi::OsStrExt, process::ExitCode};

        fn main() -> io::Result<ExitCode> {
            let args: Vec<_> = env::args_os().skip(1).collect();
            let mut stdout = io::stdout().lock();
            for argument in &args {
                stdout.write_all(argument.as_bytes())?;
                stdout.write_all(b"\n")?;
            }
            stdout.flush()?;
            Ok(ExitCode::from(if args.first().is_some_and(|arg| arg == "verify") { 29 } else { 0 }))
        }
            "##,
        );
        let invoke = |step| {
            run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["run-adopter-runtime-step", "--run-root"])
                .arg(&root)
                .arg("--rustup-home")
                .arg(&root)
                .args(["--rustup-toolchain", "fixture", "--step", step]))
        };
        let repo = root.join("adopter");
        for (step, expected) in [
            (
                "profile-confirm",
                format!(
                    "profile\nconfirm\n--repo\n{}\n--program\ncargo\n--args\ntest,--locked,--package,adopter\n",
                    repo.display()
                ),
            ),
            (
                "agent-install",
                format!(
                    "agent\ninstall\n--repo\n{}\n--provider\nauto\n",
                    repo.display()
                ),
            ),
        ] {
            let output = invoke(step);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, expected.as_bytes());
        }
        let output = invoke("verify-reuse");
        assert_eq!(output.status.code(), Some(29));
        assert_eq!(
            output.stdout,
            format!("verify\n--repo\n{}\n--workers\n1\n", repo.display()).as_bytes()
        );
        let output = invoke("unregistered");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }

    #[test]
    fn native_candidate_cleanup_rejects_wrong_identity_and_preserves_neighbors() {
        use std::os::unix::fs::MetadataExt;

        let fixture = tempfile::tempdir().unwrap();
        let parent = fixture.path().canonicalize().unwrap();
        let root = parent.join("ai-cockpit-adopter-acceptance.fixture");
        let neighbor = parent.join("keep");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("evidence"), b"fixture").unwrap();
        fs::write(&neighbor, b"keep").unwrap();
        let metadata = fs::metadata(&root).unwrap();
        let identity = format!("{}\t{}", metadata.dev(), metadata.ino());
        let remove = |identity: &str| {
            run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["clean-adopter-run-root", "--parent"])
                .arg(&parent)
                .arg("--root")
                .arg(&root)
                .args(["--device-inode", identity]))
        };
        assert!(!remove("0\t0").status.success());
        assert!(root.join("evidence").is_file());
        assert!(remove(&identity).status.success());
        assert!(!root.exists());
        assert_eq!(fs::read(neighbor).unwrap(), b"keep");
    }

    #[test]
    fn candidate_native_finalizer_records_close_before_hashing_evidence() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let expected = super::identity("91");
        let identity = root.join("phase-identity.json");
        let receipts = root.join("phase-receipts.json");
        let acceptance = root.join("acceptance.json");
        fs::write(identity, serde_json::to_vec(&expected).unwrap()).unwrap();
        fs::write(&acceptance, br#"{"adopterAcceptance":"passed"}"#).unwrap();
        super::PhaseReceiptStore::update_atomic(&receipts, &expected, |store| {
            for phase in [
                super::ReleasePhase::Prepare,
                super::ReleasePhase::SourceVerificationBuild,
                super::ReleasePhase::CandidateAcceptance,
            ] {
                store.record_success(
                    phase,
                    1,
                    phase.as_str(),
                    &root.join("phase-identity.json"),
                )?;
            }
            Ok(())
        })
        .unwrap();
        let output = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["record-adopter-cleanup", "--output"])
            .arg(root)
            .args([
                "--state",
                "passed",
                "--reason",
                "removed",
                "--removed",
                "--validated",
                "--target-path=",
                "--target-parent=",
                "--target-basename=",
                "--target-identity=",
                "--prior-state",
                "not_attempted",
                "--prior-reason=",
                "--finalize",
                "--close-ready",
            ])
            .env_remove("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE"));
        assert!(output.status.success(), "{output:?}");
        assert_eq!(phase(&read(&receipts), "close")["status"], "succeeded");
        let sums = fs::read_to_string(root.join("SHA256SUMS")).unwrap();
        let digest = format!("{:x}", Sha256::digest(fs::read(receipts).unwrap()));
        assert!(
            sums.lines()
                .any(|line| line == format!("{digest}  phase-receipts.json"))
        );
    }

    #[test]
    fn candidate_native_success_cleanup_and_close_produces_a_valid_adopter_receipt() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let expected = super::identity("91");
        let identity = root.join("phase-identity.json");
        let receipts = root.join("phase-receipts.json");
        let acceptance = root.join("acceptance.json");
        fs::write(&identity, serde_json::to_vec(&expected).unwrap()).unwrap();
        fs::write(
            &acceptance,
            serde_json::to_vec(&json!({
                "schemaVersion": 1,
                "tag": expected.candidate.tag,
                "releasePublished": false,
                "stagedCandidate": true,
                "adopterAcceptance": "passed",
                "closeDecision": {"validated": true}
            }))
            .unwrap(),
        )
        .unwrap();
        for phase in [
            "prepare",
            "source_verification_build",
            "candidate_acceptance",
        ] {
            let evidence = root.join(format!("{phase}.json"));
            fs::write(
                &evidence,
                serde_json::to_vec(&json!({"phase": phase, "result": "passed"})).unwrap(),
            )
            .unwrap();
            let recorded = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["acceptance-record", "--scope", "candidate", "--identity"])
                .arg(&identity)
                .arg("--receipts")
                .arg(&receipts)
                .args(["--phase", phase, "--evidence"])
                .arg(&evidence));
            assert!(recorded.status.success(), "{phase}: {recorded:?}");
        }

        let finalized = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["record-adopter-cleanup", "--output"])
            .arg(root)
            .args([
                "--state",
                "passed",
                "--reason",
                "removed",
                "--removed",
                "--validated",
                "--target-path=",
                "--target-parent=",
                "--target-basename=",
                "--target-identity=",
                "--prior-state",
                "not_attempted",
                "--prior-reason=",
                "--finalize",
                "--close-ready",
            ])
            .env_remove("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE"));
        assert!(finalized.status.success(), "{finalized:?}");
        assert!(finalized.stdout.is_empty(), "{finalized:?}");
        assert!(finalized.stderr.is_empty(), "{finalized:?}");

        let acceptance_report = read(&acceptance);
        assert_eq!(acceptance_report["adopterAcceptance"], "passed");
        assert_eq!(acceptance_report["cleanupState"], "passed");
        assert_eq!(acceptance_report["cleanupError"], Value::Null);
        assert_eq!(acceptance_report["releasePublished"], false);
        let cleanup = read(&root.join("cleanup.json"));
        assert_eq!(cleanup["state"], "passed");
        assert_eq!(cleanup["removed"], true);
        assert_eq!(cleanup["validated"], true);
        let recorded = read(&receipts);
        for name in [
            "prepare",
            "source_verification_build",
            "candidate_acceptance",
            "close",
        ] {
            assert_eq!(phase(&recorded, name)["status"], "succeeded", "{name}");
            assert_eq!(phase(&recorded, name)["identityDigest"], expected.digest());
        }

        let checksums = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["staged-acceptance-checksums", "--directory"])
            .arg(root));
        assert!(checksums.status.success(), "{checksums:?}");

        let validated = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["validate-adopter-acceptance-receipt", "--receipt"])
            .arg(&acceptance)
            .args(["--phases"])
            .arg(&receipts)
            .args(["--tag", &expected.candidate.tag, "--kind", "install"]));
        assert!(validated.status.success(), "{validated:?}");
        assert!(validated.stdout.is_empty(), "{validated:?}");
        assert!(validated.stderr.is_empty(), "{validated:?}");
    }

    #[test]
    fn public_native_cleanup_finalization_preserves_public_scope_and_close_receipt() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let expected = super::identity("93");
        let identity = root.join("phase-identity.json");
        let receipts = root.join("phase-receipts.json");
        let acceptance = root.join("acceptance.json");
        fs::write(&identity, serde_json::to_vec(&expected).unwrap()).unwrap();
        fs::write(
            &acceptance,
            serde_json::to_vec(&json!({
                "schemaVersion": 1,
                "tag": expected.candidate.tag,
                "releasePublished": true,
                "stagedCandidate": false,
                "adopterAcceptance": "passed"
            }))
            .unwrap(),
        )
        .unwrap();
        super::PhaseReceiptStore::update_atomic(&receipts, &expected, |store| {
            for phase in [
                super::ReleasePhase::Prepare,
                super::ReleasePhase::SourceVerificationBuild,
                super::ReleasePhase::Publish,
                super::ReleasePhase::PublicAcceptance,
            ] {
                store.record_success(phase, 1, phase.as_str(), &identity)?;
            }
            Ok(())
        })
        .unwrap();

        let finalized = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["record-adopter-cleanup", "--output"])
            .arg(root)
            .args([
                "--scope",
                "public",
                "--state",
                "passed",
                "--reason",
                "removed",
                "--removed",
                "--validated",
                "--target-path=",
                "--target-parent=",
                "--target-basename=",
                "--target-identity=",
                "--prior-state",
                "not_attempted",
                "--prior-reason=",
                "--finalize",
                "--close-ready",
            ])
            .env_remove("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE"));
        assert!(finalized.status.success(), "{finalized:?}");
        let acceptance_report = read(&acceptance);
        assert_eq!(acceptance_report["adopterAcceptance"], "passed");
        assert_eq!(acceptance_report["cleanupState"], "passed");
        assert_eq!(acceptance_report["cleanupError"], Value::Null);
        assert_eq!(acceptance_report["releasePublished"], true);
        let cleanup = read(&root.join("cleanup.json"));
        assert_eq!(cleanup["state"], "passed");
        assert_eq!(cleanup["removed"], true);
        assert_eq!(cleanup["validated"], true);
        let recorded = read(&receipts);
        for name in [
            "prepare",
            "source_verification_build",
            "publish",
            "public_acceptance",
            "close",
        ] {
            assert_eq!(phase(&recorded, name)["status"], "succeeded", "{name}");
            assert_eq!(phase(&recorded, name)["identityDigest"], expected.digest());
        }
        let sums = fs::read_to_string(root.join("SHA256SUMS")).unwrap();
        let digest = format!("{:x}", Sha256::digest(fs::read(&receipts).unwrap()));
        assert!(
            sums.lines()
                .any(|line| line == format!("{digest}  phase-receipts.json"))
        );
    }

    #[test]
    fn native_cleanup_accepts_a_canonicalized_temporary_parent() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let parent = root.join("temporary-parent");
        let parent_alias = root.join("temporary-parent-alias");
        fs::create_dir(&parent).unwrap();
        symlink(&parent, &parent_alias).unwrap();
        let run_root = parent_alias.join("ai-cockpit-adopter-acceptance.fixture");
        fs::create_dir(&run_root).unwrap();
        fs::write(run_root.join("ordinary-fixture.txt"), "synthetic data\n").unwrap();
        let metadata = fs::symlink_metadata(&run_root).unwrap();
        let identity = format!("{}\t{}", metadata.dev(), metadata.ino());
        let cleaned = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["clean-adopter-run-root", "--parent"])
            .arg(&parent_alias)
            .arg("--root")
            .arg(&run_root)
            .arg("--device-inode")
            .arg(identity));
        assert!(cleaned.status.success(), "{cleaned:?}");
        assert_eq!(cleaned.stdout, b"removed\n");
        assert!(!run_root.exists());
    }

    #[test]
    fn adopter_result_summary_maps_steps_and_outcomes_to_the_receipt() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let steps = root.join("steps.jsonl");
        fs::write(
            &steps,
            concat!(
                "{\"name\":\"candidate-smoke\",\"state\":\"passed\"}\n",
                "{\"name\":\"work-item-verify\",\"state\":\"passed\"}\n"
            ),
        )
        .unwrap();
        let success_dir = root.join("success");
        fs::create_dir(&success_dir).unwrap();
        let success = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["summarize-adopter-result", "--output"])
            .arg(&success_dir)
            .arg("--steps-jsonl")
            .arg(&steps)
            .args([
                "--exit-code",
                "0",
                "--started-at",
                "2026-11-29T00:00:00Z",
                "--finished-at",
                "2026-11-29T00:00:01Z",
                "--repository",
                "fixture/adopter",
                "--tag",
                "v0.2.91",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--staged-candidate",
                "--rust-toolchain",
                "1.98.1",
                "--runtime-version",
                "0.2.91",
                "--runtime-digest",
                "sha256:runtime",
                "--repository-id",
                "sha256:adopter",
                "--source-repository-id",
                "sha256:source",
                "--close-decision-validated",
                "--close-decision-work-item",
                "adopter-close",
                "--close-decision-repository-id",
                "sha256:close-repository",
                "--close-decision-digest",
                "sha256:close-decision",
                "--close-decision-path",
                "work-items/adopter-close.close.json",
            ]));
        assert_eq!(success.status.code(), Some(0), "{success:?}");
        assert_eq!(success.stdout, b"written\n");
        assert!(success.stderr.is_empty(), "{success:?}");
        let success_report = read(&success_dir.join("acceptance.json"));
        assert_eq!(
            success_report,
            json!({
                "schemaVersion": 1,
                "startedAt": "2026-11-29T00:00:00Z",
                "finishedAt": "2026-11-29T00:00:01Z",
                "releasePublished": false,
                "stagedCandidate": true,
                "adopterAcceptance": "passed",
                "repository": "fixture/adopter",
                "tag": "v0.2.91",
                "target": "x86_64-unknown-linux-gnu",
                "rustToolchain": "1.98.1",
                "runtimeVersion": "0.2.91",
                "runtimeDigest": "sha256:runtime",
                "repositoryId": "sha256:adopter",
                "sourceRepositoryId": "sha256:source",
                "closeDecision": {
                    "validated": true,
                    "workItemId": "adopter-close",
                    "repositoryId": "sha256:close-repository",
                    "artifactPath": "work-items/adopter-close.close.json",
                    "digest": "sha256:close-decision"
                },
                "cleanupState": "pending",
                "cleanupError": null,
                "steps": [
                    {"name":"candidate-smoke","state":"passed"},
                    {"name":"work-item-verify","state":"passed"}
                ],
                "failureReason": null
            })
        );

        let failure_dir = root.join("failure");
        fs::create_dir(&failure_dir).unwrap();
        let failed_steps = root.join("failed-steps.jsonl");
        fs::write(
            &failed_steps,
            "{\"name\":\"candidate-smoke\",\"state\":\"failed\",\"reason\":\"runtime exited 29\"}\n",
        )
        .unwrap();
        let failure = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["summarize-adopter-result", "--output"])
            .arg(&failure_dir)
            .arg("--steps-jsonl")
            .arg(&failed_steps)
            .args([
                "--exit-code",
                "97",
                "--started-at",
                "2026-11-29T00:00:00Z",
                "--finished-at",
                "2026-11-29T00:00:01Z",
                "--repository",
                "fixture/adopter",
                "--tag",
                "v0.2.91",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--failure-reason",
                "candidate smoke failed",
            ]));
        assert_eq!(failure.status.code(), Some(97), "{failure:?}");
        assert_eq!(failure.stdout, b"written\n");
        let failure_report = read(&failure_dir.join("acceptance.json"));
        assert_eq!(failure_report["adopterAcceptance"], "failed");
        assert_eq!(failure_report["failureReason"], "candidate smoke failed");
        assert_eq!(failure_report["steps"][0]["state"], "failed");

        let invalid_steps = root.join("invalid-steps.jsonl");
        fs::write(&invalid_steps, "{not-json}\n").unwrap();
        let invalid_dir = root.join("invalid");
        fs::create_dir(&invalid_dir).unwrap();
        let invalid = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["summarize-adopter-result", "--output"])
            .arg(&invalid_dir)
            .arg("--steps-jsonl")
            .arg(invalid_steps)
            .args([
                "--exit-code",
                "0",
                "--started-at",
                "2026-11-29T00:00:00Z",
                "--finished-at",
                "2026-11-29T00:00:01Z",
                "--repository",
                "fixture/adopter",
                "--tag",
                "v0.2.91",
                "--target",
                "x86_64-unknown-linux-gnu",
            ]));
        assert_eq!(invalid.status.code(), Some(1), "{invalid:?}");
        assert!(invalid.stdout.is_empty(), "{invalid:?}");
        assert!(!invalid_dir.join("acceptance.json").exists());
    }

    #[test]
    fn local_adopter_scaffolds_before_runtime_failure_and_cleans_up() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let output_dir = root.join("output");
        let rustup = RecoveryRustupFixture::new(root);
        let output = run(&mut rustup.adopter(root, &repo, &candidate, &output_dir));
        rustup.assert_queried();
        assert!(!output.status.success(), "{output:?}");
        let report = read(&output_dir.join("acceptance.json"));
        let steps = report["steps"].as_array().unwrap();
        assert!(
            steps
                .iter()
                .any(|step| step["name"] == "adopter-scaffold" && step["state"] == "passed"),
            "{report}"
        );
        assert_eq!(report["failureReason"], "attach.json failed");
        assert_eq!(report["cleanupState"], "passed");
        assert_eq!(
            phase(
                &read(&output_dir.join("phase-receipts.json")),
                "candidate_acceptance"
            )["status"],
            "failed"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn native_install_resume_preserves_blocked_cleanup_evidence() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let output = root.join("output");
        fs::create_dir(&output).unwrap();
        let missing = run(adopter(root, &repo, &candidate, &output).arg("--resume"));
        assert_eq!(missing.status.code(), Some(1), "{missing:?}");
        assert_eq!(
            read(&output.join("phase-failure.json"))["failureCode"],
            "resume_identity_missing"
        );
        assert_eq!(read(&output.join("cleanup.json"))["state"], "passed");
        assert!(!output.join("phase-identity.json").exists());

        let target = root.join("ai-cockpit-adopter-acceptance.previous");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("retained.txt"), "ordinary prior output").unwrap();
        fs::write(output.join("phase-identity.json"), "{}").unwrap();
        fs::write(output.join("phase-receipts.json"), "{}").unwrap();
        fs::write(
            output.join("cleanup.json"),
            json!({
                "state": "failed",
                "target": {
                    "path": target,
                    "parent": root,
                    "basename": "ai-cockpit-adopter-acceptance.previous",
                    "deviceInode": "0\t0",
                },
            })
            .to_string(),
        )
        .unwrap();
        let blocked = run(adopter(root, &repo, &candidate, &output).arg("--resume"));
        assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
        assert_eq!(
            read(&output.join("phase-failure.json"))["failureCode"],
            "cleanup_target_unrecoverable"
        );
        let cleanup = read(&output.join("cleanup.json"));
        assert_eq!(cleanup["state"], "failed");
        assert_eq!(cleanup["validated"], false);
        assert_eq!(cleanup["removed"], false);
        assert_eq!(cleanup["priorTargetRecovery"]["state"], "blocked");
        assert_eq!(
            fs::read_to_string(target.join("retained.txt")).unwrap(),
            "ordinary prior output"
        );
        assert!(
            !output.join(".resume-cache").exists(),
            "blocked recovery reached asset preparation"
        );
        assert_eq!(
            fs::read_to_string(output.join("phase-receipts.json")).unwrap(),
            "{}"
        );
    }

    #[test]
    fn adopter_resume_reuses_prepare_and_preserves_cleanup_report() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (repo, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let output = root.join("output");
        let counter = root.join("counter");
        let rustup = RecoveryRustupFixture::new(root);
        let first = run(rustup
            .adopter(root, &repo, &candidate, &output)
            .env("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE", "prepare")
            .env("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER", &counter));
        assert_eq!(first.status.code(), Some(97), "{first:?}");
        rustup.assert_queried();
        let receipts = output.join("phase-receipts.json");
        let report = read(&receipts);
        let prepare = phase(&report, "prepare");
        let build = phase(&report, "source_verification_build");
        assert_eq!(build["status"], "failed");
        assert_eq!(build["failure"]["kind"], "runner");

        let second = run(rustup
            .adopter(root, &repo, &candidate, &output)
            .arg("--resume")
            .env("ACCEPTANCE_ATTEMPT", "2")
            .env(
                "AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE",
                "source_verification_build",
            )
            .env("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER", &counter));
        assert_eq!(second.status.code(), Some(97), "{second:?}");
        assert_eq!(fs::read_to_string(counter).unwrap().lines().count(), 1);
        let report = read(&receipts);
        assert_eq!(phase(&report, "prepare"), prepare);
        assert_eq!(
            phase(&report, "source_verification_build")["status"],
            "succeeded"
        );
        let acceptance = read(&output.join("acceptance.json"));
        assert_eq!(acceptance["adopterAcceptance"], "failed");
        assert_eq!(acceptance["cleanupState"], "passed");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_staged_finalization_preserves_report_exit_and_resume_receipt() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();

        let success_dir = root.join("report-success");
        fs::create_dir(&success_dir).unwrap();
        let success_steps = root.join("success-steps.jsonl");
        fs::write(
            &success_steps,
            "{\"name\":\"candidate-smoke\",\"state\":\"passed\"}\n",
        )
        .unwrap();
        let success = run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["summarize-adopter-result", "--output"])
            .arg(&success_dir)
            .arg("--steps-jsonl")
            .arg(&success_steps)
            .args([
                "--exit-code",
                "0",
                "--started-at",
                "2026-11-29T00:00:00Z",
                "--finished-at",
                "2026-11-29T00:00:01Z",
                "--repository",
                "fixture/isolated",
                "--tag",
                "v0.2.90",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--staged-candidate",
                "--write-initial-checksums",
            ]));
        assert_eq!(success.status.code(), Some(0), "{success:?}");
        let stage_result: Value = serde_json::from_slice(&success.stdout).unwrap();
        assert_eq!(stage_result["summaryResult"], "written");
        assert_eq!(stage_result["initialSumsStatus"], 0);
        let success_report = read(&success_dir.join("acceptance.json"));
        assert_eq!(success_report["adopterAcceptance"], "passed");
        assert_eq!(success_report["steps"][0]["state"], "passed");
        assert!(
            run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["staged-acceptance-checksums", "--directory"])
                .arg(&success_dir))
            .status
            .success()
        );

        let (repo, commit) = fixture_repository(root);
        let candidate = staged_candidate(root, &commit, native_adopter_target());
        let failure_output = root.join("runtime-failure");
        let rustup = RecoveryRustupFixture::new(root);
        let first = run(&mut rustup.adopter(root, &repo, &candidate, &failure_output));
        assert_eq!(first.status.code(), Some(99), "{first:?}");
        rustup.assert_queried();
        let first_report = read(&failure_output.join("acceptance.json"));
        assert_eq!(first_report["adopterAcceptance"], "failed");
        assert_eq!(first_report["failureReason"], "attach.json failed");
        assert_eq!(first_report["cleanupState"], "passed");
        assert_eq!(
            phase(
                &read(&failure_output.join("phase-receipts.json")),
                "candidate_acceptance"
            )["status"],
            "failed"
        );

        let mut resumed_command = rustup.adopter(root, &repo, &candidate, &failure_output);
        resumed_command
            .arg("--resume")
            .env("ACCEPTANCE_ATTEMPT", "2");
        let resumed = run(&mut resumed_command);
        assert_eq!(resumed.status.code(), Some(99), "{resumed:?}");
        let receipts = read(&failure_output.join("phase-receipts.json"));
        let resumed_phase = phase(&receipts, "candidate_acceptance");
        assert_eq!(resumed_phase["status"], "failed");
        assert_eq!(resumed_phase["attempt"], 2);
        let resumed_report = read(&failure_output.join("acceptance.json"));
        assert_eq!(resumed_report["adopterAcceptance"], "failed");
        assert_eq!(resumed_report["failureReason"], "attach.json failed");
        assert_eq!(resumed_report["cleanupState"], "passed");
        assert!(
            run(Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .args(["staged-acceptance-checksums", "--directory"])
                .arg(&failure_output))
            .status
            .success()
        );
    }

    #[test]
    fn adopter_scoped_cli_reuses_bound_receipts_and_rejects_changes() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let expected = root.join("identity.json");
        let changed = root.join("changed.json");
        fs::write(&expected, serde_json::to_vec(&identity("90")).unwrap()).unwrap();
        fs::write(&changed, serde_json::to_vec(&identity("91")).unwrap()).unwrap();
        let binary = env!("CARGO_BIN_EXE_cockpit-release");
        for (scope, completed) in [
            ("candidate", &["candidate_acceptance"][..]),
            ("public", &["publish", "public_acceptance"][..]),
        ] {
            let receipts = root.join(format!("{scope}-receipts.json"));
            let plan = root.join(format!("{scope}-plan.json"));
            let record = |phase: &str, evidence: &Path| {
                let mut command = Command::new(binary);
                command
                    .args(["acceptance-record", "--scope", scope, "--identity"])
                    .arg(&expected)
                    .arg("--receipts")
                    .arg(&receipts)
                    .args(["--phase", phase, "--evidence"])
                    .arg(evidence);
                command
            };
            let plan_for = |identity: &Path| {
                let mut command = Command::new(binary);
                command
                    .args(["acceptance-plan", "--scope", scope, "--identity"])
                    .arg(identity)
                    .arg("--receipts")
                    .arg(&receipts)
                    .arg("--output")
                    .arg(&plan);
                command
            };
            for phase in ["prepare", "source_verification_build"]
                .into_iter()
                .chain(completed.iter().copied())
                .chain(["close"])
            {
                let evidence = root.join(format!("{scope}-{phase}.json"));
                fs::write(&evidence, json!({"scope":scope,"phase":phase}).to_string()).unwrap();
                if phase == "close" {
                    success(&mut plan_for(&expected));
                    let current = read(&plan);
                    let actions = current["actions"].as_array().unwrap();
                    for phase in completed {
                        assert!(
                            actions
                                .iter()
                                .any(|action| action["phase"] == *phase
                                    && action["action"] == "reuse")
                        );
                    }
                    assert!(
                        actions
                            .iter()
                            .any(|action| action["phase"] == "close" && action["action"] == "run")
                    );
                }
                success(&mut record(phase, &evidence));
            }
            assert_eq!(phase(&read(&receipts), "close")["status"], "succeeded");
            success(&mut plan_for(&expected));
            assert!(
                read(&plan)["actions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|action| action["phase"] == "close" && action["action"] == "reuse")
            );

            let before = fs::read(&receipts).unwrap();
            let different = root.join("different-evidence.json");
            fs::write(&different, r#"{"changed":true}"#).unwrap();
            assert!(!run(&mut record(completed[0], &different)).status.success());
            assert!(!run(&mut plan_for(&changed)).status.success());
            assert_eq!(fs::read(&receipts).unwrap(), before);
        }
    }

    fn archive_fixture(root: &Path, archive: &Path) {
        fn append(writer: &mut zip::ZipWriter<fs::File>, root: &Path, directory: &Path) {
            use std::io::Write;
            for entry in fs::read_dir(directory).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    append(writer, root, &path);
                } else {
                    assert!(entry.file_type().unwrap().is_file());
                    writer
                        .start_file(
                            path.strip_prefix(root).unwrap().to_str().unwrap(),
                            zip::write::SimpleFileOptions::default(),
                        )
                        .unwrap();
                    writer.write_all(&fs::read(path).unwrap()).unwrap();
                }
            }
        }
        let mut writer = zip::ZipWriter::new(fs::File::create(archive).unwrap());
        append(&mut writer, root, root);
        writer.finish().unwrap();
    }

    #[test]
    fn adopter_restore_accepts_bound_local_archive_and_rejects_corrupt_bytes() {
        check_artifact_restore(false);
    }

    #[test]
    fn adopter_upgrade_restore_binds_paginated_artifact_attempt_and_previous_cache() {
        check_artifact_restore(true);
    }

    fn check_artifact_restore(upgrade: bool) {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let commit = "a".repeat(40);
        let head = "b".repeat(40);
        let candidate = staged_candidate(root, &commit, "x86_64-unknown-linux-gnu");
        let manifest_path = candidate.join("release-manifest.json");
        let manifest = read(&manifest_path);
        let archive_name = manifest["artifacts"][0]["archive"]["filename"]
            .as_str()
            .unwrap();
        let archive_digest = manifest["artifacts"][0]["archive"]["sha256"]
            .as_str()
            .unwrap();
        let bundle = root.join("attempt-one");
        let cache = bundle.join(".resume-cache");
        fs::create_dir_all(&cache).unwrap();
        let (stage, artifact_prefix, prefix, previous_tag) = if upgrade {
            (
                "staged_adopter_upgrade_acceptance",
                "staged-adopter-upgrade",
                "to-",
                Some("v0.2.89"),
            )
        } else {
            (
                "staged_adopter_acceptance",
                "staged-adopter-acceptance",
                "",
                None,
            )
        };
        let provider_job = "staged_adopter_acceptance";
        let cached_archive = format!("{prefix}{archive_name}");
        for name in [archive_name, "release-manifest.json", "SHA256SUMS"] {
            fs::copy(candidate.join(name), cache.join(format!("{prefix}{name}"))).unwrap();
        }
        let mut expected = identity("90");
        expected.source.commit = commit.clone();
        expected.candidate.manifest_digest = format!(
            "sha256:{:x}",
            Sha256::digest(fs::read(&manifest_path).unwrap())
        );
        expected.candidate.assets = [(archive_name.to_owned(), archive_digest.to_owned())].into();
        expected.previous = previous_tag.map(|tag| {
            let archive = format!("ai-cockpit-{tag}-x86_64-unknown-linux-gnu.tar.gz");
            let bytes = b"isolated previous artifact";
            let digest = format!("{:x}", Sha256::digest(bytes));
            let manifest = json!({
                "tag":tag,"version":"0.2.89","artifacts":[{"target":"x86_64-unknown-linux-gnu","archive":{"filename":archive,"sha256":digest}}]
            }).to_string();
            fs::write(cache.join(format!("from-{archive}")), bytes).unwrap();
            fs::write(cache.join("from-release-manifest.json"), &manifest).unwrap();
            fs::write(cache.join("from-SHA256SUMS"), format!("{digest}  {archive}\n")).unwrap();
            cockpit_release::acceptance::ArtifactIdentity {
                tag: tag.into(),
                version: "0.2.89".into(),
                manifest_digest: format!("sha256:{:x}", Sha256::digest(manifest.as_bytes())),
                assets: [(archive, digest)].into(),
            }
        });
        let identity_path = bundle.join("phase-identity.json");
        let receipts = bundle.join("phase-receipts.json");
        let evidence = bundle.join("prepare.json");
        fs::write(&identity_path, serde_json::to_vec(&expected).unwrap()).unwrap();
        fs::write(&evidence, br#"{"fixture":"isolated prepare"}"#).unwrap();
        fs::write(
            bundle.join("acceptance.json"),
            br#"{"adopterAcceptance":"failed"}"#,
        )
        .unwrap();
        let binary = env!("CARGO_BIN_EXE_cockpit-release");
        success(
            Command::new(binary)
                .args(["acceptance-record", "--scope", "candidate", "--identity"])
                .arg(&identity_path)
                .arg("--receipts")
                .arg(&receipts)
                .args(["--phase", "prepare", "--evidence"])
                .arg(&evidence),
        );

        let runner = root.join("runner-temp");
        let tools = root.join("tools");
        fs::create_dir(&runner).unwrap();
        fs::create_dir(&tools).unwrap();
        let zip = root.join("prior-attempt.zip");
        let artifacts = root.join("artifacts.json");
        let artifact_name = format!("{artifact_prefix}-173-1");
        let artifact = json!({"id":44,"name":artifact_name,"expired":false,"size_in_bytes":1,
                              "workflow_run":{"id":173,"head_sha":head}});
        let first_page = json!({"total_count":2,"items":[{"id":43,"name":"unrelated-artifact"}]});
        let final_page = json!({"total_count":2,"items":[artifact]});
        let pages = format!("{first_page}\n{final_page}\n");
        fs::write(&artifacts, &pages).unwrap();
        let jobs = root.join("jobs.json");
        let job_pages = format!(
            "{}\n{}\n",
            json!({"total_count":2,"items":[{"id":1,"name":"unrelated"}]}),
            json!({"total_count":2,"items":[{"id":2,"name":provider_job,"run_id":173,"head_sha":head,
                    "status":"completed","conclusion":"skipped","steps":[]}]})
        );
        fs::write(&jobs, &job_pages).unwrap();

        executable(
            &tools.join("gh"),
            r##"
        use std::{env, fs::File, io::{self, BufRead, BufReader, Write}, process::ExitCode};

        fn emit_pages(mode: &str, fixture: &str, failure: &str) -> io::Result<ExitCode> {
            if failure == mode {
                return Ok(ExitCode::from(75));
            }
            let file = File::open(env::var_os(fixture).expect("pagination fixture path"))?;
            let mut stdout = io::stdout().lock();
            if failure == format!("{mode}-page2") {
                let mut first = Vec::new();
                BufReader::new(file).read_until(b'\n', &mut first)?;
                stdout.write_all(&first)?;
                return Ok(ExitCode::from(76));
            }
            io::copy(&mut BufReader::new(file), &mut stdout)?;
            Ok(ExitCode::SUCCESS)
        }

        fn main() -> io::Result<ExitCode> {
            let args: Vec<_> = env::args().skip(1).collect();
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            let failure = env::var("FIXTURE_FAIL").unwrap_or_default();
            match args.as_slice() {
                ["api", "--paginate", endpoint, ..] => {
                    let previous = env::var("FIXTURE_PREVIOUS_ATTEMPT").expect("prior attempt");
                    let prefix = env::var("FIXTURE_ARTIFACT_PREFIX").expect("artifact prefix");
                    let base = "repos/fixture/isolated/actions/runs/173";
                    if *endpoint == format!("{base}/attempts/{previous}/jobs?per_page=100") {
                        emit_pages("jobs", "FIXTURE_JOBS", &failure)
                    } else if *endpoint == format!("{base}/artifacts?per_page=100&name={prefix}-173-{previous}") {
                        emit_pages("artifacts", "FIXTURE_ARTIFACTS", &failure)
                    } else {
                        Ok(ExitCode::from(81))
                    }
                }
                ["api", "repos/fixture/isolated/actions/artifacts/44/zip", ..] if failure != "download" => {
                    let mut zip = File::open(env::var_os("FIXTURE_ZIP").expect("artifact fixture path"))?;
                    io::copy(&mut zip, &mut io::stdout().lock())?;
                    Ok(ExitCode::SUCCESS)
                }
                _ => Ok(ExitCode::from(1)),
            }
        }
            "##,
        );
        add_local_tool(&tools, "git");
        let workflow_output = root.join("github-output");
        let invoke = |verb: &str, attempt: &str, destination: &Path| {
            let mut command = Command::new(binary);
            command
                .args([
                    "staged-attempt-artifact",
                    verb,
                    "--stage",
                    stage,
                    "--output",
                ])
                .arg(destination)
                .env("PATH", &tools)
                .env("GIT_ALLOW_PROTOCOL", "")
                .env("COCKPIT_RELEASE_BIN", binary)
                .env("GITHUB_REPOSITORY", "fixture/isolated")
                .env("GITHUB_RUN_ID", "173")
                .env("GITHUB_RUN_ATTEMPT", attempt)
                .env("GITHUB_SHA", &head)
                .env("GITHUB_WORKSPACE", root)
                .env("GITHUB_OUTPUT", &workflow_output)
                .env("RELEASE_PLAN_DIGEST", format!("sha256:{}", "c".repeat(64)))
                .env("RELEASE_SOURCE_REVISION", &commit)
                .env("TO_TAG", "v0.2.90")
                .env_remove("FROM_TAG")
                .env("GH_TOKEN", "fixture-only")
                .env("RUNNER_TEMP", &runner)
                .env("CANDIDATE_DIR", &candidate)
                .env_remove("FIXTURE_FAIL")
                .env("FIXTURE_JOBS", &jobs)
                .env("FIXTURE_ARTIFACT_PREFIX", artifact_prefix)
                .env(
                    "FIXTURE_PREVIOUS_ATTEMPT",
                    (attempt.parse::<u32>().unwrap() - 1).to_string(),
                )
                .env("FIXTURE_ARTIFACTS", &artifacts)
                .env("FIXTURE_ZIP", &zip);
            if let Some(tag) = previous_tag {
                command.env("FROM_TAG", tag);
            }
            command
        };
        success(&mut invoke("seal", "1", &bundle));
        assert_eq!(read(&bundle.join("phase-binding.json"))["state"], "ready");
        archive_fixture(&bundle, &zip);

        let restored = root.join("restored");
        success(&mut invoke("restore", "2", &restored));
        assert_eq!(
            fs::read_to_string(&workflow_output).unwrap(),
            "resume=true\n"
        );
        for path in [
            Path::new("phase-receipts.json"),
            Path::new("prepare.json"),
            Path::new(".resume-cache").join(&cached_archive).as_path(),
        ] {
            assert_eq!(
                fs::read(restored.join(path)).unwrap(),
                fs::read(bundle.join(path)).unwrap()
            );
        }

        let reject = |label: &str, output: Output, expected: &str| {
            let path = root.join(label);
            assert!(!output.status.success(), "{label}: {output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(expected),
                "{label}: {output:?}"
            );
            assert!(fs::read_dir(path).unwrap().next().is_none(), "{label}");
            assert!(fs::read(&workflow_output).unwrap().is_empty(), "{label}");
        };
        let reject_restore = |label: &str, expected: &str| {
            reject(
                label,
                run(&mut invoke("restore", "2", &root.join(label))),
                expected,
            );
        };

        fs::write(&workflow_output, b"").unwrap();
        fs::write(&artifacts, br#"{"total_count":0,"items":[]}"#).unwrap();
        let skipped = json!({"id":2,"name":provider_job,"run_id":173,"head_sha":head,
                     "status":"completed","conclusion":"skipped","steps":[]});
        let job_page =
            |rows: Vec<Value>| json!({"total_count":rows.len(),"items":rows}).to_string();
        for (name, rows) in [
            ("empty", vec![]),
            ("unrelated", vec![json!({"id":1,"name":"unrelated"})]),
        ] {
            fs::write(&jobs, job_page(rows)).unwrap();
            reject_restore(
                name,
                "no stage job record; cannot establish that the stage was skipped",
            );
        }
        for (label, field, value) in [
            ("missing-run-id", "run_id", None),
            ("wrong-run-id", "run_id", Some(json!(174))),
            ("missing-head", "head_sha", None),
            ("wrong-head", "head_sha", Some(json!("f".repeat(40)))),
            ("wrong-job-attempt", "run_attempt", Some(json!(2))),
        ] {
            let mut job = skipped.clone();
            let object = job.as_object_mut().unwrap();
            if let Some(value) = value {
                object.insert(field.into(), value);
            } else {
                object.remove(field);
            }
            fs::write(&jobs, job_page(vec![job])).unwrap();
            reject_restore(label, "stage job identity is missing or mismatched");
        }

        let mut duplicate = skipped.clone();
        duplicate["id"] = json!(3);
        fs::write(
            &jobs,
            format!(
                "{}\n{}\n",
                json!({"total_count":3,"items":[{"id":1,"name":"unrelated"}]}),
                json!({"total_count":3,"items":[skipped,duplicate]})
            ),
        )
        .unwrap();
        reject_restore("duplicate-jobs", "duplicate stage jobs");

        let mut executed = skipped.clone();
        executed["conclusion"] = json!("failure");
        executed["steps"] =
            json!([{"name":"Run acceptance","status":"completed","conclusion":"failure"}]);
        fs::write(&jobs, job_page(vec![executed])).unwrap();
        reject_restore(
            "ran-without-artifact",
            "stage ran, was not conclusively skipped",
        );

        let fresh = root.join("fresh-after-skipped-attempt");
        fs::write(&jobs, &job_pages).unwrap();
        success(&mut invoke("restore", "2", &fresh));
        assert_eq!(
            fs::read_to_string(&workflow_output).unwrap(),
            "resume=false\n"
        );
        assert!(fs::read_dir(&fresh).unwrap().next().is_none());
        fs::write(&workflow_output, b"").unwrap();
        reject(
            "missing-after-first",
            run(&mut invoke(
                "restore",
                "3",
                &root.join("missing-after-first"),
            )),
            "missing exact prior-attempt artifact after attempt 1; earlier attempts are not searched",
        );

        fs::write(&artifacts, &pages).unwrap();
        for (mode, expected) in [
            ("jobs", "exact prior-attempt jobs API query failed"),
            (
                "jobs-page2",
                "exact prior-attempt jobs API query failed or returned incomplete pagination",
            ),
            (
                "artifacts-page2",
                "prior-run artifact API query failed or returned incomplete pagination",
            ),
            (
                "download",
                "exact prior-attempt artifact download by ID failed",
            ),
        ] {
            reject(
                mode,
                run(invoke("restore", "2", &root.join(mode)).env("FIXTURE_FAIL", mode)),
                expected,
            );
        }
        for (label, changed, expected) in [
            (
                "expired",
                {
                    let mut row = artifact.clone();
                    row["expired"] = json!(true);
                    vec![row]
                },
                "exact artifact is expired or belongs to a different workflow run/head",
            ),
            (
                "duplicate-artifacts",
                vec![artifact.clone(), artifact.clone()],
                "more than one artifact matches the exact prior-attempt name",
            ),
        ] {
            let count = 1 + changed.len();
            fs::write(
                &artifacts,
                format!(
                    "{}\n{}\n",
                    json!({"total_count":count,"items":[{"id":43,"name":"unrelated-artifact"}]}),
                    json!({"total_count":count,"items":changed})
                ),
            )
            .unwrap();
            reject_restore(label, expected);
        }
        fs::write(&artifacts, &pages).unwrap();
        reject(
            "wrong-plan",
            run(invoke("restore", "2", &root.join("wrong-plan"))
                .env("RELEASE_PLAN_DIGEST", format!("sha256:{}", "d".repeat(64)))),
            "artifact phase binding does not match this run, stage, workflow head, plan, source, or prior attempt",
        );

        {
            use std::io::Write;
            let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
            writer
                .start_file("../escaped", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer
                .write_all(b"isolated extractor boundary fixture")
                .unwrap();
            writer.finish().unwrap();
        }
        reject_restore(
            "unsafe-path",
            "artifact archive is invalid or unsafe to extract",
        );
        assert!(!runner.join("escaped").exists());

        let candidate_cache = cache.join(&cached_archive);
        let original_candidate = fs::read(&candidate_cache).unwrap();
        fs::write(&candidate_cache, b"modified candidate archive").unwrap();
        archive_fixture(&bundle, &zip);
        reject_restore(
            "tampered-candidate",
            "artifact checksum set is missing, unsafe, incomplete, or invalid",
        );
        fs::write(candidate_cache, original_candidate).unwrap();

        let original_identity = fs::read(&identity_path).unwrap();
        let original_receipts = fs::read(&receipts).unwrap();
        for key in ["candidate", "previous"] {
            let mut altered = read(&identity_path);
            let Some(assets) = altered[key]["assets"].as_object_mut() else {
                continue;
            };
            *assets.values_mut().next().unwrap() = json!("0".repeat(64));
            fs::write(&identity_path, serde_json::to_vec(&altered).unwrap()).unwrap();
            let failed = run(&mut invoke("seal", "1", &bundle));
            assert!(!failed.status.success(), "{key}: {failed:?}");
            assert_eq!(read(&bundle.join("phase-binding.json"))["state"], "invalid");
            assert_eq!(fs::read(&receipts).unwrap(), original_receipts);
            fs::write(&identity_path, &original_identity).unwrap();
            success(&mut invoke("seal", "1", &bundle));
        }
        archive_fixture(&bundle, &zip);

        if upgrade {
            let previous = expected.previous.as_ref().unwrap();
            let name = previous.assets.keys().next().unwrap();
            let prior_cache = format!(".resume-cache/from-{name}");
            for path in [
                prior_cache.as_str(),
                ".resume-cache/from-release-manifest.json",
                ".resume-cache/from-SHA256SUMS",
            ] {
                assert_eq!(
                    fs::read(restored.join(path)).unwrap(),
                    fs::read(bundle.join(path)).unwrap()
                );
            }

            fs::write(&artifacts, format!("{first_page}\n")).unwrap();
            reject(
                "missing-page",
                run(&mut invoke("restore", "2", &root.join("missing-page"))),
                "prior-run artifact API query failed or returned incomplete pagination",
            );
            fs::write(&artifacts, &pages).unwrap();

            let wrong_attempt_artifact = json!({
                "total_count":2,"items":[{"id":44,"name":format!("{artifact_prefix}-173-2"),
                  "expired":false,"size_in_bytes":1,"workflow_run":{"id":173,"head_sha":head}}]
            });
            fs::write(
                &artifacts,
                format!("{first_page}\n{wrong_attempt_artifact}\n"),
            )
            .unwrap();
            reject(
                "wrong-attempt",
                run(&mut invoke("restore", "3", &root.join("wrong-attempt"))),
                "artifact phase binding does not match this run, stage, workflow head, plan, source, or prior attempt",
            );
            fs::write(&artifacts, &pages).unwrap();

            let modified = b"modified isolated previous archive";
            fs::write(bundle.join(&prior_cache), modified).unwrap();
            let sums_path = bundle.join("SHA256SUMS");
            let sums = fs::read_to_string(&sums_path).unwrap();
            let mut replaced = 0;
            let updated = sums
                .lines()
                .map(|line| {
                    if line
                        .split_once("  ")
                        .is_some_and(|(_, path)| path == prior_cache)
                    {
                        replaced += 1;
                        format!("{:x}  {prior_cache}\n", Sha256::digest(modified))
                    } else {
                        format!("{line}\n")
                    }
                })
                .collect::<String>();
            assert_eq!(replaced, 1);
            fs::write(sums_path, updated).unwrap();
            archive_fixture(&bundle, &zip);
            reject(
                "wrong-previous",
                run(&mut invoke("restore", "2", &root.join("wrong-previous"))),
                "artifact cached previous Release does not match its acceptance identity",
            );
            let no_previous = root.join("no-previous-release");
            fs::create_dir(&no_previous).unwrap();
            let acceptance = json!({"schemaVersion":1,"releasePublished":false,"stagedCandidate":true,
                "adopterAcceptance":"not_applicable","fromTag":null,"toTag":"v0.2.90",
                "target":"x86_64-unknown-linux-gnu","reason":"no previous published Release in fixture"});
            fs::write(no_previous.join("acceptance.json"), acceptance.to_string()).unwrap();
            success(invoke("seal", "1", &no_previous).env_remove("FROM_TAG"));
            assert_eq!(
                read(&no_previous.join("phase-binding.json"))["state"],
                "not_applicable"
            );
            archive_fixture(&no_previous, &zip);
            let restored = root.join("restored-no-previous");
            success(invoke("restore", "2", &restored).env_remove("FROM_TAG"));
            assert_eq!(
                fs::read_to_string(&workflow_output).unwrap(),
                "resume=true\n"
            );
            assert_eq!(read(&restored.join("acceptance.json")), acceptance);
            assert!(!restored.join("phase-receipts.json").exists());
            return;
        }

        fs::write(&workflow_output, b"").unwrap();
        fs::write(&zip, b"corrupt ZIP bytes").unwrap();
        let rejected = root.join("rejected-zip");
        let output = run(&mut invoke("restore", "2", &rejected));
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("artifact archive is invalid or unsafe to extract"),
            "{output:?}"
        );
        assert_eq!(fs::read_dir(&rejected).unwrap().count(), 0);
        assert!(fs::read(&workflow_output).unwrap().is_empty());

        fs::write(cache.join(archive_name), b"modified cached artifact").unwrap();
        archive_fixture(&bundle, &zip);
        let rejected = root.join("rejected-cache");
        let output = run(&mut invoke("restore", "2", &rejected));
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("artifact checksum set is missing, unsafe, incomplete, or invalid"),
            "{output:?}"
        );
        assert!(fs::read_dir(&rejected).unwrap().next().is_none());
        assert!(fs::read(&workflow_output).unwrap().is_empty());
    }
}
