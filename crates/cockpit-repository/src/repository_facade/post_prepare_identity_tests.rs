use super::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, attach, confirm_profile_update,
    run_repository_verification_with_post_prepare,
};
use crate::unbound_verification_fixture::run_unbound_verification;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn fixture(label: &str) -> (PathBuf, PathBuf, RepositoryVerificationRequest) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let parent = std::env::temp_dir().join(format!(
        "cockpit-post-prepare-{label}-{}-{nonce}",
        std::process::id()
    ));
    let root = parent.join("repo");
    fs::create_dir_all(&root).expect("fixture repository");
    fs::write(root.join("tracked.txt"), "before\n").expect("tracked file");
    fs::write(root.join(".gitignore"), ".counter\n").expect("counter ignore");
    for args in [
        vec!["init", "-q"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    ] {
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .status()
                .expect("git")
                .success()
        );
    }
    let tool_source = parent.join("count.rs");
    let tool = parent.join("count");
    fs::write(
        &tool_source,
        r#"
use std::{fs, io};

fn main() -> io::Result<()> {
    let path = ".counter";
    let current = match fs::read_to_string(path) {
        Ok(value) => value.trim().parse::<u64>().map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    let next = current
        .checked_add(1)
        .ok_or_else(|| io::Error::other("counter overflow"))?;
    fs::write(path, format!("{next}\n"))
}
"#,
    )
    .expect("counter fixture source");
    let compiled = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "--edition=2024",
            "--crate-name",
            "cockpit_post_prepare_counter",
        ])
        .arg(&tool_source)
        .arg("-o")
        .arg(&tool)
        .output()
        .expect("compile counter fixture");
    assert!(compiled.status.success(), "{compiled:?}");
    attach(&root).expect("attach");
    let program = tool.to_string_lossy().into_owned();
    confirm_profile_update(&root, &program, &[]).expect("confirm");
    let request = RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program,
        args: vec![],
        scope: vec!["**".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: format!("sha256:{}", "a".repeat(64)),
        base_commit: None,
        workers: 1,
        work_item_id: None,
        timeout_seconds: None,
        policy: RepositoryVerificationPolicy::ProfileAuthorized,
    };
    (root, parent, request)
}

#[test]
fn revoked_task_cannot_spawn_the_cache_drift_fallback() {
    let (root, parent, mut request) = fixture("task-revoked-fallback");
    let wi = "WI-TASK-FALLBACK";
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1".into(),
        protocol_version: 1,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"isolated-fallback-runtime"),
    };
    let caller = cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:fallback-test".into(),
        authority_source: "fixture:local-owner".into(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    };
    super::start_work_item_with_options_and_runtime(
        &root,
        wi,
        "bound fallback",
        "preserve withdrawal",
        &["tracked.txt".into()],
        &super::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["never spawn a revoked fallback".into()],
            verification_commands: vec![request.program.clone()],
            task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: vec![
                    "run_preflight".into(),
                    "checkpoint".into(),
                    "run_verification".into(),
                ],
                closeout_actions: vec![],
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: None,
            }),
            ..Default::default()
        },
        &runtime,
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{wi}.contract.json"));
    super::preflight_work_item_with_runtime_report(&root, &contract_path, &runtime).unwrap();
    let contract = super::read_json(&contract_path).unwrap();
    let summary =
        super::read_json(&root.join(format!(".ai/work-items/active/{wi}.summary.json"))).unwrap();
    super::record_work_item_governance_controls_with_runtime(
        &root,
        wi,
        &::serde_json::json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":wi,"repositoryId":super::repository_id(&root),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),"recordedBy":"agent:test-recorder",
            "reason":"Synthetic local fixture, not external human authentication."
        }}),
        &runtime,
    )
    .unwrap();
    super::checkpoint_work_item_with_caller(&root, wi, &runtime, Some(&caller)).unwrap();
    request.work_item_id = Some(wi.into());
    request.base_commit = crate::declared_verification_fixture::declared_base_revision(&root, wi);
    request.runtime_digest = runtime.runtime_digest.to_string();
    let frozen_plan = crate::declared_verification_fixture::freeze_declared_plan(
        &root,
        std::slice::from_ref(&request),
        &runtime,
        Some(&caller),
    )
    .unwrap();
    let first = crate::declared_verification_fixture::run_in_declared_plan(
        &root,
        &frozen_plan,
        &request,
        &runtime,
        Some(&caller),
        |_node, _pid, _started| Ok(()),
    )
    .unwrap();
    assert!(first.receipt.passed);
    assert_eq!(first.receipt.processes_spawned, 1);
    let second = super::run_repository_verification_inner(
        &root,
        &request,
        |_node, _pid, _started| Ok(()),
        |prepared| {
            assert!(
                prepared.candidate_loaded,
                "must exercise a real reuse candidate"
            );
            let task = super::work_item_status_snapshot_with_runtime(&root, wi, &runtime)
                .unwrap()
                .task_authorization
                .unwrap();
            super::record_work_item_governance_controls_with_runtime(
                &root,
                wi,
                &::serde_json::json!({"taskAuthorizationTermination":{
                    "schemaVersion":1,"grantId":task.grant_id,"decision":"withdrawn",
                    "caller":caller,"reason":"withdraw between reuse and fallback"
                }}),
                &runtime,
            )
            .unwrap();
            let path = root.join(".ai/project.json");
            let mut bytes = fs::read(&path).unwrap();
            bytes.push(b'\n');
            fs::write(path, bytes).unwrap();
        },
        super::RepositoryVerificationExecutionOptions {
            task: Some((&runtime, Some(&caller))),
            declared_node: Some(
                frozen_plan
                    .node_permit(&root, &request, &runtime, Some(&caller))
                    .unwrap(),
            ),
            ..Default::default()
        },
    );
    let second = second.unwrap();
    assert!(!second.receipt.passed);
    assert_eq!(
        second.receipt.processes_spawned, 0,
        "fallback must stop at the actual child boundary"
    );
    assert!(
        second
            .receipt
            .execution_records
            .iter()
            .all(|record| !record.spawned)
    );
    assert_eq!(
        fs::read_to_string(root.join(".counter")).unwrap().trim(),
        "1"
    );
    fs::remove_dir_all(parent).unwrap();
}

