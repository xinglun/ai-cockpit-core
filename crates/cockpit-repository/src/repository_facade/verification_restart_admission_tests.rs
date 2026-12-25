use super::*;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    AssuranceLevel, TaskAuthorizationCaller, TaskAuthorizationPolicy, VerificationStage,
};

const WOULD_DISPATCH: &str = "synthetic callback reached the target dispatch boundary";

struct DeclaredNodes {
    request: RepositoryVerificationRequest,
    independent: RepositoryVerificationRequest,
    plan: FrozenDeclaredVerificationPlan,
}

impl DeclaredNodes {
    fn permit(
        &self,
        root: &Path,
        request: &RepositoryVerificationRequest,
        runtime: &RuntimeContext,
        caller: &TaskAuthorizationCaller,
    ) -> verification_use_case::FrozenDeclaredExecutionNode {
        self.plan
            .node_permit(root, request, runtime, Some(caller))
            .expect("declared node keeps its frozen Permit")
    }
}

fn checkpoint(
    root: &Path,
    wi: &str,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
) -> DeclaredNodes {
    start_work_item_with_options_and_runtime(
        root,
        wi,
        "Exercise the native start gate without a target launch",
        "Preserve an exact prior result across a Runtime re-entry",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            risk: "low".into(),
            acceptance_criteria: vec!["exact verification result retained".into()],
            verification_commands: vec!["true".into(), "true --independent".into()],
            task_authorization: Some(TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: vec![
                    "run_preflight".into(),
                    "checkpoint".into(),
                    "run_verification".into(),
                ],
                closeout_actions: Vec::new(),
                expires_at: None,
                public_target: None,
            }),
            ..Default::default()
        },
        runtime,
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{wi}.contract.json"));
    preflight_work_item_with_runtime_report(root, &contract, runtime).unwrap();
    let summary = read_json(&active.join(format!("{wi}.summary.json"))).unwrap();
    record_work_item_governance_controls_with_runtime(root, wi, &serde_json::json!({"decisionEvidence":{
            "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
            "workItemId":wi, "repositoryId":repository_id(root),
            "contractDigest":summary["preflightContractDigest"],
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(), "recordedBy":"fixture:synthetic-owner",
            "reason":"Exact synthetic test authority; no real human or external approval"
        }}), runtime).unwrap();
    checkpoint_work_item_with_caller(root, wi, runtime, Some(caller)).unwrap();
    let snapshot = GitRepository::discover(root).unwrap().snapshot().unwrap();
    let route =
        resolve_verification_route(root, wi, VerificationStage::Task, "local", &snapshot).unwrap();
    let request = RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program: "true".into(),
        args: Vec::new(),
        scope: vec!["README.md".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: route.base_revision,
        workers: 1,
        work_item_id: Some(wi.into()),
        timeout_seconds: None,
        policy: RepositoryVerificationPolicy::NeverReuse,
    };
    let mut independent = request.clone();
    independent.node_id = "project-command-1".into();
    independent.args.push("--independent".into());
    let plan = check_declared_verification_preconditions(
        DeclaredVerificationPreflightInput {
            purpose: DeclaredVerificationPurpose::Execute,
            root,
            work_item_id: wi,
            runtime,
            snapshot: &snapshot,
            caller: Some(caller),
        },
        &[request.clone(), independent.clone()],
    )
    .unwrap_or_else(|refusal| panic!("fixture preflight refused: {}", refusal.error))
    .freeze()
    .unwrap();
    DeclaredNodes {
        request,
        independent,
        plan,
    }
}

fn probe(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
    permit: verification_use_case::FrozenDeclaredExecutionNode,
) -> (usize, String) {
    let gate = repository_task_start_gate(
        root,
        request,
        Some((runtime, Some(caller))),
        300,
        None,
        None,
        Some(permit),
    );
    let mut calls = 0;
    let message = gate(&request.node_id, &mut || {
        calls += 1;
        Err(WOULD_DISPATCH.into())
    })
    .expect_err("the probe never returns a real child");
    (calls, message)
}

