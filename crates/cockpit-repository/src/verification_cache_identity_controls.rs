#[cfg(not(target_os = "macos"))]
use super::run_repository_verification_with_post_prepare;
use super::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, run_repository_verification,
};
use crate::{attach, confirm_profile_update};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn repository(name: &str) -> PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "cockpit-verification-service-{name}-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&root).expect("repository");
    fs::write(root.join("tracked.txt"), "before\n").expect("tracked file");
    fs::write(root.join(".gitignore"), ".counter\n").expect("ignore counter");
    run_git(&root, &["init", "-q"]);
    run_git(&root, &["config", "core.autocrlf", "false"]);
    run_git(&root, &["add", "."]);
    run_git(
        &root,
        &[
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    root
}

fn run_git(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .status()
            .expect("git")
            .success()
    );
}

fn request(
    program: &str,
    args: Vec<String>,
    policy: RepositoryVerificationPolicy,
) -> RepositoryVerificationRequest {
    RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program: program.into(),
        args,
        scope: vec!["**".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: format!("sha256:{}", "a".repeat(64)),
        base_commit: None,
        workers: 1,
        work_item_id: None,
        timeout_seconds: None,
        policy,
    }
}

fn compile_native_verification_fixture(executable: &Path, source: &str) {
    let directory = tempfile::tempdir().expect("isolated native verifier source");
    let source_path = directory.path().join("fixture.rs");
    fs::write(&source_path, source).expect("write native verification fixture");
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", "-D", "warnings"])
        .arg(&source_path)
        .arg("-o")
        .arg(executable)
        .output()
        .expect("compile native verification fixture");
    assert!(output.status.success(), "{output:?}");
}

const VERIFICATION_FIXTURE_COUNTER: &str = r#"
fn increment_counter() {
    use std::{fs, io::ErrorKind};
    let previous = match fs::read_to_string(".counter") {
        Ok(value) => value.trim().parse::<u64>().expect("valid fixture counter"),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => panic!("read fixture counter: {error}"),
    };
    fs::write(".counter", format!("{}\n", previous + 1)).expect("write fixture counter");
}
"#;