fn assert_second_run_at_exact_boundary(identity_file: Option<&str>) {
    let label = identity_file.unwrap_or("unchanged");
    let (root, parent, request) = fixture(label);
    let first = run_unbound_verification(&root, &request).expect("first execution");
    assert_eq!(first.receipt.processes_spawned, 1);
    assert_eq!(
        fs::read_to_string(root.join(".counter"))
            .expect("counter")
            .trim(),
        "1"
    );

    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let worker_root = root.clone();
    let worker_request = request.clone();
    let worker = std::thread::spawn(move || {
        run_repository_verification_with_post_prepare(
            &worker_root,
            &worker_request,
            move |prepared| {
                assert!(
                    prepared.candidate_loaded,
                    "barrier requires a loaded reusable candidate"
                );
                ready_tx.send(()).expect("ready signal");
                release_rx
                    .recv_timeout(Duration::from_secs(10))
                    .expect("release after prepare");
            },
        )
    });
    let ready = ready_rx.recv_timeout(Duration::from_secs(10));
    let mutation = if ready.is_ok() {
        identity_file.map_or(Ok(()), |name| {
            let path = root.join(".ai").join(name);
            let mut bytes = fs::read(&path)?;
            bytes.push(b'\n');
            fs::write(path, bytes)
        })
    } else {
        Ok(())
    };
    let _ = release_tx.send(());
    let joined = worker.join();
    ready.expect("worker reached post-prepare barrier");
    mutation.expect("mutate identity bytes");
    let second = joined
        .expect("verification worker")
        .expect("second verification");
    let expected_count = if identity_file.is_some() { "2" } else { "1" };
    assert_eq!(
        second.receipt.nodes_reused,
        usize::from(identity_file.is_none())
    );
    assert_eq!(
        second.receipt.processes_spawned,
        usize::from(identity_file.is_some())
    );
    if identity_file.is_some() {
        assert_eq!(
            second.receipt.results[0].reason,
            "post_planning_binding_drift"
        );
    }
    assert_eq!(
        fs::read_to_string(root.join(".counter"))
            .expect("counter")
            .trim(),
        expected_count
    );
    fs::remove_dir_all(parent).expect("fixture cleanup");
}

#[test]
fn unchanged_identity_reuses_candidate_after_post_prepare_barrier() {
    assert_second_run_at_exact_boundary(None);
}

#[test]
fn cockpit_config_byte_drift_after_prepare_forces_execution() {
    assert_second_run_at_exact_boundary(Some("cockpit.toml"));
}

#[test]
fn project_config_byte_drift_after_prepare_forces_execution() {
    assert_second_run_at_exact_boundary(Some("project.json"));
}