fn prior_evidence(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    exit: Option<i32>,
    uncertain_cleanup: bool,
) -> String {
    let snapshot = GitRepository::discover(root).unwrap().snapshot().unwrap();
    let command = prepare_repository_verification_command(root, request, &snapshot).unwrap();
    let digest = command.command.command_digest();
    let checkpoint = lifecycle::VerificationExecutionCheckpoint::prepare(
        root,
        request,
        &snapshot,
        runtime,
        digest.clone(),
    )
    .unwrap();
    finish_prior_evidence(root, request, runtime, &checkpoint, exit, uncertain_cleanup);
    checkpoint.local_execution_id().unwrap().to_owned()
}

fn finish_prior_evidence(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    checkpoint: &lifecycle::VerificationExecutionCheckpoint,
    exit: Option<i32>,
    uncertain_cleanup: bool,
) {
    let wi = request.work_item_id.as_deref().unwrap();
    let snapshot = GitRepository::discover(root).unwrap().snapshot().unwrap();
    let command = prepare_repository_verification_command(root, request, &snapshot).unwrap();
    let digest = command.command.command_digest();
    let execution_id = checkpoint.local_execution_id().unwrap();
    lifecycle::record_process_start(
        root,
        wi,
        execution_id,
        &request.node_id,
        &request.runtime_digest,
        u32::MAX - 1,
    )
    .unwrap();
    if let Some(exit) = exit {
        let mut record: cockpit_verification::VerificationExecutionRecord = serde_json::from_value(serde_json::json!({
                "nodeId":request.node_id,"commandDigest":digest,"spawned":true,"passed":false,"commandResult":"failed",
                "timeoutSeconds":effective_verification_timeout_seconds(request),
                "exitCode":exit,"stdout":"","stderr":"","stdoutTruncated":false,"stderrTruncated":false,
                "timedOut":false,"elapsedMs":1
            })).unwrap();
        if uncertain_cleanup {
            record.cleanup_uncertainty = Some(cockpit_verification::CleanupUncertainty {
                phase: "synthetic_owned_cleanup".into(),
                reason: "bounded cleanup is unconfirmed".into(),
                remaining_pids: Vec::new(),
                remaining_pids_truncated: false,
            });
        }
        let receipt: cockpit_verification::VerificationReceipt = serde_json::from_value(serde_json::json!({
                "workItemId":wi,"repositoryId":repository_id(root),"runtimeVersion":runtime.runtime_version,
                "runtimeDigest":runtime.runtime_digest,"results":[{"nodeId":request.node_id,"passed":false,
                    "reused":false,"protected":false,"action":"execute","state":"unknown",
                    "reason":"synthetic exit seven","receiptId":null,"outputDigest":null,"outputTruncated":false,
                    "timedOut":false,"satisfiedBy":"execution"}],"executionRecords":[record.clone()],
                "receiptCandidates":[],"nodesPlanned":1,"nodesExecuted":1,"nodesReused":0,
                "rerunStale":0,"rerunUnknown":1,"protectedNodesExecuted":0,"protectedNodesSkipped":0,
                "planningElapsedMs":0,"executionElapsedMs":1,"processesSpawned":1,"processSpawnFailures":0,
                "gitCalls":0,"filesRead":0,"filesHashed":0,"elapsedMs":1,"passed":false
            })).unwrap();
        checkpoint.observe(&Ok(receipt)).unwrap();
        lifecycle::record_process_results(root, wi, execution_id, &[record]).unwrap();
    }
}

