#[allow(dead_code)]
#[path = "support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
use cockpit_core::Digest;
use cockpit_protocol::{
    AssuranceLevel, RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationPolicy,
};
use cockpit_repository as repository;
use cockpit_repository::{
    WorkItemStartOptions, archive_work_item, attach, checkpoint_work_item,
    close_work_item_with_decision, finish_work_item, preflight_work_item,
    preflight_work_item_with_runtime_report, record_verification,
    record_work_item_governance_controls_with_runtime, repository_id, start_work_item_with_options,
};
use serde_json::Value;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};
use std::{env, fs, path::Path, process::Command, thread};

fn repository() -> tempfile::TempDir {
    repository_with_prefix(".tmp")
}

fn repository_with_prefix(prefix: &str) -> tempfile::TempDir {
    let directory = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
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
            .current_dir(directory.path())
            .status()
            .expect("git baseline commit")
            .success()
    );
    attach(directory.path()).expect("attach");
    directory
}

fn contract_path(root: &Path, id: &str) -> std::path::PathBuf {
    root.join(".ai/work-items/active")
        .join(format!("{id}.contract.json"))
}

fn batch_runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "1.0.1".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"lifecycle-cross-process-batch-start"),
    }
}

fn prepare_batch_start_member(
    root: &Path,
    work_item_id: &str,
) -> cockpit_protocol::TaskAuthorizationBatchReceipt {
    prepare_batch_start_member_for_command(root, work_item_id, "git diff --check", false)
}

fn prepare_batch_start_member_for_command(
    root: &Path,
    work_item_id: &str,
    command: &str,
    checkpoint: bool,
) -> cockpit_protocol::TaskAuthorizationBatchReceipt {
    let policy = TaskAuthorizationPolicy {
        schema_version: 1,
        agent_actor: "agent:cross-process-batch-worker".into(),
        authority_source: "conversation:cross-process-batch-fixture-owner".into(),
        allowed_actions: if checkpoint {
            vec!["checkpoint".into(), "run_verification".into()]
        } else {
            vec!["run_verification".into()]
        },
        closeout_actions: Vec::new(),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        public_target: None,
    };
    start_work_item_with_options(
        root,
        work_item_id,
        "exercise cross-process batch quota",
        "prove one member start quota is reserved atomically across processes",
        &["README.md".into()],
        &WorkItemStartOptions {
            task_authorization: Some(policy),
            authority: "authorized".into(),
            acceptance_criteria: vec!["one durable start reservation wins".into()],
            verification_commands: vec![command.into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start batch member Work Item");

    let contract_path = contract_path(root, work_item_id);
    preflight_work_item_with_runtime_report(root, &contract_path, &batch_runtime())
        .expect("preflight batch member Work Item");
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
        .expect("valid contract JSON");
    let summary: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{work_item_id}.summary.json")))
            .expect("summary"),
    )
    .expect("valid summary JSON");
    record_work_item_governance_controls_with_runtime(
        root,
        work_item_id,
        &serde_json::json!({"decisionEvidence":{
            "schemaVersion":1,
            "decisionId":"contract-preflight-review",
            "decision":"confirm_review",
            "workItemId":work_item_id,
            "repositoryId":repository_id(root),
            "contractDigest":cockpit_protocol::digest_json(&contract).expect("contract digest"),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),
            "recordedBy":"agent:test-recorder",
            "reason":"synthetic owner confirmation for isolated concurrency fixture"
        }}),
        &batch_runtime(),
    )
    .expect("record exact member owner review");

    if checkpoint {
        cockpit_repository::checkpoint_work_item_with_caller(
            root,
            work_item_id,
            &batch_runtime(),
            Some(&TaskAuthorizationCaller {
                schema_version: 1,
                actor: "agent:cross-process-batch-worker".into(),
                authority_source: "conversation:cross-process-batch-fixture-owner".into(),
                assurance: AssuranceLevel::SelfDeclared,
            }),
        )
        .expect("checkpoint the actually executed member");
    }

    let request = cockpit_protocol::TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository_id(root).to_string(),
        members: vec![cockpit_protocol::TaskAuthorizationBatchMemberRequest {
            work_item_id: work_item_id.into(),
            actions: vec!["run_verification".into()],
            expires_at: "2098-01-01T00:00:00Z".into(),
            budget: cockpit_protocol::TaskAuthorizationBatchBudget {
                start_quota: 1,
                retry_budget_by_check: std::collections::BTreeMap::from([(command.into(), 2)]),
            },
        }],
    };
    let manifest = cockpit_repository::prepare_task_authorization_batch_manifest(
        root,
        &request,
        &batch_runtime(),
    )
    .expect("prepare exact batch manifest");
    let review = cockpit_protocol::TaskAuthorizationBatchReview {
        schema_version: 1,
        repository_id: manifest.repository_id.clone(),
        manifest_digest: manifest.manifest_digest.clone(),
        decision: cockpit_protocol::TaskAuthorizationBatchDecision::ConfirmReview,
        reviewer_actor: "human:owner".into(),
        authority_source: "conversation:owner-confirmed-exact-manifest".into(),
        recorded_at: chrono::Utc::now().to_rfc3339(),
        reason: "confirm this exact isolated member and its one-start quota".into(),
    };
    cockpit_repository::record_task_authorization_batch_review(
        root,
        &manifest,
        &review,
        &batch_runtime(),
    )
    .expect("persist exact batch review")
}

