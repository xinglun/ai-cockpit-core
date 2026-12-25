use super::*;

use serde_json::json;
use std::cell::Cell;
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
    crate::start_work_item_with_options(
        root,
        ID,
        "create a historical protected fixture",
        "retain an immutable owner-reviewed archive",
        &["src/**".into()],
        &crate::WorkItemStartOptions {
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
                    "reopen_archived_work_item",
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
    crate::record_work_item_governance_controls_with_runtime(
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
    crate::checkpoint_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    verify_current_source(root, &runtime, &caller);
    crate::finish_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    crate::archive_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    (directory, caller)
}

fn verify_current_source(
    root: &Path,
    runtime: &RuntimeContext,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let launches = Arc::new(AtomicUsize::new(0));
    let observer_launches = Arc::clone(&launches);
    let request =
        crate::declared_verification_fixture::declared_verification_request(root, ID, runtime);
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    let permit = crate::check_declared_verification_preconditions(
        crate::DeclaredVerificationPreflightInput {
            purpose: crate::DeclaredVerificationPurpose::Execute,
            root,
            work_item_id: ID,
            runtime,
            snapshot: &snapshot,
            caller: Some(caller),
        },
        std::slice::from_ref(&request),
    )
    .unwrap_or_else(|refusal| panic!("fixture preflight refused: {}", refusal.error))
    .freeze()
    .unwrap();
    let run = crate::execute_verification_command(crate::VerificationCommandExecutionInput {
        root,
        request: &request,
        runtime,
        caller: Some(caller),
        frozen_plan: &permit,
        mode: crate::VerificationCommandExecutionMode::TaskAuthorized,
        process_observer: move |_: &str, _: u32, started: bool| {
            if started {
                observer_launches.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        },
    })
    .into_result()
    .unwrap();
    assert!(run.receipt.passed);
    crate::record_verification_with_caller(
        root,
        ID,
        &serde_json::to_value(run.receipt).unwrap(),
        runtime,
        &run.final_snapshot,
        Some(caller),
    )
    .unwrap();
    assert_eq!(
        launches.load(Ordering::Relaxed),
        1,
        "one actual native verification child"
    );
}

struct Fixture<'a> {
    destination: DelegatedReopenDestination,
    finish: String,
    identity_calls: Cell<usize>,
    calls: Cell<usize>,
    run: Cell<u16>,
    state: Cell<DelegatedReopenRunState>,
    provider_failure: Cell<Option<DelegatedObservationUnavailable>>,
    remote_mismatch: Cell<bool>,
    mismatched_head: Cell<bool>,
    wrong_selector: Cell<bool>,
    wrong_project: Cell<bool>,
    previous_failed: Cell<bool>,
    stale_authority: Cell<bool>,
    uncertain_default: Cell<bool>,
    merged_default: Cell<bool>,
    during_read: Cell<Option<&'a dyn Fn()>>,
}
impl<'a> Fixture<'a> {
    fn new(destination: DelegatedReopenDestination, finish: String) -> Self {
        Self {
            destination,
            finish,
            identity_calls: Cell::new(0),
            calls: Cell::new(0),
            run: Cell::new(1),
            state: Cell::new(DelegatedReopenRunState::Failed),
            provider_failure: Cell::new(None),
            remote_mismatch: Cell::new(false),
            mismatched_head: Cell::new(false),
            wrong_selector: Cell::new(false),
            wrong_project: Cell::new(false),
            previous_failed: Cell::new(false),
            stale_authority: Cell::new(false),
            uncertain_default: Cell::new(false),
            merged_default: Cell::new(false),
            during_read: Cell::new(None),
        }
    }
}

impl DelegatedReopenObservationPort for Fixture<'_> {
    fn configured_destination(&self) -> &DelegatedReopenDestination {
        &self.destination
    }

    fn identify_destination(
        &self,
    ) -> Result<DelegatedReopenDestination, DelegatedObservationUnavailable> {
        self.identity_calls.set(self.identity_calls.get() + 1);
        if let Some(failure) = self.provider_failure.get() {
            return Err(failure);
        }
        let mut result = self.destination.clone();
        if self.remote_mismatch.get() {
            result.provider_repository_id = "different-id".into();
        }
        Ok(result)
    }

    fn observe(
        &self,
        subject: &DelegatedReopenTargetIntent,
    ) -> Result<DelegatedReopenObservation, DelegatedObservationUnavailable> {
        assert_eq!(subject.destination(), self.destination);
        self.calls.set(self.calls.get() + 1);
        if let Some(hook) = self.during_read.take() {
            hook();
        }
        let run = self.run.get();
        let latest = DelegatedReopenRun {
            provider_repository_id: if self.wrong_project.get() {
                "wrong-project".into()
            } else {
                subject.provider_repository_id.clone()
            },
            selector: if self.wrong_selector.get() {
                "unrelated-pipeline".into()
            } else {
                subject.ci_selector.clone()
            },
            run_id: run.to_string(),
            sequence: u64::from(run),
            attempt: if self.previous_failed.get() { 2 } else { 1 },
            head: if self.mismatched_head.get() {
                self.finish.clone()
            } else {
                subject.archive_head.clone()
            },
            state: self.state.get(),
        };
        let authoritative_attempt = DelegatedReopenAttempt {
            run_id: latest.run_id.clone(),
            sequence: latest.sequence,
            attempt: if self.stale_authority.get() {
                1
            } else {
                latest.attempt
            },
        };
        let runs = if self.previous_failed.get() {
            vec![
                DelegatedReopenRun {
                    attempt: 1,
                    state: DelegatedReopenRunState::Failed,
                    ..latest.clone()
                },
                latest,
            ]
        } else {
            vec![latest]
        };
        Ok(DelegatedReopenObservation {
            destination: self.destination.clone(),
            archive_head: subject.archive_head.clone(),
            release_tag: subject.release_tag.clone(),
            base_commit: self.finish.clone(),
            same_project_default_tip: if self.uncertain_default.get() {
                None
            } else if self.merged_default.get() {
                Some(subject.archive_head.clone())
            } else {
                Some(self.finish.clone())
            },
            tag_commit: Some(self.finish.clone()),
            release_absent: true,
            complete_ci: true,
            authoritative_attempt,
            runs,
        })
    }
}

#[test]
fn strict_delegated_reopen_neutral_target_exact_resume_and_drift() {
    strict_delegated_reopen_fixture(ReopenFixture::Readback);
}

#[test]
fn modern_reopened_finish_recovers_after_required_verification() {
    const CHILD: &str = "COCKPIT_TEST_MODERN_REOPEN_FINISH_EXIT";
    if std::env::var_os(CHILD).is_some() {
        let root = std::env::current_dir().unwrap();
        let caller = cockpit_protocol::TaskAuthorizationCaller {
            schema_version: 1,
            actor: "agent:fixture".into(),
            authority_source: "conversation:fixture".into(),
            assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
        };
        crate::lifecycle_lock_guard::ordinary_finish::EXIT_BEFORE_SUMMARY
            .with(|value| value.set(true));
        crate::finish_work_item_with_caller(&root, ID, &runtime(), Some(&caller)).unwrap();
        panic!("child did not reach the new finish publication");
    }
    strict_delegated_reopen_fixture(ReopenFixture::Finish);
}

#[test]
fn strict_reopen_preserves_archive_when_captured_artifact_changes_after_final_readback() {
    strict_delegated_reopen_fixture(ReopenFixture::LateArtifactChange);
}

#[derive(PartialEq, Eq)]
enum ReopenFixture {
    Readback,
    Finish,
    LateArtifactChange,
}

fn strict_delegated_reopen_fixture(test_case: ReopenFixture) {
    let (directory, caller) = protected_archive();
    let root = directory.path();
    let finish = git(root, &["rev-parse", "HEAD"]);
    let runtime = runtime();
    fs::write(
        root.join(".ai/policy.json"),
        serde_json::to_vec_pretty(&json!({
            "schemaVersion":1, "project":{"policyId":"strict-reopen", "layer":"project", "rules":[{
                "operation":cockpit_protocol::REOPEN_ARCHIVED_WORK_ITEM_ACTION,
                "approvalMode":"no_human_approval_for_low_risk",
                "requiredEvidence":[cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE]
            }]}
        }))
        .unwrap(),
    )
    .unwrap();
    let delegation = json!({
        "schemaVersion":1,"decisionId":"work-item-reopen-delegation",
        "repositoryId":repository_id(root),"workItemId":ID,
        "releaseTag":"v1.1.3", "triggers":["hosted_ci_failure"],"maxReopens":1,
        "expiresAt":(chrono::Utc::now() + chrono::Duration::hours(3)).to_rfc3339(),
        "actor":"human:fixture","authoritySource":"conversation:fixture", "reason":"allow exact synthetic target",
        "decidedAt":(chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339(),
        "runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest
    });
    let recorded = record_reopen_delegation(root, ID, &delegation, &runtime).unwrap();
    git(root, &["add", "-f", "--", ".ai"]);
    git(root, &["commit", "-q", "-m", "archive with native review"]);
    let fixture = Fixture::new(
        DelegatedReopenDestination {
            target: TaskAuthorizationTarget {
                provider: "synthetic_gitlab".into(),
                repository: "group/subgroup/project".into(),
                base_branch: "stable/next".into(),
            },
            provider_origin: "https://synthetic.example.invalid".into(),
            provider_repository_id: "gitlab-project-42".into(),
            ci_selector: "project-required/pipeline".into(),
        },
        finish,
    );
    assert!(git(root, &["remote"]).is_empty());
    let target = DelegatedReopenTargetIntent {
        schema_version: 1,
        kind: DelegatedReopenTargetKind::DelegatedReopenTarget,
        work_item_id: ID.into(),
        repository_id: repository_id(root).to_string(),
        archive_head: git(root, &["rev-parse", "HEAD"]),
        delegated_actor: caller.actor.clone(),
        target: fixture.destination.target.clone(),
        provider_origin: fixture.destination.provider_origin.clone(),
        provider_repository_id: fixture.destination.provider_repository_id.clone(),
        ci_selector: fixture.destination.ci_selector.clone(),
        release_tag: "v1.1.3".into(),
        delegation_digest: recorded["delegationDigest"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
    };
    let request = json!({"operation":"reopen","input":target});
    let controls = |value: Value| {
        record_work_item_governance_controls_with_caller(root, ID, &value, &runtime, Some(&caller))
    };
    let decide = |plan: &Value, decision: &str| {
        let mut payload = json!({
            "schemaVersion":1,"request":plan["request"],"bindingDigest":plan["bindingDigest"],
            "decision":decision,"recordedBy":"human:fixture","reason":"explicit exact local consent"
        });
        if decision == "approve" {
            payload["expiresAt"] =
                json!((chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339());
        }
        controls(json!({"archivedRecoveryDecision":payload})).unwrap();
    };
    let prepare = |provider: Option<&dyn DelegatedReopenObservationPort>| {
        prepare_delegated_archived_reopen_with_observer(
            root, ID, &target, &runtime, &caller, provider,
        )
    };
    let resume = |bytes| {
        resume_delegated_archived_reopen_with_observer(
            root,
            ID,
            &target,
            bytes,
            &runtime,
            &caller,
            Some(&fixture),
        )
    };
    let approve_target = controls(json!({"archivedRecoveryPlan":request})).unwrap();
    let before_refs = git(root, &["show-ref", "--head"]);
    let archive_path = root.join(format!(".ai/work-items/archive/{ID}.archive.json"));
    let before_archive = fs::read(&archive_path).unwrap();
    let error = prepare(Some(&fixture)).unwrap_err().to_string();
    assert!(
        error.contains("no current approval"),
        "expected no current approval for the registered checkout, got: {error}"
    );
    let mut wrong_head = target.clone();
    wrong_head.archive_head.clone_from(&fixture.finish);
    assert_ne!(wrong_head.archive_head, target.archive_head);
    let error = prepare_delegated_archived_reopen_with_observer(
        root,
        ID,
        &wrong_head,
        &runtime,
        &caller,
        Some(&fixture),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("archive HEAD changed"),
        "expected the different archive HEAD to be rejected, got: {error}"
    );
    assert_eq!(fixture.identity_calls.get(), 0);
    assert_eq!(fixture.calls.get(), 0);
    assert_eq!(git(root, &["show-ref", "--head"]), before_refs);
    assert_eq!(fs::read(&archive_path).unwrap(), before_archive);
    decide(&approve_target, "approve");
    assert!(
        prepare(None)
            .unwrap_err()
            .to_string()
            .contains("provider unavailable")
    );
    for index in 0..4 {
        let mut mismatched_destination = fixture.destination.clone();
        match index {
            0 => mismatched_destination.target.provider = "wrong_provider".into(),
            1 => mismatched_destination.provider_origin = "https://other.example.invalid".into(),
            2 => mismatched_destination.provider_repository_id = "same-slug-other-project".into(),
            _ => mismatched_destination.ci_selector = "wrong-configured-check".into(),
        }
        let mismatch = Fixture::new(mismatched_destination, fixture.finish.clone());
        assert!(
            prepare(Some(&mismatch))
                .unwrap_err()
                .to_string()
                .contains("provider target mismatch")
        );
        assert_eq!(mismatch.identity_calls.get(), 0);
        assert_eq!(mismatch.calls.get(), 0);
    }
    fixture.remote_mismatch.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("no further observation")
    );
    assert_eq!(fixture.identity_calls.get(), 1);
    assert_eq!(fixture.calls.get(), 0);
    fixture.remote_mismatch.set(false);
    for (failure, expected) in [
        (
            DelegatedObservationUnavailable::CapabilityUnavailable,
            "capability unavailable",
        ),
        (
            DelegatedObservationUnavailable::AuthorizationUnavailable,
            "authorization unavailable",
        ),
        (
            DelegatedObservationUnavailable::ConnectivityUnknown,
            "connectivity unknown",
        ),
        (
            DelegatedObservationUnavailable::ResponseUnknown,
            "response unknown",
        ),
    ] {
        fixture.provider_failure.set(Some(failure));
        let unavailable = prepare(Some(&fixture)).unwrap_err().to_string();
        assert!(unavailable.contains(expected), "{unavailable}");
        assert!(unavailable.contains("no CI failure assumed"));
    }
    fixture.provider_failure.set(None);
    for (state, expected) in [
        (DelegatedReopenRunState::Running, "still running"),
        (DelegatedReopenRunState::Unknown, "result unknown"),
        (
            DelegatedReopenRunState::Passed,
            "no verified terminal CI failure",
        ),
    ] {
        fixture.state.set(state);
        let stopped = prepare(Some(&fixture)).unwrap_err().to_string();
        assert!(stopped.contains(expected), "{stopped}");
    }
    fixture.state.set(DelegatedReopenRunState::Failed);
    fixture.mismatched_head.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("differs from the exact archived HEAD")
    );
    fixture.mismatched_head.set(false);
    fixture.wrong_selector.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("authorized project and logical selector")
    );
    fixture.wrong_selector.set(false);
    fixture.wrong_project.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("authorized project and logical selector")
    );
    fixture.wrong_project.set(false);

    fixture.previous_failed.set(true);
    fixture.state.set(DelegatedReopenRunState::Passed);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("no verified terminal CI failure")
    );
    fixture.stale_authority.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("authoritative CI attempt is stale")
    );
    fixture.stale_authority.set(false);
    fixture.previous_failed.set(false);
    fixture.state.set(DelegatedReopenRunState::Failed);

    fixture.uncertain_default.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("default safety is unknown")
    );
    fixture.uncertain_default.set(false);
    fixture.merged_default.set(true);
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("already merged")
    );
    fixture.merged_default.set(false);
    fixture.calls.set(0);
    let quota_path = root.join(format!(".ai/decisions/{ID}.reopen.{}.json", "a".repeat(64)));
    fs::write(&quota_path, b"{}").unwrap();
    let poisoned = prepare(Some(&fixture)).unwrap_err().to_string();
    assert!(
        poisoned.contains("body, name digest or subject is inconsistent"),
        "{poisoned}"
    );
    assert_eq!(fixture.calls.get(), 0);
    fs::remove_file(&quota_path).unwrap();
    #[cfg(unix)]
    {
        let not_owned = tempfile::NamedTempFile::new().unwrap();
        std::os::unix::fs::symlink(not_owned.path(), &quota_path).unwrap();
        assert!(prepare(Some(&fixture)).is_err());
        assert_eq!(fixture.calls.get(), 0);
        fs::remove_file(&quota_path).unwrap();
    }
    let malformed = json!({"workItemId":ID, "repositoryId":repository_id(root), "decisionId":"work-item-reopen"});
    let hash = digest_json(&malformed).unwrap();
    let valid_name = root.join(format!(
        ".ai/decisions/{ID}.reopen.{}.json",
        hash.as_str().trim_start_matches("sha256:"),
    ));
    fs::write(&valid_name, canonical_json(&malformed).unwrap()).unwrap();
    assert!(
        prepare(Some(&fixture))
            .unwrap_err()
            .to_string()
            .contains("invalid stored reopen decision shape")
    );
    assert_eq!(fixture.calls.get(), 0);
    fs::remove_file(valid_name).unwrap();
    let status_before = git(root, &["status", "--porcelain=v1", "--untracked-files=all"]);
    let plan = prepare(Some(&fixture)).unwrap();
    assert_eq!(
        git(root, &["status", "--porcelain=v1", "--untracked-files=all"]),
        status_before
    );
    assert_eq!(fixture.calls.get(), 1);
    assert_eq!(fs::read(&archive_path).unwrap(), before_archive);
    let decision: Value = serde_json::from_slice(plan.decision_bytes()).unwrap();
    assert_eq!(decision, plan.approval_plan()["request"]["input"]);
    assert_eq!(decision["failureEvidenceRefs"], json!([]));
    let evidence = &decision["delegation"]["ciEvidence"];
    assert_eq!(
        evidence["providerRepositoryId"],
        fixture.destination.provider_repository_id
    );
    assert_eq!(evidence["selector"], fixture.destination.ci_selector);
    assert_eq!(evidence["runId"], "1");
    assert_eq!(evidence["attempt"], 1);
    assert!(
        resume(plan.decision_bytes())
            .unwrap_err()
            .to_string()
            .contains("no current approval")
    );
    assert_eq!(fixture.calls.get(), 1);
    decide(plan.approval_plan(), "approve");

    fixture.run.set(2);
    assert!(
        resume(plan.decision_bytes())
            .unwrap_err()
            .to_string()
            .contains("drift")
    );
    assert_eq!(fs::read(&archive_path).unwrap(), before_archive);
    let withdrawn = prepare(Some(&fixture)).unwrap();
    decide(withdrawn.approval_plan(), "approve");
    let revoke = || decide(withdrawn.approval_plan(), "revoke");
    let blocking_read = Fixture::new(fixture.destination.clone(), fixture.finish.clone());
    blocking_read.run.set(2);
    blocking_read.during_read.set(Some(&revoke));
    let withdrawn_error = resume_delegated_archived_reopen_with_observer(
        root,
        ID,
        &target,
        withdrawn.decision_bytes(),
        &runtime,
        &caller,
        Some(&blocking_read),
    )
    .unwrap_err()
    .to_string();
    assert!(withdrawn_error.contains("revoked"), "{withdrawn_error}");
    assert_eq!(blocking_read.calls.get(), 1);
    let before_revoked_resume = fixture.calls.get();
    assert!(
        resume(withdrawn.decision_bytes())
            .unwrap_err()
            .to_string()
            .contains("revoked")
    );
    assert_eq!(fixture.calls.get(), before_revoked_resume);
    assert!(!root.join(".ai/work-items/archive-history").exists());

    fixture.run.set(1);
    if test_case == ReopenFixture::LateArtifactChange {
        let snapshot = || {
            let mut bytes = std::collections::BTreeMap::new();
            for location in ["archive", "active", "archive-history"] {
                let path = root.join(".ai/work-items").join(location);
                if !path.is_dir() {
                    continue;
                }
                let mut pending = vec![path];
                while let Some(path) = pending.pop() {
                    for entry in fs::read_dir(path).unwrap() {
                        let path = entry.unwrap().path();
                        if path.is_dir() {
                            pending.push(path);
                        } else {
                            bytes.insert(path.clone(), fs::read(path).unwrap());
                        }
                    }
                }
            }
            bytes
        };
        let original = snapshot();
        let changed_path = root.join(format!(".ai/work-items/archive/{ID}.task-report.md"));
        let original_report = original[&changed_path].clone();
        let mut changed = original_report.clone();
        changed.extend_from_slice(b"late synthetic content change");
        let injected_path = changed_path.clone();
        let injected_content = changed.clone();
        super::super::BEFORE_REOPEN_ARTIFACT_CAPTURE.with(|slot| {
            slot.replace(Some(Box::new(move || {
                fs::write(injected_path, injected_content).unwrap();
            })));
        });
        let error = resume(plan.decision_bytes()).unwrap_err().to_string();
        assert!(
            error.contains("reopen historical artifact bytes do not match the exact archive"),
            "{error}"
        );
        assert!(error.contains("independently verified original"), "{error}");
        let mut expected = original.clone();
        expected.insert(changed_path.clone(), changed);
        assert_eq!(snapshot(), expected, "only the test injection may write");
        assert!(!root.join(".ai/work-items/archive-history").exists());

        fs::write(changed_path, original_report).unwrap();
        assert_eq!(snapshot(), original);
    }
    let reopened = resume(plan.decision_bytes()).unwrap();
    assert_eq!(reopened["lifecycle"], "checkpointed");
    assert_eq!(git(root, &["show-ref", "--head"]), before_refs);
    assert_eq!(git(root, &["remote"]), "");
    let saved = read_json(&root.join(reopened["receiptPath"].as_str().unwrap())).unwrap();
    assert_eq!(saved["decidedAt"], decision["decidedAt"]);
    assert_eq!(saved["delegation"], decision["delegation"]);
    assert_eq!(
        saved["observed"]["approvedBaseBranch"]["ref"],
        "refs/heads/stable/next"
    );
    assert!(saved["observed"].get("defaultBranch").is_none());
    assert_eq!(
        saved["observed"]["sameProjectDefaultSafetyCommit"],
        fixture.finish
    );
    assert_eq!(
        fs::read(root.join(format!(
            ".ai/work-items/archive-history/{ID}/1/{ID}.archive.json"
        )))
        .unwrap(),
        before_archive
    );
    let lookups = (fixture.identity_calls.get(), fixture.calls.get());
    let status_after_reopen = git(root, &["status", "--porcelain=v1", "--untracked-files=all"]);
    let replayed = resume(plan.decision_bytes())
        .expect("the exact prior reopen can be read after a lost response");
    assert_eq!(replayed["receiptPath"], reopened["receiptPath"]);
    assert_eq!(replayed["receiptDigest"], reopened["receiptDigest"]);
    assert_eq!(replayed["lifecycle"], "checkpointed");
    assert_eq!(replayed["replayed"], true);
    assert_eq!((fixture.identity_calls.get(), fixture.calls.get()), lookups);
    assert_eq!(
        git(root, &["status", "--porcelain=v1", "--untracked-files=all"]),
        status_after_reopen
    );
    assert!(
        !root
            .join(format!(".ai/work-items/archive-history/{ID}/2"))
            .exists()
    );

    if test_case == ReopenFixture::Finish {
        let active = root.join(".ai/work-items/active");
        let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
        let status = crate::work_item_status_snapshot_with_runtime(root, ID, &runtime)
            .expect("observe current native admission without writing");
        assert!(
            status
                .safe_actions
                .iter()
                .any(|action| action == "run_verification")
        );
        assert!(!status.safe_actions.iter().any(|action| action == "finish"));
        verify_current_source(root, &runtime, &caller);
        let previous = fs::read(&evidence).unwrap();
        let events = active.join(format!("{ID}.events.jsonl"));
        let completions = || {
            fs::read_to_string(&events)
                .unwrap()
                .lines()
                .filter(|line| {
                    serde_json::from_str::<Value>(line).unwrap()["eventType"] == "completed"
                })
                .count()
        };
        let historical_completions = completions();
        let summary = active.join(format!("{ID}.summary.json"));
        let summary_before = fs::read(&summary).unwrap();
        let unrelated = cockpit_protocol::TaskAuthorizationCaller {
            actor: "agent:unrelated".into(),
            ..caller.clone()
        };
        assert!(crate::finish_work_item_with_caller(root, ID, &runtime, Some(&unrelated)).is_err());
        assert_eq!(fs::read(&summary).unwrap(), summary_before);
        let history = root.join(format!(".ai/work-items/archive-history/{ID}/1"));
        let archived_pair = ["task-report.json", "task-report.md"].map(|suffix| {
            let path = history.join(format!("{ID}.{suffix}"));
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        });
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "archived_reopen::strict_delegated::tests::modern_reopened_finish_recovers_after_required_verification",
            ])
            .env("COCKPIT_TEST_MODERN_REOPEN_FINISH_EXIT", "1")
            .current_dir(root)
            .status()
            .unwrap();
        assert_eq!(
            result.code(),
            Some(74),
            "expected process cut at the new finish"
        );
        assert_eq!(fs::read(&summary).unwrap(), summary_before);
        let receipt = crate::finish_work_item_with_caller(root, ID, &runtime, Some(&caller))
            .expect("resume exact modern finish with original verification");
        assert_eq!(receipt.state, "finish_ready");
        let after = fs::read(&summary).unwrap();
        let replay = crate::finish_work_item_with_caller(root, ID, &runtime, Some(&caller))
            .expect("already committed finish after lost response");
        assert_eq!(receipt.timestamp, replay.timestamp);
        assert_eq!(completions(), historical_completions + 1);
        assert_eq!(fs::read(summary).unwrap(), after);
        assert_eq!(fs::read(evidence).unwrap(), previous);
        for (path, bytes) in archived_pair {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        return;
    }
    let clone = tempfile::tempdir().unwrap();
    git(
        clone.path(),
        &[
            "clone",
            "--quiet",
            "--no-local",
            root.to_str().unwrap(),
            "copy",
        ],
    );
    let different_checkout = clone.path().join("copy");
    assert_eq!(repository_id(&different_checkout), repository_id(root));
    let copied = resume_delegated_archived_reopen_with_observer(
        &different_checkout,
        ID,
        &target,
        plan.decision_bytes(),
        &runtime,
        &caller,
        Some(&fixture),
    )
    .unwrap_err()
    .to_string();
    assert!(copied.contains("physical checkout"), "{copied}");
    assert_eq!((fixture.identity_calls.get(), fixture.calls.get()), lookups);
    let reopen_path = root.join(reopened["receiptPath"].as_str().unwrap());
    let receipt_bytes = fs::read(&reopen_path).unwrap();
    fs::remove_file(&reopen_path).unwrap();
    let lost_custody = resume(plan.decision_bytes()).unwrap_err().to_string();
    assert!(
        lost_custody.contains("no durable exact reopen receipt"),
        "{lost_custody}"
    );
    fs::write(&reopen_path, receipt_bytes).unwrap();
    assert_eq!((fixture.identity_calls.get(), fixture.calls.get()), lookups);

    let (retry_path, _) =
        crate::historical_compatibility::load_recovery_decision_with_path(root, ID, Some(&runtime))
            .unwrap()
            .expect("strict reopen wrote a linked retry result");
    fs::remove_file(retry_path).unwrap();
    for suffix in ["contract.json", "summary.json"] {
        let history_path = root.join(format!(
            ".ai/work-items/archive-history/{ID}/1/{ID}.{suffix}"
        ));
        let restored = fs::read_to_string(history_path).unwrap().replace(
            &format!(".ai/work-items/archive/{ID}"),
            &format!(".ai/work-items/active/{ID}"),
        );
        fs::write(
            root.join(format!(".ai/work-items/active/{ID}.{suffix}")),
            restored,
        )
        .unwrap();
    }
    let pending = resume(plan.decision_bytes())
        .expect("isolated restored-before-retry custody is readable, not rerun");
    assert_eq!(pending["lifecycle"], "restored_retry_pending");
    assert!(pending["recovery"].is_null());
    assert_eq!(pending["receiptDigest"], reopened["receiptDigest"]);
    assert_eq!((fixture.identity_calls.get(), fixture.calls.get()), lookups);
}