fn compile_native_counter_fixture(executable: &Path) {
    let source = [
        VERIFICATION_FIXTURE_COUNTER,
        "fn main() { increment_counter(); }",
    ]
    .concat();
    compile_native_verification_fixture(executable, &source);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn drift_after_an_initial_fresh_plan_forces_a_real_execution_fallback() {
    let root = repository("fresh-drift");
    let tool = root
        .parent()
        .expect("fixture parent")
        .join(format!("cockpit-large-tool-{}", std::process::id()));
    compile_native_counter_fixture(&tool);
    attach(&root).expect("attach");
    let program = tool.to_string_lossy().into_owned();
    confirm_profile_update(&root, &program, &[]).expect("confirm");
    let request = request(
        &program,
        vec![],
        RepositoryVerificationPolicy::ProfileAuthorized,
    );
    let first = run_repository_verification(&root, &request).expect("first");
    assert_eq!(first.receipt.processes_spawned, 1);

    let second = run_repository_verification_with_post_prepare(&root, &request, |prepared| {
        assert!(prepared.candidate_loaded);
        fs::write(root.join("tracked.txt"), "drifted\n").expect("drift");
    })
    .expect("second");

    assert_eq!(second.receipt.nodes_reused, 0);
    assert_eq!(second.receipt.processes_spawned, 1);
    assert_eq!(
        second.receipt.results[0].reason,
        "post_planning_binding_drift"
    );
    assert_eq!(
        fs::read_to_string(root.join(".counter"))
            .expect("counter")
            .trim(),
        "2"
    );
    fs::remove_file(tool).expect("cleanup tool");
    fs::remove_dir_all(root).expect("cleanup");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn executable_path_swap_cannot_change_the_bytes_that_are_executed() {
    use std::time::Duration;

    let root = repository("pinned-executable");
    let suffix = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let fixture_parent = root.parent().expect("fixture parent");
    let tool = fixture_parent.join(format!(
        "cockpit-pinned-tool-{}-{suffix}",
        std::process::id()
    ));
    let backup = tool.with_extension("original");
    let malicious = tool.with_extension("replacement");
    let displaced = tool.with_extension("displaced");
    let armed = tool.with_extension("armed");
    let started = tool.with_extension("started");
    let proceed = tool.with_extension("proceed");
    let original = format!(
        r#"{VERIFICATION_FIXTURE_COUNTER}
fn main() {{
    use std::{{fs, path::Path, thread, time::Duration}};
    if Path::new({armed:?}).is_file() {{
        fs::write({started:?}, b"started\n").expect("signal pinned verifier start");
        while !Path::new({proceed:?}).is_file() {{
            thread::sleep(Duration::from_millis(10));
        }}
    }}
    increment_counter();
}}"#,
    );
    let replacement = format!(
        r#"fn main() {{
    std::fs::write({started:?}, b"started\n").expect("signal replacement verifier start");
    std::fs::write(".counter", b"replacement\n").expect("record replacement execution");
}}"#,
    );
    compile_native_verification_fixture(&tool, &original);
    compile_native_verification_fixture(&malicious, &replacement);

    attach(&root).expect("attach");
    let program = tool.to_string_lossy().into_owned();
    confirm_profile_update(&root, &program, &[]).expect("confirm");
    let request = request(
        &program,
        vec![],
        RepositoryVerificationPolicy::ProfileAuthorized,
    );
    let first = run_repository_verification(&root, &request).expect("first");
    assert!(first.receipt.passed);
    assert_eq!(first.receipt.receipt_candidates.len(), 1);

    fs::write(&armed, b"armed\n").expect("arm original");
    let receipt_path = fs::read_dir(root.join(".ai/evidence/reuse/receipts"))
        .expect("receipt directory")
        .next()
        .expect("receipt entry")
        .expect("receipt path")
        .path();

    fs::remove_file(receipt_path).expect("force a real execution");
    let worker_root = root.clone();
    let worker_request = request.clone();
    let worker_tool = tool.clone();
    let worker_malicious = malicious.clone();
    let worker_backup = backup.clone();
    let worker = std::thread::spawn(move || {
        run_repository_verification_with_post_prepare(&worker_root, &worker_request, |prepared| {
            assert!(!prepared.candidate_loaded);
            fs::rename(&worker_tool, &worker_backup).expect("preserve original path");
            fs::rename(&worker_malicious, &worker_tool).expect("replace executable path");
        })
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !started.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let started_on_time = started.exists();
    if !started_on_time {
        fs::write(&proceed, b"proceed\n").expect("release delayed original command");
        let _ = worker.join().expect("join delayed verification thread");
        panic!("the pinned command must start");
    }
    fs::rename(&tool, &displaced).expect("remove replacement");
    fs::rename(&backup, &tool).expect("restore original path");
    fs::write(&proceed, b"proceed\n").expect("release original command");

    let second = worker.join().expect("verification thread").expect("second");
    assert!(second.receipt.passed);
    assert_eq!(second.receipt.processes_spawned, 1);
    assert_eq!(
        fs::read_to_string(root.join(".counter"))
            .expect("counter")
            .trim(),
        "2"
    );

    for path in [tool, displaced, armed, started, proceed] {
        fs::remove_file(path).expect("cleanup fixture");
    }
    fs::remove_dir_all(root).expect("cleanup repository");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn fresh_plan_with_persistent_executable_drift_executes_and_receipts_new_bytes() {
    let root = repository("persistent-executable-drift");
    fs::write(root.join(".gitignore"), ".counter\n.executed\n").expect("ignore execution log");
    run_git(&root, &["add", ".gitignore"]);
    run_git(
        &root,
        &[
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit@example.invalid",
            "commit",
            "--amend",
            "--no-edit",
            "-q",
        ],
    );
    let suffix = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let fixture_parent = root.parent().expect("fixture parent");
    let tool = fixture_parent.join(format!(
        "cockpit-drifting-tool-{}-{suffix}",
        std::process::id()
    ));
    let original = tool.with_extension("original");
    let replacement = tool.with_extension("replacement");
    compile_native_verification_fixture(
        &tool,
        r#"use std::io::Write;
fn main() {
    std::fs::OpenOptions::new().create(true).append(true).open(".executed")
        .unwrap().write_all(b"A\n").unwrap();
}"#,
    );
    compile_native_verification_fixture(
        &replacement,
        &format!(
            r#"use std::{{env, ffi::OsStr, io::Write}};
fn main() {{
    let executable = env::args_os().next().expect("executable argument");
    let result = if executable == OsStr::new({tool:?}) {{ b"UNPINNED\n".as_slice() }} else {{ b"B\n".as_slice() }};
    std::fs::OpenOptions::new().create(true).append(true).open(".executed")
        .unwrap().write_all(result).unwrap();
}}"#,
        ),
    );

    attach(&root).expect("attach");
    let program = tool.to_string_lossy().into_owned();
    confirm_profile_update(&root, &program, &[]).expect("confirm");
    let request = request(
        &program,
        vec![],
        RepositoryVerificationPolicy::ProfileAuthorized,
    );
    let first = run_repository_verification(&root, &request).expect("first");
    assert!(first.receipt.passed);
    assert_eq!(first.receipt.processes_spawned, 1);

    let second = run_repository_verification_with_post_prepare(&root, &request, |prepared| {
        assert!(prepared.candidate_loaded);
        fs::rename(&tool, &original).expect("preserve original");
        fs::rename(&replacement, &tool).expect("install replacement");
    })
    .expect("second");
    assert!(second.receipt.passed);
    assert_eq!(second.receipt.nodes_reused, 0);
    assert_eq!(second.receipt.processes_spawned, 1);
    assert_eq!(
        second.receipt.results[0].reason,
        "post_planning_binding_drift"
    );
    assert_eq!(
        fs::read_to_string(root.join(".executed")).expect("execution log"),
        "A\nB\n"
    );

    let third = run_repository_verification(&root, &request).expect("third");
    assert!(third.receipt.passed);
    assert_eq!(
        third.receipt.nodes_reused,
        if cfg!(target_os = "macos") { 0 } else { 1 }
    );
    assert_eq!(
        third.receipt.processes_spawned,
        if cfg!(target_os = "macos") { 1 } else { 0 }
    );
    #[cfg(target_os = "macos")]
    assert_eq!(
        fs::read_to_string(root.join(".executed")).expect("execution log"),
        "A\nB\nB\n"
    );

    for path in [tool, original] {
        fs::remove_file(path).expect("cleanup fixture");
    }
    fs::remove_dir_all(root).expect("cleanup repository");
}

fn cache_readback_outcome(
    result: &Result<crate::ReceiptStoreLoad, crate::ObserverError>,
    expected: &cockpit_evidence::ReusableReceipt,
) -> crate::mac_case_trace::Outcome {
    use crate::{ReceiptStoreLoad, mac_case_trace::Outcome};
    match result {
        Ok(ReceiptStoreLoad::Candidate { receipt, .. }) if **receipt == *expected => Outcome::Ok,
        Ok(ReceiptStoreLoad::Candidate { .. }) => Outcome::Mismatch,
        Ok(ReceiptStoreLoad::Unavailable { reason, .. }) => match reason.as_str() {
            "index_busy" => Outcome::StoreBusy,
            "evidence_missing" | "receipt_missing" => Outcome::StoreMissing,
            "index_commit_uncertain" => Outcome::StorePending,
            "index_invalid"
            | "receipt_invalid"
            | "store_path_invalid"
            | "store_binding_invalid"
            | "repository_identity_mismatch"
            | "profile_identity_mismatch"
            | "symlink_rejected" => Outcome::StoreInvalid,
            "index_unreadable" | "receipt_unreadable" | "store_path_unreadable" => {
                Outcome::StoreUnreadable
            }
            _ => Outcome::StoreUnavailable,
        },
        Err(_) => Outcome::Err,
    }
}

#[test]
fn optional_reuse_cache_write_error_keeps_execution_and_existing_reuse() {
    use crate::mac_case_trace::{Case, Outcome, Role, Stage, Trace};
    let trace = Trace::new(Case::Cache, Role::Parent);
    use crate::{
        VerificationContextInput, VerificationReuseAssessment, apply_optional_receipt_cache,
        assess_verification_reuse,
    };

    let root = trace.call(Stage::Fixture, || repository("cache-publication-refusal"));
    let tool_dir = tempfile::tempdir().unwrap();
    let tool = tool_dir.path().join("counter");
    trace.call(Stage::Compile, || compile_native_counter_fixture(&tool));
    trace.enter(Stage::Profile);
    attach(&root).unwrap();
    let program = tool.to_str().unwrap();
    confirm_profile_update(&root, program, &[]).unwrap();
    trace.returned(Stage::Profile, Outcome::Ok);
    let request = request(
        program,
        vec![],
        RepositoryVerificationPolicy::ProfileAuthorized,
    );
    let run = trace
        .classified(
            Stage::Execute,
            || run_repository_verification(&root, &request),
            |result| match result {
                Ok(result) if result.receipt.passed => Outcome::ReceiptPassed,
                Ok(_) => Outcome::ReceiptFailed,
                Err(_) => Outcome::Err,
            },
        )
        .unwrap();
    let mut receipt = run.receipt;
    assert!(receipt.passed);
    assert_eq!(receipt.processes_spawned, 1);
    let executed = receipt.execution_records.clone();
    let input = VerificationContextInput {
        program: request.program.clone(),
        args: request.args.clone(),
        command_digest: executed[0].command_digest.clone(),
        scope: request.scope.clone(),
        stage: request.stage.clone(),
        runner: request.runner.clone(),
        runtime_digest: request.runtime_digest.clone(),
        base_commit: request.base_commit.clone(),
    };
    let VerificationReuseAssessment::Authorized(authorization) = trace
        .classified(
            Stage::AssessReuse,
            || assess_verification_reuse(&root, &run.final_snapshot, &input),
            |result| match result {
                Ok(VerificationReuseAssessment::Authorized(_)) => Outcome::Authorized,
                Ok(VerificationReuseAssessment::Denied { .. }) => Outcome::Denied,
                Err(_) => Outcome::Err,
            },
        )
        .unwrap()
    else {
        panic!("native fixture must supply an authenticated profile and exact context")
    };
    let candidate = cockpit_evidence::ReusableReceipt::new(
        &request.node_id,
        true,
        authorization.context,
        receipt.results[0].output_digest.as_deref().unwrap(),
        100,
        200,
    )
    .unwrap();
    let original_reason = receipt.results[0].reason.clone();
    receipt.results[0].receipt_id = Some(candidate.receipt_id.clone());
    receipt.receipt_candidates = vec![candidate.clone()];
    let mut earlier = receipt.results[0].clone();
    earlier.node_id = "already-reused".into();
    earlier.reused = true;
    earlier.receipt_id = Some(format!("sha256:{}", "d".repeat(64)));
    receipt.results.push(earlier.clone());
    let mut published = receipt.clone();

    let mut writes = 0;
    trace.enter(Stage::RefusedWrite);
    let refusal = apply_optional_receipt_cache(&mut receipt, true, |_| {
        writes += 1;
        Err(crate::ObserverError::Read {
            path: root.join(".ai/evidence/reuse"),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        })
    });
    trace.returned(
        Stage::RefusedWrite,
        if refusal.unavailable {
            Outcome::Unavailable
        } else {
            Outcome::Ok
        },
    );
    assert_eq!(refusal.files_read, 0);
    assert!(refusal.unavailable);
    assert_eq!(writes, 1);
    assert_eq!(receipt.results[1], earlier);
    assert!(receipt.results[0].passed);
    assert!(!receipt.results[0].reused);
    assert!(receipt.results[0].receipt_id.is_none());
    assert!(receipt.receipt_candidates.is_empty());
    assert_eq!(receipt.results[0].reason, original_reason);
    assert_eq!(receipt.execution_records, executed);
    assert_eq!(receipt.processes_spawned, 1);
    assert!(receipt.passed);
    let mut wrong_node = published.results[0].clone();
    wrong_node.node_id = "not-the-candidate-node".into();
    published.results.push(wrong_node);
    let binding = crate::ReceiptStoreBinding {
        repository_id: crate::repository_id(&root).to_string(),
        profile_digest: candidate.context.profile_digest.clone(),
        node_id: candidate.node_id.clone(),
    };
    let mut successful_writes = 0;
    trace.enter(Stage::PublishedWrite);
    let publication = apply_optional_receipt_cache(&mut published, true, |entry| {
        successful_writes += 1;
        crate::persist_reusable_receipt(&root, &binding, entry)
    });
    trace.returned(
        Stage::PublishedWrite,
        if publication.unavailable {
            Outcome::Unavailable
        } else {
            Outcome::Ok
        },
    );
    assert_eq!(successful_writes, 1);
    let stored = trace.classified(
        Stage::StoreReadback,
        || crate::load_reusable_receipt(&root, &binding),
        |result| cache_readback_outcome(result, &candidate),
    );
    assert!(matches!(
        stored.unwrap(),
        crate::ReceiptStoreLoad::Candidate { receipt, .. } if *receipt == candidate
    ));
    assert_eq!(published.results[0].receipt_id, Some(candidate.receipt_id));
    assert_eq!(published.results[1], earlier);
    assert!(published.results[2].receipt_id.is_none());

    published.receipt_candidates.clear();
    apply_optional_receipt_cache(&mut published, true, |_| {
        panic!("orphan without selected candidate has no persistence operation")
    });
    assert!(published.results[0].receipt_id.is_none());
    assert_eq!(published.results[1], earlier);
    assert_eq!(published.execution_records, executed);
    let counter = trace.classified(
        Stage::CounterRead,
        || fs::read_to_string(root.join(".counter")),
        |result| match result {
            Ok(value) if value == "1\n" => Outcome::Ok,
            Ok(_) => Outcome::Mismatch,
            Err(_) => Outcome::Err,
        },
    );
    assert_eq!(counter.unwrap(), "1\n");
    trace
        .classified(
            Stage::Cleanup,
            || fs::remove_dir_all(root),
            |result| {
                if result.is_ok() {
                    Outcome::Ok
                } else {
                    Outcome::Err
                }
            },
        )
        .unwrap();
}

#[test]
fn optional_reuse_cache_parent_replacement_keeps_the_open_read_subject() {
    use crate::{ReceiptStoreBinding, ReceiptStoreLoad, persist_reusable_receipt};
    use cockpit_evidence::{DiffIdentity, EvidenceContext, ReusableReceipt};

    let root = repository("cache-read-subject");
    attach(&root).unwrap();
    let digest = |fill: &str| format!("sha256:{}", fill.repeat(64));
    let binding = ReceiptStoreBinding {
        repository_id: crate::repository_id(&root).to_string(),
        profile_digest: digest("a"),
        node_id: "profile-test".into(),
    };
    let expected = ReusableReceipt::new(
        &binding.node_id,
        true,
        EvidenceContext {
            content_digest: digest("1"),
            diff: DiffIdentity {
                base_commit: "2".repeat(40),
                head_commit: "3".repeat(40),
                changed_paths_digest: digest("4"),
            },
            environment_digest: digest("5"),
            command_digest: digest("6"),
            scope_digest: digest("7"),
            governance_digest: digest("8"),
            toolchain_digest: digest("9"),
            policy_digest: digest("a"),
            profile_digest: binding.profile_digest.clone(),
            stage: "task".into(),
            runner: "local".into(),
        },
        &digest("c"),
        100,
        200,
    )
    .unwrap();
    persist_reusable_receipt(&root, &binding, &expected).unwrap();
    let reuse = root.join(".ai/evidence/reuse");
    let original = root.join(".ai/evidence/reuse-original");
    let unrelated = tempfile::tempdir().unwrap();
    fs::create_dir(unrelated.path().join("receipts")).unwrap();
    fs::write(unrelated.path().join("index.json"), b"{").unwrap();
    fs::write(unrelated.path().join("index.lock"), b"").unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(reuse.join("index.lock"))
        .unwrap();
    lock.lock().unwrap();
    let observed =
        crate::evidence_store::load_reusable_receipt_after_lock_open(&root, &binding, || {
            fs::rename(&reuse, &original).unwrap();
            std::os::unix::fs::symlink(unrelated.path(), &reuse).unwrap();
            lock.unlock().unwrap();
        })
        .unwrap();
    assert!(
        matches!(observed, ReceiptStoreLoad::Candidate { receipt, .. } if *receipt == expected)
    );
    assert_eq!(fs::read(unrelated.path().join("index.json")).unwrap(), b"{");
    fs::remove_file(&reuse).unwrap();
    fs::remove_dir_all(root).unwrap();
}