fn prepare_finish_ready(root: &Path, work_item_id: &str) {
    start_work_item_with_options(
        root,
        work_item_id,
        "lifecycle concurrency fault injection",
        "prove lifecycle behavior under duplicate and interrupted calls",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["lifecycle writes are serialized and recoverable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(contract_path(root, work_item_id)).expect("contract"))
            .expect("contract JSON");
    assert!(contract.get("resourceContext").is_none());
    preflight_work_item(root, &contract_path(root, work_item_id)).expect("preflight");
    checkpoint_work_item(root, work_item_id).expect("checkpoint");
    record_verification(
        root,
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.87",
        &Digest::sha256_bytes(b"lifecycle-concurrency-runtime"),
    )
    .expect("verification");
}

fn read_active_json(root: &Path, id: &str, suffix: &str) -> Value {
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{id}.{suffix}.json"));
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("read {path:?}: {error}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("parse {path:?}: {error}"))
}

fn assert_business_error<T, E: std::fmt::Display>(result: &Result<T, E>) {
    if let Err(error) = result {
        let message = error.to_string();
        assert!(
            !message.contains("No such file or directory") && !message.contains("os error 2"),
            "concurrent loser must fail with a business-level result, not a raw filesystem race: {message}"
        );
    }
}

#[test]
fn same_process_finish_calls_are_serialized_and_json_remains_valid() {
    let directory = repository();
    let work_item_id = "WI-SAME-PROCESS-FINISH";
    prepare_finish_ready(directory.path(), work_item_id);

    let barrier = Arc::new(Barrier::new(2));
    let workers = (0..2)
        .map(|_| {
            let root = directory.path().to_path_buf();
            let barrier = Arc::clone(&barrier);
            let id = work_item_id.to_string();
            thread::spawn(move || {
                barrier.wait();
                finish_work_item(&root, &id)
            })
        })
        .collect::<Vec<_>>();
    let results = workers
        .into_iter()
        .map(|worker| worker.join().expect("finish worker thread"))
        .collect::<Vec<_>>();

    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    for result in &results {
        assert_business_error(result);
    }
    assert_eq!(
        read_active_json(directory.path(), work_item_id, "summary")["state"],
        "finish_ready"
    );
    assert_eq!(
        read_active_json(directory.path(), work_item_id, "outcome")["state"],
        "finish_ready"
    );
}

#[test]
fn cross_process_finish_calls_have_one_authoritative_commit() {
    if env::var_os("COCKPIT_LIFECYCLE_CHILD_ROOT").is_some() {
        return;
    }

    let directory = repository();
    let work_item_id = "WI-CROSS-PROCESS-FINISH";
    prepare_finish_ready(directory.path(), work_item_id);
    let gate = directory.path().join(".ai/lifecycle-child-start");
    let mut children = Vec::new();
    for index in 0..2 {
        let result_path = directory
            .path()
            .join(format!(".ai/lifecycle-child-result-{index}.json"));
        let child = Command::new(env::current_exe().expect("current test executable"))
            .args(["--exact", "cross_process_finish_child", "--nocapture"])
            .env("COCKPIT_LIFECYCLE_CHILD_ROOT", directory.path())
            .env("COCKPIT_LIFECYCLE_CHILD_ID", work_item_id)
            .env("COCKPIT_LIFECYCLE_CHILD_GATE", &gate)
            .env("COCKPIT_LIFECYCLE_CHILD_RESULT", &result_path)
            .spawn()
            .expect("spawn lifecycle child");
        children.push((child, result_path));
    }
    fs::write(&gate, b"go").expect("release lifecycle children");
    for (mut child, result_path) in children {
        assert!(child.wait().expect("wait lifecycle child").success());
        assert!(result_path.is_file(), "child did not record a result");
    }

    let results = fs::read_dir(directory.path().join(".ai"))
        .expect("read lifecycle result directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("lifecycle-child-result-")
        })
        .map(|entry| {
            let bytes = fs::read(entry.path()).expect("read child result");
            serde_json::from_slice::<Value>(&bytes).expect("parse child result")
        })
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 2);
    assert_eq!(
        results.iter().filter(|result| result["ok"] == true).count(),
        1
    );
    assert_eq!(
        read_active_json(directory.path(), work_item_id, "summary")["state"],
        "finish_ready"
    );
    assert_eq!(
        read_active_json(directory.path(), work_item_id, "outcome")["state"],
        "finish_ready"
    );
}

#[test]
fn cross_process_finish_child() {
    let Some(root) = env::var_os("COCKPIT_LIFECYCLE_CHILD_ROOT") else {
        return;
    };
    let id = env::var("COCKPIT_LIFECYCLE_CHILD_ID").expect("child Work Item id");
    let gate = env::var_os("COCKPIT_LIFECYCLE_CHILD_GATE").expect("child gate");
    let result_path = env::var_os("COCKPIT_LIFECYCLE_CHILD_RESULT").expect("child result");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !Path::new(&gate).exists() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for child gate"
        );
        thread::sleep(Duration::from_millis(2));
    }
    let result = finish_work_item(Path::new(&root), &id);
    let value = serde_json::json!({
        "ok": result.is_ok(),
        "error": result.err().map(|error| error.to_string()),
    });
    fs::write(
        result_path,
        serde_json::to_vec(&value).expect("encode child result"),
    )
    .expect("write child result");
}