#[test]
fn dispatch_without_post_spawn_observation_holds_only_the_exact_node() {
    let fixture = super::tests::initialized_git_fixture();
    let root = fs::canonicalize(fixture.path()).unwrap();
    fs::write(root.join("README.md"), "synthetic baseline\n").unwrap();
    for args in [
        vec!["add", "--", "README.md"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "synthetic baseline",
        ],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    attach(&root).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic exact restart runtime"),
    };
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:restart-fixture".into(),
        authority_source: "fixture:exact-source-reviewed-contract".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let nodes = checkpoint(&root, "WI-RESTART-INTENT", &runtime, &caller);
    let request = nodes.request.clone();
    let permit = || nodes.permit(&root, &request, &runtime, &caller);
    let wi = request.work_item_id.as_deref().unwrap();
    let snapshot = GitRepository::discover(&root).unwrap().snapshot().unwrap();
    let command = prepare_repository_verification_command(&root, &request, &snapshot).unwrap();
    let prepared = lifecycle::VerificationExecutionCheckpoint::prepare(
        &root,
        &request,
        &snapshot,
        &runtime,
        command.command.command_digest(),
    )
    .unwrap();
    let id = prepared.local_execution_id().unwrap().to_owned();
    assert_eq!(
        probe(&root, &request, &runtime, &caller, permit()),
        (1, WOULD_DISPATCH.into()),
        "preparation alone is not dispatch evidence"
    );
    let directory = root.join(".ai/evidence");
    let dispatch_observation = || {
        fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .filter(|item| {
                item.file_name()
                    .to_string_lossy()
                    .contains(".verification-dispatch.")
            })
            .filter_map(|item| read_json(&item.path()).ok())
            .find(|item| item["executionId"] == id)
    };
    let prepared = Arc::new(prepared);
    let mut false_caller = caller.clone();
    false_caller.actor = "agent:fabricated".into();
    let unauthorized = repository_task_start_gate(
        &root,
        &request,
        Some((&runtime, Some(&false_caller))),
        300,
        Some(prepared.clone()),
        None,
        Some(permit()),
    );
    assert!(unauthorized(&request.node_id, &mut || panic!("unauthorized dispatch")).is_err());
    assert!(dispatch_observation().is_none());
    let gate = repository_task_start_gate(
        &root,
        &request,
        Some((&runtime, Some(&caller))),
        300,
        Some(prepared.clone()),
        None,
        Some(permit()),
    );
    let mut first_calls = 0;
    let result = gate(&request.node_id, &mut || {
        first_calls += 1;
        let observed = dispatch_observation().expect("dispatch must be durable before callback");
        assert_eq!(observed["state"], "dispatch_admitted");
        assert!(observed["processesSpawned"].is_null());
        assert!(observed["receipt"].is_null());
        Err(WOULD_DISPATCH.into())
    });
    assert_eq!(first_calls, 1);
    assert_eq!(result.unwrap_err(), WOULD_DISPATCH);
    let report = work_item_process_cleanup_report(&root, wi).unwrap();
    assert!(report["entries"].as_array().unwrap().is_empty());
    let (calls, diagnostic) = probe(&root, &request, &runtime, &caller, permit());
    assert_eq!(
        calls, 0,
        "dispatch was already admitted without an observed start: {diagnostic}"
    );
    assert!(
        diagnostic.contains("verification_restart_held"),
        "{diagnostic}"
    );
    assert_eq!(work_item_process_cleanup_report(&root, wi).unwrap(), report);
    let independent = &nodes.independent;
    assert_eq!(
        probe(
            &root,
            independent,
            &runtime,
            &caller,
            nodes.permit(&root, independent, &runtime, &caller)
        ),
        (1, WOULD_DISPATCH.into())
    );
    let foreign_file = directory.join("WI-OTHER.verification-dispatch.invalid.json");
    fs::write(&foreign_file, b"unrelated corrupt record").unwrap();

    let summary_path = root.join(format!(".ai/work-items/active/{wi}.summary.json"));
    let original_summary = fs::read(&summary_path).unwrap();
    let mut forged: serde_json::Value = serde_json::from_slice(&original_summary).unwrap();
    forged["processCleanup"] = serde_json::json!({"entries":[{
        "executionId":id, "nodeId":request.node_id, "runtimeDigest":request.runtime_digest,
        "processId":u32::MAX-1, "state":"direct_child_reaped", "directChildReaped":true
    }]});
    fs::write(&summary_path, serde_json::to_vec(&forged).unwrap()).unwrap();
    let (calls, diagnostic) = probe(&root, &request, &runtime, &caller, permit());
    assert_eq!(
        calls, 0,
        "a forged reaped row is not terminal proof: {diagnostic}"
    );
    assert!(
        diagnostic.contains("has no exact observed terminal result"),
        "{diagnostic}"
    );
    fs::write(&summary_path, original_summary).unwrap();
    finish_prior_evidence(&root, &request, &runtime, &prepared, Some(7), false);
    let by_state = |state: &str| {
        fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .filter(|item| {
                item.file_name()
                    .to_string_lossy()
                    .contains(".verification-attempt.")
            })
            .filter_map(|item| read_json(&item.path()).ok())
            .find(|item| item["executionId"] == id && item["state"] == state)
            .unwrap()
    };
    let prior = by_state("execution_prepared");
    let completed = by_state("node_execution_completed");
    let dispatch = dispatch_observation().unwrap();
    let repository = repository_id(&root).to_string();
    let binds = |prepared: &serde_json::Value,
                 completed: &serde_json::Value,
                 dispatch: Option<&serde_json::Value>| {
        bound_prior_verification_started_record(
            prepared,
            completed,
            &repository,
            wi,
            &request.node_id,
            dispatch,
        )
        .is_some()
    };
    assert!(binds(&prior, &completed, Some(&dispatch)));
    assert!(binds(&prior, &completed, None));
    let other_digest = serde_json::json!(Digest::sha256_bytes(b"other exact restart binding"));
    for (field, changed) in [
        ("repositoryId", serde_json::json!("foreign-repository")),
        ("workItemId", serde_json::json!("WI-OTHER")),
        ("runtimeVersion", serde_json::json!("other-version")),
        ("runtimeDigest", other_digest.clone()),
        ("contractDigest", other_digest.clone()),
        ("contractExecutionScopeDigest", other_digest.clone()),
        ("repositorySnapshotDigest", other_digest),
        ("commands", serde_json::json!([])),
    ] {
        let mut substituted = completed.clone();
        substituted[field] = changed.clone();
        assert!(
            !binds(&prior, &substituted, Some(&dispatch)),
            "substituted completion field {field}"
        );
        let mut substituted = dispatch.clone();
        substituted[field] = changed;
        assert!(
            !binds(&prior, &completed, Some(&substituted)),
            "substituted dispatch field {field}"
        );
        let mut malformed_prior = prior.clone();
        let mut malformed_completion = completed.clone();
        let mut malformed_dispatch = dispatch.clone();
        for observation in [
            &mut malformed_prior,
            &mut malformed_completion,
            &mut malformed_dispatch,
        ] {
            observation[field] = serde_json::Value::Null;
        }
        assert!(
            !binds(
                &malformed_prior,
                &malformed_completion,
                Some(&malformed_dispatch)
            ),
            "absent {field}"
        );
    }
    let corroborated_summary = fs::read(&summary_path).unwrap();
    let mut lost_summary: serde_json::Value =
        serde_json::from_slice(&corroborated_summary).unwrap();
    lost_summary["processCleanup"]["entries"] = serde_json::json!([]);
    fs::write(&summary_path, serde_json::to_vec(&lost_summary).unwrap()).unwrap();
    let (calls, diagnostic) = probe(&root, &request, &runtime, &caller, permit());
    assert_eq!(
        calls, 0,
        "editable Summary loss cannot erase durable admission: {diagnostic}"
    );
    assert!(
        diagnostic.contains("has no owner observation"),
        "{diagnostic}"
    );
    fs::write(&summary_path, corroborated_summary).unwrap();
    assert_eq!(
        probe(&root, &request, &runtime, &caller, permit()),
        (1, WOULD_DISPATCH.into()),
        "observed exit seven and exactly bound owned cleanup release the same claim"
    );
}

#[test]
fn exact_unresolved_started_node_is_held_after_reentry_but_observation_remains_available() {
    let fixture = super::tests::initialized_git_fixture();
    let root = fs::canonicalize(fixture.path()).unwrap();
    fs::write(root.join("README.md"), "synthetic baseline\n").unwrap();
    for args in [
        vec!["add", "--", "README.md"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "synthetic baseline",
        ],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    attach(&root).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic exact restart runtime"),
    };
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:restart-fixture".into(),
        authority_source: "fixture:exact-source-reviewed-contract".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let unknown = checkpoint(&root, "WI-RESTART-UNKNOWN", &runtime, &caller);
    let known = checkpoint(&root, "WI-RESTART-KNOWN", &runtime, &caller);
    let unrelated = checkpoint(&root, "WI-RESTART-UNRELATED", &runtime, &caller);
    assert_eq!(
        probe(
            &root,
            &unknown.request,
            &runtime,
            &caller,
            unknown.permit(&root, &unknown.request, &runtime, &caller)
        ),
        (1, WOULD_DISPATCH.into())
    );
    let mut false_caller = caller.clone();
    false_caller.actor = "agent:fabricated".into();
    let (denied_calls, denial) = probe(
        &root,
        &unknown.request,
        &runtime,
        &false_caller,
        unknown.permit(&root, &unknown.request, &runtime, &caller),
    );
    assert_eq!(
        denied_calls, 0,
        "a fabricated caller must not reach dispatch: {denial}"
    );
    assert!(denial.contains("task_authorization"), "{denial}");
    let unresolved_id = prior_evidence(&root, &unknown.request, &runtime, None, false);
    let known_id = prior_evidence(&root, &known.request, &runtime, Some(7), false);
    let before = work_item_process_cleanup_report(&root, "WI-RESTART-UNKNOWN").unwrap();
    assert_eq!(before["entries"][0]["executionId"], unresolved_id);
    assert_eq!(before["unresolvedCount"], 1);
    let terminal = work_item_process_cleanup_report(&root, "WI-RESTART-KNOWN").unwrap();
    assert_eq!(terminal["entries"][0]["executionId"], known_id);
    assert_eq!(terminal["entries"][0]["directChildReaped"], true);
    assert_eq!(
        probe(
            &root,
            &known.request,
            &runtime,
            &caller,
            known.permit(&root, &known.request, &runtime, &caller)
        ),
        (1, WOULD_DISPATCH.into())
    );
    assert_eq!(
        probe(
            &root,
            &unrelated.request,
            &runtime,
            &caller,
            unrelated.permit(&root, &unrelated.request, &runtime, &caller)
        ),
        (1, WOULD_DISPATCH.into())
    );
    let assert_held = |nodes: &DeclaredNodes| {
        let (dispatches, diagnostic) = probe(
            &root,
            &nodes.request,
            &runtime,
            &caller,
            nodes.permit(&root, &nodes.request, &runtime, &caller),
        );
        assert_eq!(
            dispatches, 0,
            "unexpected verifier redispatch: {diagnostic}"
        );
        assert!(
            diagnostic.contains("verification_restart_held"),
            "{diagnostic}"
        );
    };
    assert_held(&unknown);
    let mut changed_argv = unknown.request.clone();
    changed_argv.args.push("--independent".into());
    let (dispatches, diagnostic) = probe(
        &root,
        &changed_argv,
        &runtime,
        &caller,
        unknown.permit(&root, &unknown.request, &runtime, &caller),
    );
    assert_eq!(dispatches, 0, "changed argv dispatched: {diagnostic}");
    assert!(
        diagnostic.contains("execution node identity changed"),
        "{diagnostic}"
    );
    let held = require_prior_verification_terminal_for_restart(
        &root,
        "WI-RESTART-UNKNOWN",
        &changed_argv.node_id,
    )
    .expect_err("changed argv cannot release the held node")
    .to_string();
    assert!(held.contains("verification_restart_held"), "{held}");
    assert_eq!(
        probe(
            &root,
            &unknown.independent,
            &runtime,
            &caller,
            unknown.permit(&root, &unknown.independent, &runtime, &caller)
        ),
        (1, WOULD_DISPATCH.into())
    );

    let known_summary = root.join(".ai/work-items/active/WI-RESTART-KNOWN.summary.json");
    let known_bytes = fs::read(&known_summary).unwrap();
    let mut erased: serde_json::Value = serde_json::from_slice(&known_bytes).unwrap();
    erased.as_object_mut().unwrap().remove("processCleanup");
    fs::write(&known_summary, serde_json::to_vec(&erased).unwrap()).unwrap();
    let (calls, diagnostic) = probe(
        &root,
        &known.request,
        &runtime,
        &caller,
        known.permit(&root, &known.request, &runtime, &caller),
    );
    assert_eq!(
        calls, 0,
        "legacy bound native spawn cannot be erased by losing Summary custody: {diagnostic}"
    );
    assert!(
        diagnostic.contains("legacy observed dispatch"),
        "{diagnostic}"
    );
    fs::write(&known_summary, &known_bytes).unwrap();
    let mut stale_summary: serde_json::Value = serde_json::from_slice(&known_bytes).unwrap();
    stale_summary["processCleanup"]["entries"][0]["runtimeDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"foreign prior runtime"));
    fs::write(&known_summary, serde_json::to_vec(&stale_summary).unwrap()).unwrap();
    assert_held(&known);
    fs::write(&known_summary, &known_bytes).unwrap();

    let evidence_path = fs::read_dir(root.join(".ai/evidence"))
        .unwrap()
        .flatten()
        .map(|item| item.path())
        .find(|path| {
            read_json(path).ok().is_some_and(|value| {
                value["executionId"] == known_id && value["state"] == "node_execution_completed"
            })
        })
        .expect("native terminal checkpoint filename");
    let trusted_bytes = fs::read(&evidence_path).unwrap();
    let mut tampered: serde_json::Value = serde_json::from_slice(&trusted_bytes).unwrap();
    tampered["executionRecords"][0]["exitCode"] = serde_json::json!(0);
    fs::write(&evidence_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    let (dispatches, diagnostic) = probe(
        &root,
        &known.request,
        &runtime,
        &caller,
        known.permit(&root, &known.request, &runtime, &caller),
    );
    assert_eq!(dispatches, 0, "{diagnostic}");
    assert!(
        diagnostic.contains("local evidence content mismatch"),
        "{diagnostic}"
    );
    fs::write(&evidence_path, &trusted_bytes).unwrap();
    assert_eq!(
        probe(
            &root,
            &known.request,
            &runtime,
            &caller,
            known.permit(&root, &known.request, &runtime, &caller)
        ),
        (1, WOULD_DISPATCH.into())
    );
    prior_evidence(&root, &known.request, &runtime, Some(7), true);
    let pending = work_item_process_cleanup_report(&root, "WI-RESTART-KNOWN").unwrap();
    assert_eq!(pending["entries"][1]["directChildReaped"], true);
    assert!(pending["entries"][1]["cleanupUncertainty"].is_object());
    assert_held(&known);

    let (new_dispatches, diagnostic) = probe(
        &root,
        &unknown.request,
        &runtime,
        &caller,
        unknown.permit(&root, &unknown.request, &runtime, &caller),
    );
    assert_eq!(
        work_item_process_cleanup_report(&root, "WI-RESTART-UNKNOWN").unwrap(),
        before
    );
    assert_eq!(
        new_dispatches, 0,
        "exact scoped restart redispatched an already-started unresolved verifier: {diagnostic}"
    );
}

#[test]
fn verification_restart_admission_timeout_wait_rejects_unconfirmed_or_conflicting_custody() {
    let complete = serde_json::json!({
        "nodeId": "project-command-0", "commandDigest": "synthetic",
        "spawned": true, "passed": false, "timedOut": true, "timeoutSeconds": 1,
        "exitCode": null, "terminationSignal": 9, "elapsedMs": 1001,
        "stdout": "", "stderr": "", "stdoutTruncated": false, "stderrTruncated": false
    });
    let classify = |record: serde_json::Value| {
        let record = serde_json::from_value(record).unwrap();
        crate::bound_linux_timeout_wait(&record)
    };
    assert_eq!(classify(complete.clone()), cfg!(target_os = "linux"));

    for (field, invalid) in [
        ("terminationSignal", serde_json::Value::Null),
        ("terminationSignal", serde_json::json!(0)),
        ("exitCode", serde_json::json!(0)),
        ("spawned", serde_json::json!(false)),
        ("passed", serde_json::json!(true)),
        ("commandResult", serde_json::json!("unknown")),
        ("unmanagedDescendantsUnproved", serde_json::json!(true)),
        (
            "cleanupUncertainty",
            serde_json::json!({
                "phase": "owner_confirmation_missing", "reason": "synthetic",
                "remainingPids": [], "remainingPidsTruncated": false
            }),
        ),
    ] {
        let mut variant = complete.clone();
        variant[field] = invalid;
        assert!(
            !classify(variant),
            "unconfirmed or conflicting field: {field}"
        );
    }
}