#[test]
fn concurrent_member_start_reserves_one_quota_atomically() {
    if env::var_os("COCKPIT_BATCH_START_CHILD_ROOT").is_some() {
        return;
    }

    const WORK_ITEM_ID: &str = "WI-CROSS-PROCESS-BATCH-START";
    let directory = repository();
    let root = directory.path();
    let receipt = prepare_batch_start_member(root, WORK_ITEM_ID);
    let member = receipt
        .manifest
        .members
        .first()
        .expect("one explicitly reviewed member")
        .clone();
    let gate = root.join(".ai/batch-start-child-gate");
    let mut children = Vec::with_capacity(2);
    let mut ready_paths = Vec::with_capacity(2);
    let mut result_paths = Vec::with_capacity(2);
    let mut spawn_error = None;

    for index in 0..2 {
        let ready_path = root.join(format!(".ai/batch-start-child-ready-{index}"));
        let result_path = root.join(format!(".ai/batch-start-child-result-{index}.json"));
        let child = Command::new(env::current_exe().expect("current test executable"))
            .args(["--exact", "concurrent_member_start_child", "--nocapture"])
            .env("COCKPIT_BATCH_START_CHILD_ROOT", root)
            .env("COCKPIT_BATCH_START_CHILD_WI", WORK_ITEM_ID)
            .env(
                "COCKPIT_BATCH_START_CHILD_MANIFEST",
                receipt.manifest.manifest_digest.to_string(),
            )
            .env(
                "COCKPIT_BATCH_START_CHILD_OPERATION",
                format!("run-{index}"),
            )
            .env("COCKPIT_BATCH_START_CHILD_ACTOR", &member.actor)
            .env(
                "COCKPIT_BATCH_START_CHILD_AUTHORITY",
                &member.authority_source,
            )
            .env("COCKPIT_BATCH_START_CHILD_GATE", &gate)
            .env("COCKPIT_BATCH_START_CHILD_READY", &ready_path)
            .env("COCKPIT_BATCH_START_CHILD_RESULT", &result_path)
            .spawn();
        match child {
            Ok(child) => {
                children.push(child);
                ready_paths.push(ready_path);
                result_paths.push(result_path);
            }
            Err(error) => {
                spawn_error = Some(error.to_string());
                break;
            }
        }
    }

    if children.len() != 2 {
        let _ = fs::write(&gate, b"release");
        for mut child in children {
            let _ = child.wait();
        }
        panic!("must spawn both quota contenders: {spawn_error:?}");
    }

    let ready_deadline = Instant::now() + Duration::from_secs(15);
    while !ready_paths.iter().all(|path| path.is_file()) && Instant::now() < ready_deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let both_ready = ready_paths.iter().all(|path| path.is_file());
    let gate_result = fs::write(&gate, b"release");
    let child_statuses = children
        .into_iter()
        .map(|mut child| child.wait().expect("wait for quota contender process"))
        .collect::<Vec<_>>();

    assert!(
        both_ready,
        "both independent processes must reach the barrier"
    );
    gate_result.expect("release both independent contenders");
    assert!(
        child_statuses.iter().all(std::process::ExitStatus::success),
        "both child test processes must finish cleanly: {child_statuses:?}"
    );

    let results = result_paths
        .iter()
        .map(|path| {
            let bytes = fs::read(path).unwrap_or_else(|error| panic!("read {path:?}: {error}"));
            serde_json::from_slice::<Value>(&bytes)
                .unwrap_or_else(|error| panic!("parse {path:?}: {error}"))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        results.iter().filter(|result| result["ok"] == true).count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result["ok"] == false)
            .count(),
        1
    );
    assert!(
        results
            .iter()
            .filter_map(|result| result["error"].as_str())
            .any(|error| error.contains("start_quota_exhausted"))
    );

    let ledger = cockpit_repository::inspect_task_authorization_batch_member(
        root,
        &receipt.manifest.manifest_digest,
        WORK_ITEM_ID,
        &batch_runtime(),
    )
    .expect("read durable member ledger");
    assert_eq!(ledger.starts_used, 1);
    assert_eq!(ledger.start_quota, 1);
    assert_eq!(ledger.events.len(), 1);
    assert_eq!(
        ledger.events[0].kind,
        cockpit_protocol::TaskAuthorizationBatchEventKind::StartReserved
    );
}

#[test]
fn concurrent_member_start_child() {
    let Some(root) = env::var_os("COCKPIT_BATCH_START_CHILD_ROOT") else {
        return;
    };
    let work_item_id = env::var("COCKPIT_BATCH_START_CHILD_WI").expect("Work Item id");
    let manifest_digest = env::var("COCKPIT_BATCH_START_CHILD_MANIFEST")
        .expect("manifest digest")
        .parse::<Digest>()
        .expect("valid manifest digest");
    let operation_id = env::var("COCKPIT_BATCH_START_CHILD_OPERATION").expect("operation id");
    let actor = env::var("COCKPIT_BATCH_START_CHILD_ACTOR").expect("member actor");
    let authority_source =
        env::var("COCKPIT_BATCH_START_CHILD_AUTHORITY").expect("member authority source");
    let gate = env::var_os("COCKPIT_BATCH_START_CHILD_GATE").expect("start gate");
    let ready = env::var_os("COCKPIT_BATCH_START_CHILD_READY").expect("ready marker");
    let result_path = env::var_os("COCKPIT_BATCH_START_CHILD_RESULT").expect("result path");
    fs::write(&ready, b"ready").expect("signal child ready");

    let deadline = Instant::now() + Duration::from_secs(30);
    while !Path::new(&gate).exists() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for parent to release quota barrier"
        );
        thread::sleep(Duration::from_millis(5));
    }

    let request = cockpit_protocol::TaskAuthorizationBatchStartRequest {
        schema_version: 1,
        manifest_digest,
        work_item_id,
        operation_id,
        action: "run_verification".into(),
        caller: TaskAuthorizationCaller {
            schema_version: 1,
            actor,
            authority_source,
            assurance: AssuranceLevel::SelfDeclared,
        },
    };
    let result = cockpit_repository::reserve_task_authorization_batch_start(
        Path::new(&root),
        &request,
        &batch_runtime(),
    );
    let value = match result {
        Ok(_) => serde_json::json!({"ok":true}),
        Err(error) => serde_json::json!({"ok":false,"error":error.to_string()}),
    };
    fs::write(
        result_path,
        serde_json::to_vec(&value).expect("encode contender result"),
    )
    .expect("write contender result");
}

struct OwnedExecutionWorkers {
    children: Vec<std::process::Child>,
    gate: std::path::PathBuf,
}

impl Drop for OwnedExecutionWorkers {
    fn drop(&mut self) {
        let _ = fs::write(&self.gate, b"release");
        let deadline = Instant::now() + Duration::from_secs(30);
        for child in &mut self.children {
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

#[test]
fn distinct_members_run_concurrently_and_keep_partial_results() {
    let directory = repository_with_prefix("distinct native execution ");
    let root = directory
        .path()
        .canonicalize()
        .expect("canonical execution fixture");
    let executable = env::current_exe().expect("real test executable");
    let tools = root.join(".ai/test-tools");
    fs::create_dir_all(&tools).unwrap();
    let staged_executable = tools.join(format!("distinct-leaf{}", env::consts::EXE_SUFFIX));
    fs::copy(&executable, &staged_executable)
        .expect("stage the real test executable in a spaced directory");
    assert!(staged_executable.to_string_lossy().contains(' '));
    let program = format!("./.ai/test-tools/distinct-leaf{}", env::consts::EXE_SUFFIX);
    let declaration = format!("{program} --exact distinct_member_execution_leaf --nocapture");
    let (parsed_program, parsed_args) = cockpit_protocol::parse_verification_argv(&declaration)
        .expect("fixture path must fit the existing finite native argv declaration");
    assert_eq!(parsed_program, program);
    assert_eq!(
        parsed_args,
        ["--exact", "distinct_member_execution_leaf", "--nocapture"]
    );
    let ids = ["WI-DISTINCT-EXECUTION-A", "WI-DISTINCT-EXECUTION-B"];
    for id in ids {
        prepare_batch_start_member_for_command(&root, id, &declaration, true);
    }
    let request = cockpit_protocol::TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        members: ids
            .map(|id| cockpit_protocol::TaskAuthorizationBatchMemberRequest {
                work_item_id: id.into(),
                actions: vec!["run_verification".into()],
                expires_at: "2098-01-01T00:00:00Z".into(),
                budget: cockpit_protocol::TaskAuthorizationBatchBudget {
                    start_quota: 1,
                    retry_budget_by_check: std::collections::BTreeMap::from([(
                        declaration.clone(),
                        0,
                    )]),
                },
            })
            .to_vec(),
    };
    let manifest = cockpit_repository::prepare_task_authorization_batch_manifest(
        &root,
        &request,
        &batch_runtime(),
    )
    .unwrap();
    let receipt = cockpit_repository::record_task_authorization_batch_review(&root, &manifest,
        &cockpit_protocol::TaskAuthorizationBatchReview {
            schema_version: 1, repository_id: manifest.repository_id.clone(),
            manifest_digest: manifest.manifest_digest.clone(),
            decision: cockpit_protocol::TaskAuthorizationBatchDecision::ConfirmReview,
            reviewer_actor: "human:synthetic-fixture-owner".into(),
            authority_source: "isolated-two-member-execution-fixture".into(),
            recorded_at: chrono::Utc::now().to_rfc3339(),
            reason: "review precisely these two actual-execution members and their separate one-start quotas".into(),
        }, &batch_runtime()).unwrap();
    let gate = root.join(".ai/distinct-execution-release");
    assert_ne!(
        receipt.manifest.members[0].parent_grant_id,
        receipt.manifest.members[1].parent_grant_id
    );
    let mut owned = OwnedExecutionWorkers {
        children: Vec::new(),
        gate: gate.clone(),
    };
    for (index, id) in ids.iter().enumerate() {
        owned.children.push(
            Command::new(&executable)
                .current_dir(&root)
                .args(["--exact", "distinct_member_execution_worker", "--nocapture"])
                .env("COCKPIT_DISTINCT_EXEC_ROOT", &root)
                .env("COCKPIT_DISTINCT_EXEC_WI", id)
                .env("COCKPIT_DISTINCT_EXEC_INDEX", index.to_string())
                .env(
                    "COCKPIT_DISTINCT_EXEC_MANIFEST",
                    receipt.manifest.manifest_digest.to_string(),
                )
                .env("COCKPIT_DISTINCT_EXEC_PROGRAM", &program)
                .env("COCKPIT_DISTINCT_EXEC_CHECK", &declaration)
                .stdout(std::process::Stdio::null())
                .spawn()
                .expect("spawn owned native-execution worker"),
        );
    }
    let markers = [
        root.join(".ai/distinct-execution-started-0.json"),
        root.join(".ai/distinct-execution-started-1.json"),
    ];
    let deadline = Instant::now() + Duration::from_secs(30);
    let started = loop {
        let observed = markers
            .iter()
            .map(|path| read_distinct_started_marker(path))
            .collect::<Result<Vec<_>, _>>()
            .expect("a published marker must be complete valid JSON");
        if observed.iter().all(Option::is_some) {
            break observed.into_iter().map(Option::unwrap).collect::<Vec<_>>();
        }
        assert!(
            Instant::now() < deadline,
            "both real declared leaf commands must reach the barrier"
        );
        assert!(
            !owned
                .children
                .iter_mut()
                .any(|child| child.try_wait().unwrap().is_some()),
            "an executor worker exited before both real leaf markers were published"
        );
        thread::sleep(Duration::from_millis(10));
    };
    for (marker, id) in started.iter().zip(ids) {
        assert_eq!(marker["workItemId"], id);
        assert!(marker["pid"].as_u64().is_some_and(|pid| pid > 0));
    }
    assert_ne!(
        started[0]["pid"], started[1]["pid"],
        "distinct real OS leaf processes"
    );
    eprintln!("overlapping native leaf processes before release: {started:?}");
    assert!(
        owned
            .children
            .iter_mut()
            .all(|child| child.try_wait().unwrap().is_none()),
        "both executor workers remain live before release"
    );
    assert!(!root.join(".ai/distinct-execution-finished-0").exists());
    assert!(!root.join(".ai/distinct-execution-finished-1").exists());
    fs::write(&gate, b"release").unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    for child in &mut owned.children {
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success(), "worker failed: {status}");
                break;
            }
            assert!(
                Instant::now() < deadline,
                "native executor worker exceeded bounded completion"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
    for (index, id) in ids.iter().enumerate() {
        let result_path = root.join(format!(".ai/distinct-execution-result-{index}.json"));
        let bytes = fs::read(&result_path).expect("real native execution receipt");
        let result: Value = serde_json::from_slice(&bytes).unwrap();
        let expected = if index == 0 { 17 } else { 0 };
        assert_eq!(
            result["nativeReceipt"]["executionRecords"][0]["exitCode"],
            expected
        );
        assert_eq!(result["nativeReceipt"]["passed"], index == 1);
        assert_eq!(result["nativeReceipt"]["nodesExecuted"], 1);
        let ledger = cockpit_repository::inspect_task_authorization_batch_member(
            &root,
            &manifest.manifest_digest,
            id,
            &batch_runtime(),
        )
        .unwrap();
        assert_eq!(ledger.starts_used, 1);
        assert_eq!(ledger.start_quota, 1);
        assert_eq!(ledger.authorization_state, "active");
        assert_eq!(
            ledger.events.len(),
            3,
            "one start, one check and one actual outcome per member"
        );
        let outcome = ledger.events.last().unwrap();
        assert_eq!(
            outcome.kind,
            cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
        );
        assert_eq!(
            outcome.outcome,
            Some(if index == 0 {
                cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed
            } else {
                cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Passed
            })
        );
        assert_eq!(outcome.evidence_digest, Some(Digest::sha256_bytes(&bytes)));
        assert_eq!(outcome.attempt, Some(1));
        assert_eq!(outcome.work_item_id, *id);
        eprintln!(
            "native member result: member={id}, workerPid={}, exitCode={expected}, startsUsed={}, events={}, evidenceDigest={}",
            result["workerPid"],
            ledger.starts_used,
            ledger.events.len(),
            outcome.evidence_digest.as_ref().unwrap()
        );
    }
}

#[test]
fn distinct_member_execution_worker() {
    let Some(root) = env::var_os("COCKPIT_DISTINCT_EXEC_ROOT") else {
        return;
    };
    let root = Path::new(&root);
    assert_eq!(
        env::current_dir().unwrap().canonicalize().unwrap(),
        root.canonicalize().unwrap(),
        "the native leaf's relative program must resolve from the fixture worker cwd"
    );
    let id = env::var("COCKPIT_DISTINCT_EXEC_WI").unwrap();
    let index = env::var("COCKPIT_DISTINCT_EXEC_INDEX").unwrap();
    let digest: Digest = env::var("COCKPIT_DISTINCT_EXEC_MANIFEST")
        .unwrap()
        .parse()
        .unwrap();
    let command = env::var("COCKPIT_DISTINCT_EXEC_CHECK").unwrap();
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:cross-process-batch-worker".into(),
        authority_source: "conversation:cross-process-batch-fixture-owner".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let operation = format!("actual-execution-{index}");
    cockpit_repository::reserve_task_authorization_batch_start(
        root,
        &cockpit_protocol::TaskAuthorizationBatchStartRequest {
            schema_version: 1,
            manifest_digest: digest.clone(),
            work_item_id: id.clone(),
            operation_id: operation.clone(),
            action: "run_verification".into(),
            caller: caller.clone(),
        },
        &batch_runtime(),
    )
    .unwrap();
    let attempt = cockpit_repository::reserve_task_authorization_batch_check_attempt(
        root,
        &cockpit_protocol::TaskAuthorizationBatchCheckRequest {
            schema_version: 1,
            manifest_digest: digest.clone(),
            work_item_id: id.clone(),
            operation_id: operation.clone(),
            check_id: command.clone(),
            caller: caller.clone(),
        },
        &batch_runtime(),
    )
    .unwrap();
    let run = crate::declared_verification_fixture::run_declared_request(
        root,
        &cockpit_repository::RepositoryVerificationRequest {
            node_id: "project-command-0".into(),
            program: env::var("COCKPIT_DISTINCT_EXEC_PROGRAM").unwrap(),
            args: vec![
                "--exact".into(),
                "distinct_member_execution_leaf".into(),
                "--nocapture".into(),
            ],
            scope: vec!["README.md".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: batch_runtime().runtime_digest.to_string(),
            base_commit: crate::declared_verification_fixture::declared_base_revision(root, &id),
            workers: 1,
            work_item_id: Some(id.clone()),
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
        },
        &batch_runtime(),
        Some(&caller),
        |_node, _pid, _started| Ok(()),
    )
    .expect("actual admitted native command execution");
    let passed = run.receipt.passed;
    let bytes = serde_json::to_vec_pretty(
        &serde_json::json!({"workerPid":std::process::id(),"nativeReceipt":run.receipt}),
    )
    .unwrap();
    let result = root.join(format!(".ai/distinct-execution-result-{index}.json"));
    fs::write(&result, &bytes).unwrap();
    cockpit_repository::record_task_authorization_batch_check_outcome(
        root,
        &cockpit_protocol::TaskAuthorizationBatchOutcomeRequest {
            schema_version: 1,
            manifest_digest: digest,
            work_item_id: id,
            operation_id: operation,
            check_id: command,
            attempt: attempt.attempt.expect("reserved actual attempt"),
            outcome: if passed {
                cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Passed
            } else {
                cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed
            },
            evidence_ref: format!("local:{}", result.display()),
            evidence_digest: Digest::sha256_bytes(&bytes),
            reason: "Exact returned native executor receipt, not a caller-invented process result"
                .into(),
            caller,
        },
        &batch_runtime(),
    )
    .unwrap();
}

fn publish_distinct_started_marker(path: &Path, value: &Value) {
    use std::io::Write;
    let mut pending = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    pending
        .write_all(&serde_json::to_vec(value).unwrap())
        .unwrap();
    pending.flush().unwrap();
    pending
        .persist(path)
        .expect("publish the complete marker atomically");
}

fn read_distinct_started_marker(path: &Path) -> Result<Option<Value>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[test]
fn incomplete_distinct_execution_marker_never_releases_the_barrier() {
    use std::io::Write;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("started.json");
    let mut pending = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
    pending.write_all(b"{").unwrap();
    pending.flush().unwrap();
    assert!(
        read_distinct_started_marker(&path).unwrap().is_none(),
        "an incomplete private staging file cannot release the barrier"
    );
    fs::write(&path, b"{").unwrap();
    assert!(
        read_distinct_started_marker(&path).is_err(),
        "a corrupt published marker must fail, not be swallowed as not-ready"
    );
    fs::remove_file(&path).unwrap();
    let expected = serde_json::json!({"pid":123,"workItemId":"WI-MARKER-FIXTURE"});
    publish_distinct_started_marker(&path, &expected);
    assert_eq!(read_distinct_started_marker(&path).unwrap(), Some(expected));
}

#[test]
fn distinct_member_execution_leaf() {
    let Some(root) = env::var_os("COCKPIT_DISTINCT_EXEC_ROOT") else {
        return;
    };
    let root = Path::new(&root);
    let index = env::var("COCKPIT_DISTINCT_EXEC_INDEX").unwrap();
    publish_distinct_started_marker(
        &root.join(format!(".ai/distinct-execution-started-{index}.json")),
        &serde_json::json!({"pid":std::process::id(),"workItemId":env::var("COCKPIT_DISTINCT_EXEC_WI").unwrap()}),
    );
    let gate = root.join(".ai/distinct-execution-release");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !gate.is_file() {
        assert!(Instant::now() < deadline, "real leaf barrier expired");
        thread::sleep(Duration::from_millis(10));
    }
    fs::write(
        root.join(format!(".ai/distinct-execution-finished-{index}")),
        b"finished",
    )
    .unwrap();
    std::process::exit(if index == "0" { 17 } else { 0 });
}

#[test]
fn concurrent_archive_and_close_have_single_commit_each() {
    let directory = repository();
    let work_item_id = "WI-ARCHIVE-CLOSE-RACE";
    prepare_finish_ready(directory.path(), work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");

    let barrier = Arc::new(Barrier::new(2));
    let archive_workers = (0..2)
        .map(|_| {
            let root = directory.path().to_path_buf();
            let barrier = Arc::clone(&barrier);
            let id = work_item_id.to_string();
            thread::spawn(move || {
                barrier.wait();
                archive_work_item(&root, &id)
            })
        })
        .collect::<Vec<_>>();
    let archive_results = archive_workers
        .into_iter()
        .map(|worker| worker.join().expect("archive worker thread"))
        .collect::<Vec<_>>();
    assert_eq!(
        archive_results
            .iter()
            .filter(|result| result.is_ok())
            .count(),
        1
    );
    for result in &archive_results {
        assert_business_error(result);
    }
    let manifest = directory
        .path()
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest_value: Value =
        serde_json::from_slice(&fs::read(manifest).expect("archive manifest"))
            .expect("valid archive manifest");
    assert_eq!(manifest_value["state"], "archived");

    let barrier = Arc::new(Barrier::new(2));
    let close_workers = (0..2)
        .map(|_| {
            let root = directory.path().to_path_buf();
            let barrier = Arc::clone(&barrier);
            let id = work_item_id.to_string();
            thread::spawn(move || {
                barrier.wait();
                close_work_item_with_decision(&root, &id, "approved")
            })
        })
        .collect::<Vec<_>>();
    let close_results = close_workers
        .into_iter()
        .map(|worker| worker.join().expect("close worker thread"))
        .collect::<Vec<_>>();
    assert_eq!(
        close_results.iter().filter(|result| result.is_ok()).count(),
        1
    );
    for result in &close_results {
        assert_business_error(result);
    }
    let decision = directory
        .path()
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let _: Value = serde_json::from_slice(&fs::read(decision).expect("close decision"))
        .expect("valid close decision");
}

#[test]
fn missing_or_corrupt_projections_fail_closed_before_commit() {
    let directory = repository();
    let missing_id = "WI-MISSING-OUTCOME";
    prepare_finish_ready(directory.path(), missing_id);
    finish_work_item(directory.path(), missing_id).expect("finish missing projection fixture");
    fs::remove_file(
        directory
            .path()
            .join(".ai/work-items/active")
            .join(format!("{missing_id}.outcome.json")),
    )
    .expect("remove active outcome");
    assert!(archive_work_item(directory.path(), missing_id).is_err());
    assert!(
        !directory
            .path()
            .join(".ai/work-items/archive")
            .join(format!("{missing_id}.archive.json"))
            .exists()
    );

    let corrupt_id = "WI-CORRUPT-ARCHIVE";
    prepare_finish_ready(directory.path(), corrupt_id);
    finish_work_item(directory.path(), corrupt_id).expect("finish corrupt projection fixture");
    archive_work_item(directory.path(), corrupt_id).expect("archive corrupt projection fixture");
    let manifest = directory
        .path()
        .join(".ai/work-items/archive")
        .join(format!("{corrupt_id}.archive.json"));
    fs::write(&manifest, b"{}").expect("corrupt archive manifest");
    assert!(close_work_item_with_decision(directory.path(), corrupt_id, "approved").is_err());
    assert!(
        !directory
            .path()
            .join(".ai/decisions")
            .join(format!("{corrupt_id}.close.json"))
            .exists()
    );
}

#[test]
fn unrelated_corrupt_archived_outcome_does_not_block_start_or_preflight() {
    let directory = repository();
    let root = directory.path();
    let archived_id = "WI-SYNTHETIC-DAMAGED-ARCHIVE";
    prepare_finish_ready(root, archived_id);
    finish_work_item(root, archived_id).expect("finish the synthetic predecessor");
    archive_work_item(root, archived_id).expect("archive the synthetic predecessor");
    let archive = root.join(".ai/work-items/archive");
    let outcome = archive.join(format!("{archived_id}.outcome.json"));
    fs::write(&outcome, b"{malformed synthetic outcome")
        .expect("corrupt only the archived Outcome");
    let archive_bytes = || {
        fs::read_dir(&archive)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let corrupted = archive_bytes();

    let new_id = "WI-SYNTHETIC-INDEPENDENT";
    start_work_item_with_options(
        root,
        new_id,
        "start independent source Work Item",
        "a damaged historical Outcome must not decide unrelated work",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["independent scope passes preflight".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("a trusted disjoint archived Contract does not block start");
    let preflight = preflight_work_item(root, &contract_path(root, new_id))
        .expect("current Work Item reaches normal preflight");
    assert_ne!(
        preflight.state,
        cockpit_core::DecisionState::Red,
        "{preflight:?}"
    );
    checkpoint_work_item(root, new_id).expect("checkpoint the unrelated current Work Item");
    assert_eq!(
        archive_bytes(),
        corrupted,
        "unrelated operations do not alter history"
    );

    let overlap_id = "WI-SYNTHETIC-OVERLAP";
    let overlap = start_work_item_with_options(
        root,
        overlap_id,
        "attempt overlapping scope",
        "a damaged Outcome must not hide the actual scope conflict",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["bound scope conflict is reported".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect_err("the archived Contract still governs overlapping work")
    .to_string();
    assert!(
        overlap.contains(&format!("archived_work_item_scope_conflict:{archived_id}")),
        "{overlap}"
    );
    assert!(!contract_path(root, overlap_id).exists());

    let error = close_work_item_with_decision(root, archived_id, "approved")
        .expect_err("the actual damaged archive must not close")
        .to_string();
    assert!(
        error.contains("archived outcome digest does not match manifest"),
        "target close must refuse damaged Outcome bytes: {error}"
    );
    assert!(
        !root
            .join(format!(".ai/decisions/{archived_id}.close.json"))
            .exists()
    );
    assert_eq!(
        archive_bytes(),
        corrupted,
        "refusal leaves all archived bytes intact"
    );
}
