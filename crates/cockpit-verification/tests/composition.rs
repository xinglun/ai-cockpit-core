use cockpit_core::Digest;
use cockpit_protocol::{COLLABORATION_CAPABILITY, CompositionBinding, RuntimeCapabilityBinding};
#[cfg(not(target_os = "macos"))]
use cockpit_verification::classify_reuse;
use cockpit_verification::composition::CompositionCleanup;
#[cfg(target_os = "linux")]
use cockpit_verification::reap_composition_supervisor_descendants;
use cockpit_verification::{
    CompositionAttempt, CompositionCleanupDisposition, CompositionCommand, CompositionError,
    CompositionExecutionOutcome, CompositionExecutionRecord, CompositionIdentity, CompositionInput,
    CompositionPrecondition, CompositionSupervisorBackend, CompositionSupervisorReceipt,
    ProcessAdmissionCheck, ProcessStartGate, ReuseDecision, ReuseDecisionKind,
    composition_commands_digest, composition_linux_boot_id, current_composition_process_identity,
    execution_records_digest, initialize_composition_supervisor_backend, new_composition_run_nonce,
    new_supervised_composition_attempt_id, run_composition, run_composition_with_process_gates,
    run_composition_with_supervisor_receipt,
};
#[cfg(target_os = "linux")]
use cockpit_verification::{
    TestCompletedWorktreeObservation, run_composition_with_test_completed_worktree_observation,
};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::Stdio;
use std::process::{Child, Command};
#[cfg(all(unix, not(target_os = "macos")))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

fn redacted_attempt_state(attempt: &CompositionAttempt) -> String {
    let lsof_partial_status_one = attempt.failure.as_deref().is_some_and(|failure| {
        failure.starts_with("verifier_process_state_unknown:lsof exited with status Some(1)")
    });
    format!(
        "passed={} outcome={:?} evidence_complete={} cleanup={:?} cleanup_attempted={} cleanup_removed={} cleanup_error={} owned_tree_unknown={} processes_spawned={} records={} receipt_present={} owner_pid_present={} lsof_partial_status_one={} other_failure={}",
        attempt.passed,
        attempt.execution_outcome,
        attempt.execution_evidence_complete,
        attempt.cleanup_disposition,
        attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.attempted),
        attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.removed),
        attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.error.is_some()),
        attempt.owned_tree_termination_unknown,
        attempt.processes_spawned,
        attempt.execution_records.len(),
        attempt.supervisor_receipt.is_some(),
        attempt.owner_pid.is_some(),
        lsof_partial_status_one,
        attempt.failure.is_some() && !lsof_partial_status_one,
    )
}

fn assert_reuse_execution_or_macos_observer_unknown(
    attempt: &CompositionAttempt,
    repository: &mut TempDir,
    state: &mut TempDir,
    test_name: &str,
) {
    #[cfg(target_os = "macos")]
    if attempt.execution_outcome == CompositionExecutionOutcome::Unknown
        || attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
        || attempt.owned_tree_termination_unknown
    {
        repository.preserve();
        state.preserve();
    }
    if attempt.passed {
        #[cfg(target_os = "macos")]
        {
            assert_eq!(
                attempt.execution_outcome,
                CompositionExecutionOutcome::Passed
            );
            assert!(attempt.execution_evidence_complete);
            assert!(!attempt.owned_tree_termination_unknown);
            assert_eq!(
                attempt.cleanup_disposition,
                CompositionCleanupDisposition::Cleaned
            );
            assert!(
                attempt
                    .cleanup
                    .as_ref()
                    .is_some_and(|cleanup| cleanup.attempted
                        && cleanup.removed
                        && cleanup.error.is_none())
            );
        }
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let worktree = Path::new(&attempt.isolated_worktree);
        if attempt.execution_outcome == CompositionExecutionOutcome::Unknown
            && attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
        {
            preserve_unknown_fixture_owners(
                repository,
                state,
                test_name,
                &attempt.attempt_id,
                worktree,
                attempt.failure.as_deref(),
            );
        }
        assert_eq!(
            attempt.failure.as_deref(),
            Some("verifier_process_state_unknown:lsof exited with status Some(1)"),
            "unexpected reuse attempt: {}",
            redacted_attempt_state(attempt),
        );
        assert_eq!(
            attempt.execution_outcome,
            CompositionExecutionOutcome::Unknown
        );
        assert!(!attempt.execution_evidence_complete);
        assert!(attempt.owned_tree_termination_unknown);
        assert_eq!(
            attempt.cleanup_disposition,
            CompositionCleanupDisposition::Retained
        );
        assert!(attempt.cleanup.is_none());
        assert!(!attempt.execution_records.is_empty());
        assert!(attempt.execution_records.iter().all(|record| record.passed));
        assert!(worktree.is_dir());
        assert!(worktree_is_registered(repository.path(), worktree));
        let durable: CompositionAttempt = serde_json::from_slice(
            &fs::read(attempt_record_path(state.path(), &attempt.attempt_id))
                .expect("durable attempt"),
        )
        .expect("decode durable attempt");
        assert_eq!(&durable, attempt);
        assert!(!attempt.is_coherent_successful_terminal());
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (repository, state, test_name);
        panic!(
            "reuse execution did not pass: {}",
            redacted_attempt_state(attempt)
        );
    }
}

#[cfg(not(target_os = "macos"))]
fn first_execution_passed_or_macos_observer_unknown(
    attempt: &CompositionAttempt,
    repository: &mut TempDir,
    state: &mut TempDir,
    test_name: &str,
) -> bool {
    if attempt.passed {
        return true;
    }
    assert_reuse_execution_or_macos_observer_unknown(attempt, repository, state, test_name);
    false
}

#[cfg(target_os = "macos")]
#[test]
fn inconsistent_pass_flag_does_not_accept_unknown_cleanup() {
    let mut root = repository();
    let mut state = tempdir("inconsistent-pass-flag");
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base, vec![base.clone(), base.clone()]),
        vec![command("check", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("record observation");
    if attempt.execution_outcome == CompositionExecutionOutcome::Unknown
        || attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
    {
        root.preserve();
        state.preserve();
    }
    if attempt.execution_outcome == CompositionExecutionOutcome::Unknown
        && attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
    {
        preserve_unknown_fixture_owners(
            &mut root,
            &mut state,
            "inconsistent_pass_flag_does_not_accept_unknown_cleanup",
            &attempt.attempt_id,
            Path::new(&attempt.isolated_worktree),
            attempt.failure.as_deref(),
        );
    }
    attempt.passed = true;
    attempt.execution_outcome = CompositionExecutionOutcome::Unknown;
    attempt.cleanup_disposition = CompositionCleanupDisposition::Retained;
    let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_reuse_execution_or_macos_observer_unknown(
            &attempt,
            &mut root,
            &mut state,
            "synthetic-inconsistent-flag",
        );
    }));
    assert!(
        rejected.is_err(),
        "a contradictory success flag must be rejected"
    );
    assert!(root.preserve_on_drop);
    assert!(state.preserve_on_drop);
}

#[cfg(target_os = "linux")]
#[test]
fn external_default_feature_consumer_cannot_compile_test_support_seam() {
    let project = tempdir("default-feature-negative");
    let source_dir = project.path().join("src");
    fs::create_dir_all(&source_dir).expect("create external source directory");
    let dependency_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let escaped_dependency_path = serde_json::to_string(
        &dependency_path
            .to_str()
            .expect("verification crate path is UTF-8"),
    )
    .expect("encode dependency path");
    fs::write(
        project.path().join("Cargo.toml"),
        format!(
            "[package]\nname = \"default-feature-negative\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ncockpit-verification = {{ path = {escaped_dependency_path} }}\n"
        ),
    )
    .expect("write external Cargo manifest");
    let workspace_lock = dependency_path
        .parent()
        .and_then(std::path::Path::parent)
        .expect("verification crate belongs to the workspace")
        .join("Cargo.lock");
    fs::copy(workspace_lock, project.path().join("Cargo.lock"))
        .expect("seed the external probe with the prefetched workspace dependency versions");
    fs::write(
        source_dir.join("main.rs"),
        "use cockpit_verification::{TestCompletedWorktreeObservation, run_composition_with_test_completed_worktree_observation};\nfn main() {}\n",
    )
    .expect("write default-feature probe");

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args([
            "check",
            "--offline",
            "--manifest-path",
            project
                .path()
                .join("Cargo.toml")
                .to_str()
                .expect("manifest path is UTF-8"),
        ])
        .env("CARGO_TARGET_DIR", project.path().join("target"))
        .output()
        .expect("run external default-feature compile probe");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "default-feature consumer unexpectedly compiled the test seam"
    );
    assert!(
        stderr.contains("TestCompletedWorktreeObservation")
            && stderr.contains("run_composition_with_test_completed_worktree_observation"),
        "compile failure did not identify the cfg-gated test API: {stderr}"
    );
}

static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);
const RETAINED_UNKNOWN_OWNER_MANIFEST: &str = ".ai-cockpit-retained-unknown-owner.json";

struct TempDir {
    path: PathBuf,
    preserve_on_drop: bool,
}

impl TempDir {
    fn path(&self) -> &Path {
        &self.path
    }

    fn preserve(&mut self) {
        self.preserve_on_drop = true;
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if self.preserve_on_drop || self.path.join(RETAINED_UNKNOWN_OWNER_MANIFEST).exists() {
            return;
        }
        #[cfg(target_os = "macos")]
        if std::thread::panicking() {
            eprintln!(
                "preserving test fixture after panic: {:?}",
                self.path.file_name()
            );
            return;
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn tempdir(label: &str) -> TempDir {
    let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "cockpit-composition-{label}-{}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp directory");
    TempDir {
        path,
        preserve_on_drop: false,
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_panic_preserves_fixture_for_diagnosis() {
    let fixture = tempdir("panic-preservation");
    let path = fixture.path.clone();
    let result = std::panic::catch_unwind(move || {
        let _fixture = fixture;
        panic!("test-only unwind");
    });
    assert!(result.is_err());
    assert!(path.is_dir(), "fixture must survive unwinding");
    fs::remove_dir_all(path).expect("remove the exact test fixture");
}

fn preserve_unknown_fixture_owners(
    repository: &mut TempDir,
    state: &mut TempDir,
    test_name: &str,
    attempt_id: &str,
    worktree: &Path,
    failure: Option<&str>,
) {
    repository.preserve();
    state.preserve();

    let manifest = serde_json::json!({
        "schemaVersion": 1,
        "reason": "unknown_retained_composition_attempt",
        "testName": test_name,
        "attemptId": attempt_id,
        "executionOutcome": "unknown",
        "cleanupDisposition": "retained",
        "repositoryPath": repository.path().display().to_string(),
        "statePath": state.path().display().to_string(),
        "worktreePath": worktree.display().to_string(),
        "attemptRecordPath": attempt_record_path(state.path(), attempt_id)
            .display()
            .to_string(),
        "failure": failure,
    });
    let bytes = serde_json::to_vec_pretty(&manifest)
        .expect("serialize real-observer retained-owner manifest");
    eprintln!(
        "preserving Unknown/Retained composition fixture: test={} attempt={} repository={} state={} worktree={} manifest={}",
        test_name,
        attempt_id,
        repository.path().display(),
        state.path().display(),
        worktree.display(),
        state.path().join(RETAINED_UNKNOWN_OWNER_MANIFEST).display(),
    );
    fs::write(
        repository.path().join(RETAINED_UNKNOWN_OWNER_MANIFEST),
        &bytes,
    )
    .expect("write repository owner-retention manifest");
    fs::write(state.path().join(RETAINED_UNKNOWN_OWNER_MANIFEST), &bytes)
        .expect("write state owner-retention manifest");
}

#[cfg(target_os = "macos")]
fn preserve_and_assert_macos_unknown(
    root: &mut TempDir,
    state: &mut TempDir,
    attempt: &CompositionAttempt,
    test_name: &str,
) -> bool {
    if attempt.execution_outcome != CompositionExecutionOutcome::Unknown
        && attempt.cleanup_disposition != CompositionCleanupDisposition::Retained
        && !attempt.owned_tree_termination_unknown
    {
        return false;
    }
    root.preserve();
    state.preserve();
    assert_eq!(
        attempt.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );
    let worktree = Path::new(&attempt.isolated_worktree);
    preserve_unknown_fixture_owners(
        root,
        state,
        test_name,
        &attempt.attempt_id,
        worktree,
        attempt.failure.as_deref(),
    );
    assert!(!attempt.passed);
    assert_eq!(
        attempt.failure.as_deref(),
        Some("verifier_process_state_unknown:lsof exited with status Some(1)")
    );
    assert!(!attempt.execution_evidence_complete);
    assert!(attempt.owned_tree_termination_unknown);
    assert!(attempt.cleanup.is_none());
    assert!(worktree.is_dir());
    assert!(worktree_is_registered(root.path(), worktree));
    let durable: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(state.path(), &attempt.attempt_id)).expect("durable attempt"),
    )
    .expect("decode durable attempt");
    assert_eq!(&durable, attempt);
    assert!(!attempt.is_coherent_successful_terminal());
    true
}

#[cfg(target_os = "linux")]
#[test]
fn unknown_observer_fixture_owners_survive_assertion_unwind() {
    let mut worktree_owner = tempdir("retained-unknown-worktree-owner");
    worktree_owner.preserve();
    let worktree_parent = worktree_owner.path().join("worktrees");
    fs::create_dir_all(&worktree_parent).expect("create synthetic worktree parent");
    let worktree = worktree_parent.join("composition");
    let mut owner_paths = None;

    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut repository = repository();
        let base = run(repository.path(), &["rev-parse", "HEAD"]);
        let mut state = tempdir("retained-unknown-state");
        run(
            repository.path(),
            &[
                "worktree",
                "add",
                "--detach",
                worktree.to_str().expect("utf8 worktree path"),
                &base,
            ],
        );
        let attempt = CompositionAttempt {
            schema_version: 3,
            attempt_id: "lifecycle-regression".into(),
            binding: binding(&base, vec![base.clone(), base.clone()]),
            identity: identity("lifecycle-regression"),
            preconditions: vec![CompositionPrecondition::satisfied("identity-bound")],
            isolated_worktree: worktree.display().to_string(),
            text_conflicts: Vec::new(),
            execution_records: vec![CompositionExecutionRecord {
                node_id: "successful".into(),
                program: "true".into(),
                args: Vec::new(),
                identity_digest: digest("lifecycle-regression-node"),
                spawned: true,
                reused: false,
                passed: true,
                exit_code: Some(0),
                termination_signal: None,
                stdout: String::new(),
                stderr: String::new(),
                output_digest: digest("lifecycle-regression-output"),
                timed_out: false,
                predecessor_attempt_id: None,
            }],
            processes_spawned: 1,
            reuse_decision: ReuseDecision {
                kind: ReuseDecisionKind::Execute,
                reason: "synthetic lifecycle regression".into(),
                predecessor_attempt_id: None,
            },
            passed: false,
            failure: Some(procfs_eacces_diagnostic(
                "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)",
                "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=S)",
            )),
            execution_outcome: CompositionExecutionOutcome::Unknown,
            execution_evidence_complete: false,
            supervisor_receipt: None,
            cleanup_disposition: CompositionCleanupDisposition::Retained,
            owner_termination_signal: None,
            cleanup: None,
            recorded_at_unix_nanos: 0,
            owner_pid: None,
            process_observation_schema_version: 0,
            active_execution_node: None,
            active_process_group_id: None,
            active_process_group_identity: None,
            owned_tree_termination_unknown: true,
        };
        fs::write(
            state.path().join(format!("{}.json", attempt.attempt_id)),
            serde_json::to_vec_pretty(&attempt).expect("serialize synthetic Unknown attempt"),
        )
        .expect("persist synthetic Unknown attempt");
        owner_paths = Some((repository.path().to_path_buf(), state.path().to_path_buf()));
        assert_successful_unowned_execution_and_observation(&mut repository, &mut state, &attempt);
        panic!("simulate a later assertion failure after the real assertion helper");
    }));

    assert!(failure.is_err(), "the simulated assertion must unwind");
    let (repository_path, state_path) = owner_paths.expect("capture fixture owner paths");
    assert!(
        repository_path.is_dir(),
        "repository owner must survive unwind"
    );
    assert!(state_path.is_dir(), "state owner must survive unwind");
    assert!(worktree.is_dir(), "worktree must survive unwind");
    assert!(
        worktree_is_registered(&repository_path, &worktree),
        "retained worktree must remain registered after unwind"
    );
    let attempt_path = attempt_record_path(&state_path, "lifecycle-regression");
    assert!(
        attempt_path.is_file(),
        "durable Unknown attempt must survive"
    );
    for owner_path in [&repository_path, &state_path] {
        let manifest: serde_json::Value = serde_json::from_slice(
            &fs::read(owner_path.join(RETAINED_UNKNOWN_OWNER_MANIFEST))
                .expect("retained owner manifest bytes"),
        )
        .expect("retained owner manifest JSON");
        assert_eq!(
            manifest["repositoryPath"],
            repository_path.to_string_lossy().as_ref()
        );
        assert_eq!(manifest["statePath"], state_path.to_string_lossy().as_ref());
        assert_eq!(manifest["attemptId"], "lifecycle-regression");
        assert_eq!(
            manifest["attemptRecordPath"],
            attempt_path.to_string_lossy().as_ref()
        );
        assert_eq!(
            manifest["worktreePath"],
            worktree.to_string_lossy().as_ref()
        );
    }

    run(
        &repository_path,
        &[
            "worktree",
            "remove",
            "--force",
            worktree.to_str().expect("utf8 worktree path"),
        ],
    );
    fs::remove_dir_all(&repository_path).expect("remove synthetic repository owner");
    fs::remove_dir_all(&state_path).expect("remove synthetic state owner");
    fs::remove_dir_all(worktree_owner.path()).expect("remove synthetic worktree owner");
}

#[cfg(unix)]
fn run_composition_with_test_supervisor(
    input: CompositionInput,
) -> Result<cockpit_verification::CompositionAttempt, String> {
    run_composition_with_named_test_supervisor(input, "composition_supervisor_run_test_helper")
}

#[cfg(not(target_os = "macos"))]
fn run_composition_with_pure_cache_test_supervisor(
    input: CompositionInput,
) -> Result<cockpit_verification::CompositionAttempt, String> {
    run_composition_with_named_test_supervisor(
        input,
        "composition_pure_cache_supervisor_run_test_helper",
    )
}

#[cfg(target_os = "linux")]
#[test]
fn pure_cache_observation_interface_cannot_supply_admission_or_start_gate() {
    let _: fn(
        CompositionInput,
        CompositionSupervisorReceipt,
        TestCompletedWorktreeObservation,
    ) -> Result<CompositionAttempt, CompositionError> =
        run_composition_with_test_completed_worktree_observation;
}

fn run_composition_with_named_test_supervisor(
    input: CompositionInput,
    helper_name: &str,
) -> Result<cockpit_verification::CompositionAttempt, String> {
    let helper_files = tempdir("supervisor-runner");
    let input_path = helper_files.path().join("input.json");
    let output_path = helper_files.path().join("result.json");
    fs::write(
        &input_path,
        serde_json::to_vec(&input).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    let output = Command::new(std::env::current_exe().map_err(|error| error.to_string())?)
        .args(["--exact", helper_name, "--nocapture"])
        .env("AI_COCKPIT_RUN_COMPOSITION_TEST_HELPER_INPUT", &input_path)
        .env(
            "AI_COCKPIT_RUN_COMPOSITION_TEST_HELPER_OUTPUT",
            &output_path,
        )
        .env("AI_COCKPIT_COMPOSITION_RECONCILE_TRACE", "1")
        .output()
        .map_err(|error| format!("run isolated composition supervisor helper: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "composition supervisor helper failed: stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let result: Result<cockpit_verification::CompositionAttempt, String> = serde_json::from_slice(
        &fs::read(&output_path)
            .map_err(|error| format!("read composition supervisor helper result: {error}"))?,
    )
    .map_err(|error| format!("decode composition supervisor helper result: {error}"))?;
    result.map_err(|error| {
        format!(
            "{error}; isolated helper diagnostic: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn composition_supervisor_run_test_helper() {
    run_composition_supervisor_test_helper(false);
}

#[test]
#[cfg(not(target_os = "macos"))]
fn composition_pure_cache_supervisor_run_test_helper() {
    run_composition_supervisor_test_helper(true);
}

fn run_composition_supervisor_test_helper(pure_cache: bool) {
    let (Ok(input_path), Ok(output_path)) = (
        std::env::var("AI_COCKPIT_RUN_COMPOSITION_TEST_HELPER_INPUT"),
        std::env::var("AI_COCKPIT_RUN_COMPOSITION_TEST_HELPER_OUTPUT"),
    ) else {
        return;
    };
    let input: CompositionInput =
        serde_json::from_slice(&fs::read(&input_path).expect("composition helper input bytes"))
            .expect("composition helper input JSON");
    let backend = initialize_composition_supervisor_backend().expect("initialize subreaper");
    let process_identity = current_composition_process_identity().expect("process identity");
    let run_nonce = new_composition_run_nonce();
    let attempt_id = new_supervised_composition_attempt_id(&input, &run_nonce);
    let target_tree = run(
        &input.repository_root,
        &[
            "rev-parse",
            "--verify",
            &format!("{}^{{tree}}", input.binding.target_sha),
        ],
    );
    let input_environment = input
        .commands
        .iter()
        .map(|command| (&command.node_id, &command.environment))
        .collect::<Vec<_>>();
    let receipt = CompositionSupervisorReceipt {
        schema_version: 1,
        backend,
        attempt_id,
        run_nonce,
        generation: 1,
        registered_scope: None,
        owner: process_identity.clone(),
        supervisor: process_identity,
        linux_boot_id: composition_linux_boot_id().expect("Linux boot identity"),
        environment_digest: digest("test supervisor environment"),
        runtime_version: input.binding.verifier.runtime_version.clone(),
        runtime_digest: input.binding.verifier.runtime_digest.clone(),
        repository_id: input.binding.repository_id.clone(),
        target_sha: input.binding.target_sha.clone(),
        snapshot_digest: Digest::sha256_bytes(target_tree.as_bytes()),
        command_plan_digest: composition_commands_digest(&input.commands),
        input_environment_digest: Digest::sha256_bytes(
            &serde_json::to_vec(&input_environment).expect("input environments serialize"),
        ),
        execution_records_digest: execution_records_digest(&[]),
        descendants_reaped_to_echild: false,
    };
    let admission_check: ProcessAdmissionCheck = Arc::new(|_node_id, accept| accept());
    let process_start_gate: ProcessStartGate = Arc::new(|_node_id, spawn| spawn());
    let result = if pure_cache {
        #[cfg(target_os = "linux")]
        {
            run_composition_with_test_completed_worktree_observation(
                input,
                receipt,
                TestCompletedWorktreeObservation::KnownEmpty,
            )
        }
        #[cfg(not(target_os = "linux"))]
        {
            run_composition_with_supervisor_receipt(
                input,
                admission_check,
                process_start_gate,
                receipt,
            )
        }
    } else {
        run_composition_with_supervisor_receipt(input, admission_check, process_start_gate, receipt)
    }
    .map_err(|error| error.to_string());
    fs::write(
        output_path,
        serde_json::to_vec(&result).expect("helper result serializes"),
    )
    .expect("write composition helper result");
}

#[cfg(target_os = "linux")]
fn linux_process_group_proc_observation(process_group_id: u32) -> String {
    let group_probe = unsafe { libc::kill(-(process_group_id as libc::pid_t), 0) };
    let group_probe_error = (group_probe < 0).then(std::io::Error::last_os_error);
    let leader_stat = fs::read_to_string(format!("/proc/{process_group_id}/stat"));
    let mut members = Vec::new();
    let mut unreadable_stats = Vec::new();
    let mut unreadable_stat_count = 0usize;
    let mut malformed_stats = Vec::new();
    let mut malformed_stat_count = 0usize;
    let mut directory_errors = Vec::new();
    let mut directory_error_count = 0usize;

    match fs::read_dir("/proc") {
        Ok(entries) => {
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        directory_error_count += 1;
                        if directory_errors.len() < 8 {
                            directory_errors.push(error.to_string());
                        }
                        continue;
                    }
                };
                let Some(process_id) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse::<u32>().ok())
                else {
                    continue;
                };
                let stat_path = entry.path().join("stat");
                let stat = match fs::read_to_string(&stat_path) {
                    Ok(stat) => stat,
                    Err(error) => {
                        unreadable_stat_count += 1;
                        if unreadable_stats.len() < 8 {
                            unreadable_stats.push(format!("{}: {error}", stat_path.display()));
                        }
                        continue;
                    }
                };
                let Some(command_open) = stat.find('(') else {
                    malformed_stat_count += 1;
                    if malformed_stats.len() < 8 {
                        malformed_stats.push(format!("{process_id}: missing command opener"));
                    }
                    continue;
                };
                let Some(command_close) = stat.rfind(')').filter(|close| *close > command_open)
                else {
                    malformed_stat_count += 1;
                    if malformed_stats.len() < 8 {
                        malformed_stats.push(format!("{process_id}: missing command terminator"));
                    }
                    continue;
                };
                let fields = stat[command_close + 1..]
                    .split_whitespace()
                    .collect::<Vec<_>>();
                if fields.len() <= 19 {
                    malformed_stat_count += 1;
                    if malformed_stats.len() < 8 {
                        malformed_stats.push(format!("{process_id}: too few stat fields"));
                    }
                    continue;
                }
                if fields[2].parse::<u32>().ok() == Some(process_group_id) {
                    members.push(format!(
                        "pid={process_id} state={} ppid={} pgid={} sid={} start={}",
                        fields[0], fields[1], fields[2], fields[3], fields[19]
                    ));
                }
            }
        }
        Err(error) => {
            directory_error_count += 1;
            directory_errors.push(error.to_string());
        }
    }

    format!(
        "kill(-{process_group_id}, 0)={group_probe} error={group_probe_error:?}; \
         leader_stat={leader_stat:?}; members={members:?}; \
         unreadable_stat_count={unreadable_stat_count} samples={unreadable_stats:?}; \
         malformed_stat_count={malformed_stat_count} samples={malformed_stats:?}; \
         proc_directory_error_count={directory_error_count} samples={directory_errors:?}"
    )
}

fn digest(label: &str) -> Digest {
    Digest::sha256_bytes(label.as_bytes())
}

fn run(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git command");
    assert!(output.status.success(), "git {:?} failed", args);
    String::from_utf8(output.stdout)
        .expect("utf8")
        .trim()
        .into()
}

fn worktree_is_registered(root: &Path, worktree: &Path) -> bool {
    let expected = fs::canonicalize(worktree).unwrap_or_else(|_| worktree.to_path_buf());
    run(root, &["worktree", "list", "--porcelain"])
        .lines()
        .any(|line| {
            line.strip_prefix("worktree ").is_some_and(|path| {
                let listed = PathBuf::from(path);
                fs::canonicalize(&listed).unwrap_or(listed) == expected
            })
        })
}

#[cfg(windows)]
const PROCESS_FIXTURE_PROGRAM: &str = "./cockpit-verification-process-fixture.exe";

fn repository() -> TempDir {
    let root = tempdir("repository");
    run(root.path(), &["init", "-q"]);
    run(root.path(), &["config", "maintenance.autoDetach", "false"]);
    run(
        root.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    run(root.path(), &["config", "user.name", "Test"]);
    fs::write(root.path().join("README.md"), "initial\n").expect("write");
    #[cfg(windows)]
    {
        fs::copy(
            env!("CARGO_BIN_EXE_cockpit-verification-process-fixture"),
            root.path().join(PROCESS_FIXTURE_PROGRAM),
        )
        .expect("install fixture in the synthetic source tree before composing it");
        run(root.path(), &["add", "-f", "--", PROCESS_FIXTURE_PROGRAM]);
    }
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "initial"]);
    run(root.path(), &["branch", "-M", "main"]);
    root
}

#[cfg(unix)]
const NATIVE_PROCESS_FIXTURE: &str = "./cockpit-verification-process-fixture";

fn repository_with_native_process_fixture() -> TempDir {
    let root = repository();
    #[cfg(unix)]
    {
        fs::copy(
            env!("CARGO_BIN_EXE_cockpit-verification-process-fixture"),
            root.path().join(NATIVE_PROCESS_FIXTURE),
        )
        .expect("install fixture in the synthetic repository");
        run(root.path(), &["add", "-f", "--", NATIVE_PROCESS_FIXTURE]);
        run(root.path(), &["commit", "-qm", "native process fixture"]);
    }
    root
}

fn native_process_command(node_id: &str, args: &[&str]) -> CompositionCommand {
    #[cfg(unix)]
    let program = NATIVE_PROCESS_FIXTURE;
    #[cfg(windows)]
    let program = PROCESS_FIXTURE_PROGRAM;
    command(node_id, program, args)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn compile_native_mock(destination: &Path, source: &str) {
    use std::os::unix::fs::PermissionsExt;

    let scratch = tempdir("native-composition-mock");
    let source_file = scratch.path().join("mock.rs");
    fs::write(&source_file, source).expect("write temporary Rust mock source");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .args([
            "--edition=2024",
            "-Dwarnings",
            "--crate-name",
            "composition_mock",
        ])
        .arg(&source_file)
        .arg("-o")
        .arg(destination)
        .output()
        .expect("compile Rust composition mock");
    assert!(
        output.status.success(),
        "compile Rust composition mock: {output:?}"
    );
    fs::set_permissions(destination, fs::Permissions::from_mode(0o755))
        .expect("make Rust composition mock executable");
}

#[cfg(all(unix, not(target_os = "macos")))]
fn cargo_mock_source(marker: &Path, trusted: bool) -> String {
    let marker = marker.to_str().expect("fixture marker path is UTF-8");
    let contents = if trusted { "trusted" } else { "forged" };
    let check_environment = if trusted {
        r#"
        if std::env::var_os("RUSTUP_TOOLCHAIN").is_some() { std::process::exit(41); }
        if std::env::var_os("RUSTFLAGS").is_some() { std::process::exit(42); }
        "#
    } else {
        ""
    };
    format!(
        r#"fn main() {{
            {check_environment}
            std::fs::write({marker:?}, b{contents:?}).expect("write cargo fixture marker");
        }}"#
    )
}

fn runtime() -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "0.2.113".into(),
        runtime_digest: digest("candidate-runtime"),
        capability: COLLABORATION_CAPABILITY.into(),
    }
}

fn identity(label: &str) -> CompositionIdentity {
    CompositionIdentity {
        source_digest: digest(&format!("source-{label}")),
        dependency_digest: digest(&format!("dependency-{label}")),
        interface_digest: digest(&format!("interface-{label}")),
        configuration_digest: digest(&format!("configuration-{label}")),
        toolchain_digest: digest(&format!("toolchain-{label}")),
        lockfile_digest: digest(&format!("lockfile-{label}")),
        generated_input_digest: digest(&format!("generated-{label}")),
        environment_digest: digest(&format!("environment-{label}")),
        verifier_digest: digest(&format!("verifier-{label}")),
        command_digest: digest("placeholder-command-digest"),
    }
}

fn binding(target_sha: &str, participant_heads: Vec<String>) -> CompositionBinding {
    CompositionBinding {
        schema_version: 1,
        repository_id: digest("repository"),
        binding_id: "composition-test".into(),
        target_branch: "main".into(),
        target_sha: target_sha.into(),
        participant_work_items: vec!["WI-PROVIDER".into(), "WI-CONSUMER".into()],
        participant_heads,
        contract_digests: vec![digest("provider-contract"), digest("consumer-contract")],
        verifier: runtime(),
    }
}

fn command(node_id: &str, program: &str, args: &[&str]) -> CompositionCommand {
    #[cfg(windows)]
    let (program, args) = windows_command_fixture(program, args);
    let args = args.iter().map(|arg| (*arg).into()).collect();
    CompositionCommand {
        node_id: node_id.into(),
        program: program.into(),
        args,
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: vec!["README.md".into()],
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    }
}

#[cfg(windows)]
fn windows_command_fixture<'a>(program: &'a str, args: &[&'a str]) -> (&'a str, Vec<&'a str>) {
    let fixture_args = match (program, args) {
        ("true", []) | ("sh", ["-c", "true"]) => vec!["exit", "0"],
        ("false", []) | ("sh", ["-c", "false"]) => vec!["exit", "1"],
        ("sh", ["-c", "exit 17"]) => vec!["exit", "17"],
        ("sh", ["-c", "test -f required-interface.txt"]) => {
            vec!["is-file", "required-interface.txt"]
        }
        ("sh", ["-c", "sleep 2"]) => vec!["sleep", "2"],
        ("sh", ["-c", "test \"$COMPOSITION_FLAVOR\" = one"]) => {
            vec!["env-equals", "COMPOSITION_FLAVOR", "one"]
        }
        ("sh", ["-c", script]) if script.starts_with("touch ") => {
            vec!["touch", script.trim_start_matches("touch ")]
        }
        ("sh", ["-c", "printf started > \"$1\"", "sh", path]) => vec!["write-started", path],
        ("env", []) => vec!["print-env"],
        ("cat", [path]) => vec!["read-file", path],
        ("sh", _) => return ("ai-cockpit-unsupported-shell-command", Vec::new()),
        _ => return (program, args.to_vec()),
    };
    (PROCESS_FIXTURE_PROGRAM, fixture_args)
}

#[test]
fn composition_commands_accept_explicit_upstream_dependencies() {
    let command: CompositionCommand = serde_json::from_value(serde_json::json!({
        "nodeId": "consumer",
        "program": "sh",
        "args": ["-c", "true"],
        "dependsOn": ["provider"]
    }))
    .expect("command dependency protocol");

    assert_eq!(command.node_id, "consumer");
    assert_eq!(
        serde_json::to_value(command)
            .expect("serialize command")
            .get("dependsOn")
            .and_then(serde_json::Value::as_array)
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn composition_rejects_dependencies_that_are_not_prior_nodes_before_spawn() {
    let root = repository();
    let head = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let mut consumer = command("consumer", "sh", &["-c", "true"]);
    consumer.depends_on = vec!["provider".into()];
    let attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&head, vec![head.clone(), head.clone()]),
        vec![consumer, command("provider", "sh", &["-c", "true"])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("invalid composition is recorded");

    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 0);
    assert_eq!(
        attempt.failure.as_deref(),
        Some("invalid_composition_command_graph")
    );
    assert!(attempt.isolated_worktree.is_empty());
}

fn input(
    root: &Path,
    state_dir: &Path,
    binding: CompositionBinding,
    commands: Vec<CompositionCommand>,
    preconditions: Vec<CompositionPrecondition>,
) -> CompositionInput {
    let mut identity = identity("stable");
    identity.command_digest = composition_commands_digest(&commands);
    CompositionInput {
        repository_root: root.to_path_buf(),
        state_dir: state_dir.to_path_buf(),
        binding,
        identity,
        reusable_node_ids: commands
            .iter()
            .map(|command| command.node_id.clone())
            .collect(),
        commands,
        preconditions,
        timeout_seconds: 30,
    }
}

fn attempt_record_path(state_dir: &Path, attempt_id: &str) -> PathBuf {
    for entry in fs::read_dir(state_dir).expect("attempt state directory") {
        let path = entry.expect("attempt entry").path();
        if path.file_name().and_then(|name| name.to_str()) == Some(RETAINED_UNKNOWN_OWNER_MANIFEST)
        {
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(attempt) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if attempt["attemptId"].as_str() == Some(attempt_id) {
            return path;
        }
    }
    panic!("attempt record not found for {attempt_id}");
}

#[test]
fn exact_composition_uses_real_linked_worktree_and_finds_interface_error() {
    #[allow(unused_mut)]
    let mut root = repository_with_native_process_fixture();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-qb", "provider"]);
    fs::write(root.path().join("provider-api.txt"), "api\n").expect("provider file");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "provider"]);
    let provider_head = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-q", "-b", "consumer", &base]);
    fs::write(root.path().join("consumer.txt"), "consumer\n").expect("consumer file");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "consumer"]);
    let consumer_head = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-q", "main"]);
    #[allow(unused_mut)]
    let mut state = tempdir("state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base, vec![provider_head, consumer_head]),
        vec![native_process_command(
            "interface-check",
            &["is-file", "required-interface.txt"],
        )],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    #[cfg(target_os = "linux")]
    let attempt = run_composition_with_pure_cache_test_supervisor(composition);
    #[cfg(not(target_os = "linux"))]
    let attempt = run_composition(composition);
    let attempt = attempt.expect("composition attempt");
    #[cfg(target_os = "macos")]
    let _ = preserve_and_assert_macos_unknown(
        &mut root,
        &mut state,
        &attempt,
        "exact_composition_uses_real_linked_worktree_and_finds_interface_error",
    );
    assert!(!attempt.passed);
    assert!(attempt.isolated_worktree.ends_with("composition"));
    assert_eq!(attempt.binding.target_sha, base);
    assert_eq!(attempt.binding.participant_work_items.len(), 2);
    assert_eq!(attempt.execution_records.len(), 1);
    assert!(attempt.execution_records[0].spawned);
    #[cfg(target_os = "macos")]
    {
        assert!(!attempt.execution_records[0].passed);
        assert_eq!(attempt.execution_records[0].exit_code, Some(1));
        assert!(!attempt.execution_records[0].timed_out);
        assert_eq!(attempt.execution_records[0].termination_signal, None);
    }
    #[cfg(not(target_os = "macos"))]
    assert!(
        attempt
            .failure
            .as_deref()
            .unwrap_or_default()
            .contains("exit")
    );
    #[cfg(target_os = "macos")]
    if attempt.execution_outcome != CompositionExecutionOutcome::Unknown {
        assert_eq!(
            attempt.failure.as_deref(),
            Some("command_failed:exit=Some(1)")
        );
    }
}

#[cfg(windows)]
fn worktree_operand_prefix(path: &Path) -> &'static str {
    use std::path::{Component, Prefix};
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(_) => "verbatim_drive",
            Prefix::Disk(_) => "drive",
            Prefix::VerbatimUNC(..) | Prefix::UNC(..) => "unc",
            _ => "other",
        },
        _ => "other",
    }
}

#[cfg(windows)]
fn portable_existing_drive_parent(parent: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    let mut components = parent.components();
    let Component::Prefix(prefix) = components.next()? else {
        return None;
    };
    let Prefix::VerbatimDisk(drive) = prefix.kind() else {
        return None;
    };
    if components.next()? != Component::RootDir {
        return None;
    }
    let mut name = format!("{}:/", char::from(drive));
    for component in components {
        let Component::Normal(segment) = component else {
            return None;
        };
        let segment = segment.to_str()?;
        if segment.is_empty()
            || segment.contains(['/', char::from(92), ':'])
            || segment.ends_with(['.', ' '])
        {
            return None;
        }
        if !name.ends_with('/') {
            name.push('/');
        }
        name.push_str(segment);
    }
    (Path::new(&name).canonicalize().ok()?.as_os_str() == parent.as_os_str()).then_some(name)
}

#[cfg(windows)]
fn worktree_operand_comparison() -> Option<(i32, i32)> {
    let base = tempfile::Builder::new()
        .prefix("operand-pair-")
        .tempdir()
        .ok()?;
    let setup = |label: &str| {
        let repository = tempfile::Builder::new()
            .prefix(label)
            .tempdir_in(base.path())
            .ok()?;
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(repository.path())
                .args(args)
                .output()
                .ok()
                .is_some_and(|out| out.status.success())
        };
        (git(&["init", "-q", "--template="])
            && git(&[
                "-c",
                "user.name=Diagnostic fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=NUL",
                "commit",
                "--allow-empty",
                "-qm",
                "Synthetic worktree check",
            ]))
        .then_some(repository)
    };
    let raw_repo = setup("raw-repo-")?;
    let portable_repo = setup("portable-repo-")?;
    let raw_parent = base.path().join("raw");
    let portable_parent = base.path().join("portable");
    fs::create_dir(&raw_parent).ok()?;
    fs::create_dir(&portable_parent).ok()?;
    let raw_parent = raw_parent.canonicalize().ok()?;
    let portable_parent = portable_parent.canonicalize().ok()?;
    if worktree_operand_prefix(&raw_parent) != "verbatim_drive" {
        return None;
    }
    let portable = portable_existing_drive_parent(&portable_parent)?;
    let raw_leaf = raw_parent.join("composition");
    let portable_leaf = format!("{portable}/composition");
    for leaf in [&raw_leaf, Path::new(&portable_leaf)] {
        if !matches!(fs::symlink_metadata(leaf), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            return None;
        }
    }
    let add = |repo: &tempfile::TempDir, path: &Path| {
        Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(["worktree", "add", "--detach", "--"])
            .arg(path)
            .arg("HEAD")
            .output()
            .ok()?
            .status
            .code()
    };
    let raw = add(&raw_repo, &raw_leaf)?;
    let portable = add(&portable_repo, Path::new(&portable_leaf))?;
    Some((raw, portable))
}

#[cfg(windows)]
fn emit_worktree_operand_boundary(attempt: &cockpit_verification::CompositionAttempt) {
    let Some(detail) = attempt
        .failure
        .as_deref()
        .and_then(|reason| reason.strip_prefix("worktree_add_failed:"))
    else {
        return;
    };
    let prefix = worktree_operand_prefix(Path::new(&attempt.isolated_worktree));
    let family = if detail.contains("unable to normalize") {
        "normalization"
    } else if detail.contains("Invalid argument") {
        "invalid_argument"
    } else if detail.contains("Filename too long") || detail.contains("File name too long") {
        "path_length"
    } else if detail.contains("not a git repository") {
        "repository_identity"
    } else if detail.contains("could not create")
        || detail.contains("cannot create")
        || detail.contains("could not open")
    {
        "path_create_or_open"
    } else {
        "unknown"
    };
    let (raw, portable) = if prefix == "verbatim_drive" {
        worktree_operand_comparison().map_or_else(
            || ("unknown".to_owned(), "unknown".to_owned()),
            |(raw, portable)| (raw.to_string(), portable.to_string()),
        )
    } else {
        ("unknown".to_owned(), "unknown".to_owned())
    };
    eprintln!(
        "windows_composition_operand_v1 prefix={prefix} family={family} raw={raw} portable={portable}"
    );
}

#[cfg(windows)]
fn emit_composition_boundary(
    case: &str,
    attempt: Option<&cockpit_verification::CompositionAttempt>,
) {
    let Some(attempt) = attempt else {
        eprintln!(
            "windows_composition_boundary_v1 case={case} phase=attempt_unavailable worktree=false spawned=0 records=0 node_spawned=false exit=unknown evidence=false cleanup=unknown"
        );
        return;
    };
    let phase = match attempt.failure.as_deref() {
        Some(reason) if reason.starts_with("precondition_failed:") => "precondition",
        Some(reason) if reason.starts_with("worktree_add_failed:") => "worktree_add",
        Some("text_conflict_or_merge_failure") => "merge",
        Some("composition_executable_unbound") => "executable_binding",
        _ => "other",
    };
    let cleanup = match attempt.cleanup_disposition {
        cockpit_verification::CompositionCleanupDisposition::Cleaned => "cleaned",
        cockpit_verification::CompositionCleanupDisposition::Deferred => "deferred",
        cockpit_verification::CompositionCleanupDisposition::Retained => "retained",
        cockpit_verification::CompositionCleanupDisposition::Failed => "failed",
        cockpit_verification::CompositionCleanupDisposition::Unknown => "unknown",
    };
    let node = match attempt.execution_records.as_slice() {
        [node] => Some(node),
        _ => None,
    };
    let exit = node
        .and_then(|node| node.exit_code)
        .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
    eprintln!(
        "windows_composition_boundary_v1 case={case} phase={phase} worktree={} spawned={} records={} node_spawned={} exit={exit} evidence={} cleanup={cleanup}",
        !attempt.isolated_worktree.is_empty(),
        attempt.processes_spawned.min(99),
        attempt.execution_records.len().min(99),
        node.is_some_and(|node| node.spawned),
        attempt.execution_evidence_complete,
    );
}

#[test]
fn failed_precondition_spawns_zero_expensive_processes_and_persists_attempt() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let sentinel = state.path().join("should-not-exist");
    let attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base, vec![base.clone(), base.clone()]),
        vec![command(
            "expensive",
            "sh",
            &["-c", &format!("touch {}", sentinel.display())],
        )],
        vec![CompositionPrecondition::unsatisfied(
            "dependency-ready",
            "dependency impact is unresolved",
        )],
    ));
    #[cfg(windows)]
    emit_composition_boundary(
        "failed_precondition_spawns_zero_expensive_processes_and_persists_attempt",
        attempt.as_ref().ok(),
    );
    let attempt = attempt.expect("precondition attempt");
    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 0);
    assert!(attempt.execution_records.is_empty());
    assert!(!sentinel.exists());
    assert!(attempt_record_path(state.path(), &attempt.attempt_id).exists());
}

#[test]
fn attempt_record_filename_is_portable_and_preserves_logical_identity() {
    #[allow(unused_mut)]
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    #[allow(unused_mut)]
    let mut state = tempdir("portable-attempt-name");
    let portable_name_command = command("portable-name", "true", &[]);
    let attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![portable_name_command],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ));
    #[cfg(windows)]
    emit_composition_boundary(
        "attempt_record_filename_is_portable_and_preserves_logical_identity",
        attempt.as_ref().ok(),
    );
    let attempt = attempt.expect("composition attempt");
    #[cfg(windows)]
    emit_worktree_operand_boundary(&attempt);

    #[cfg(target_os = "macos")]
    assert_reuse_execution_or_macos_observer_unknown(
        &attempt,
        &mut root,
        &mut state,
        "attempt_record_filename_is_portable_and_preserves_logical_identity",
    );
    #[cfg(not(target_os = "macos"))]
    assert!(
        attempt.passed,
        "portable filename attempt failed: {attempt:?}"
    );
    let entries = fs::read_dir(state.path())
        .expect("attempt state directory")
        .map(|entry| entry.expect("attempt entry").path())
        .filter(|path| {
            #[cfg(target_os = "macos")]
            if path
                .file_name()
                .is_some_and(|name| name == RETAINED_UNKNOWN_OWNER_MANIFEST)
            {
                return false;
            }
            let _ = path;
            true
        })
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1, "one attempt record is expected");
    let file_name = entries[0]
        .file_name()
        .and_then(|name| name.to_str())
        .expect("UTF-8 attempt filename");
    assert!(
        file_name
            .chars()
            .all(|character| character.is_ascii_alphanumeric()
                || matches!(character, '.' | '-' | '_')),
        "attempt filename must use portable characters: {file_name}"
    );
    let persisted: serde_json::Value =
        serde_json::from_slice(&fs::read(&entries[0]).expect("persisted attempt bytes"))
            .expect("persisted attempt JSON");
    assert_eq!(persisted["attemptId"], attempt.attempt_id);
}

#[test]
fn process_start_gate_rejection_is_persisted_without_running_the_node() {
    #[allow(unused_mut)]
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    #[allow(unused_mut)]
    let mut state = tempdir("state");
    let marker = state.path().join("must-not-start");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command(
            "late-admission",
            "sh",
            &[
                "-c",
                "printf started > \"$1\"",
                "sh",
                marker.to_str().unwrap(),
            ],
        )],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let admission_check: ProcessAdmissionCheck =
        std::sync::Arc::new(|_node_id: &str, accept| accept());
    let gate: ProcessStartGate = std::sync::Arc::new(
        |_node_id: &str, _spawn: &mut dyn FnMut() -> Result<Child, String>| {
            Err("coordination_safely_paused:late-request".into())
        },
    );

    let attempt = run_composition_with_process_gates(composition, admission_check, gate)
        .expect("denial remains a durable composition attempt");
    #[cfg(target_os = "macos")]
    let _ = preserve_and_assert_macos_unknown(
        &mut root,
        &mut state,
        &attempt,
        "process_start_gate_rejection_is_persisted_without_running_the_node",
    );

    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 0);
    assert_eq!(attempt.execution_records.len(), 1);
    assert!(!attempt.execution_records[0].spawned);
    assert!(
        !marker.exists(),
        "the denied node must not create its marker"
    );
    assert!(
        attempt.execution_records[0]
            .stderr
            .contains("coordination_safely_paused")
    );
}

#[test]
fn generation_replacement_between_nodes_denies_next_start_and_preserves_first_receipt() {
    #[cfg(target_os = "macos")]
    {
        const CHILD: &str = "AI_COCKPIT_TEST_SCOPE_TRANSITION_REDUCED_PATH";
        if std::env::var_os(CHILD).is_none() {
            let inherited = std::env::var_os("PATH").expect("fixture toolchain PATH");
            let restricted = std::env::join_paths(
                std::env::split_paths(&inherited).filter(|entry| !entry.join("lsof").exists()),
            )
            .expect("restricted fixture toolchain PATH");
            let result = Command::new(std::env::current_exe().expect("test executable"))
                .args(["--exact", "generation_replacement_between_nodes_denies_next_start_and_preserves_first_receipt", "--nocapture"])
                .env(CHILD, "1")
                .env("PATH", restricted)
                .output()
                .expect("run real scope transition with the reduced PATH");
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed; 0 failed"),
                "reduced PATH scope transition failed:\n{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        assert!(
            !std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .any(|entry| entry.join("lsof").exists())
        );
    }

    use cockpit_verification::CompositionRegisteredScope;
    use std::collections::BTreeMap;

    let root = repository_with_native_process_fixture();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    for replace_generation in [false, true] {
        let state = tempdir("scope-between-nodes");
        let first = native_process_command("first-node", &["read-file", "README.md"]);
        let mut second = native_process_command("second-node", &["read-file", "README.md"]);
        second.depends_on.push(first.node_id.clone());
        let binding = binding(&base, vec![base.clone(), base.clone()]);
        let recorded = CompositionRegisteredScope {
            owner_work_item_id: "WI-CONSUMER".into(),
            participant_generations: BTreeMap::from([
                ("WI-PROVIDER".into(), 1),
                ("WI-CONSUMER".into(), 1),
            ]),
        };
        assert!(recorded.matches_binding(&binding, 1));
        let synthetic_current = Arc::new(Mutex::new(recorded.clone()));
        let observed_first = Arc::new(Mutex::new(None::<CompositionExecutionRecord>));
        let current_for_gate = Arc::clone(&synthetic_current);
        let first_for_gate = Arc::clone(&observed_first);
        let state_for_gate = state.path().to_path_buf();
        let gate: ProcessStartGate = Arc::new(move |id, spawn| {
            if id == "second-node" {
                let attempt = fs::read_dir(&state_for_gate)
                    .expect("attempt state directory")
                    .filter_map(|entry| {
                        let path = entry.expect("attempt entry").path();
                        if path.extension().is_none_or(|extension| extension != "json") {
                            return None;
                        }
                        let bytes = fs::read(path).expect("read existing checkpoint");
                        serde_json::from_slice::<CompositionAttempt>(&bytes).ok()
                    })
                    .next()
                    .expect("first node must already be durably observed");
                let [first] = attempt.execution_records.as_slice() else {
                    panic!("only the first completed node should be in the checkpoint");
                };
                assert_eq!(first.node_id, "first-node");
                assert!(first.spawned && first.passed && !first.reused);
                assert_eq!(first.exit_code, Some(0));
                assert!(!first.stdout.trim().is_empty());
                assert!(
                    first_for_gate
                        .lock()
                        .unwrap()
                        .replace(first.clone())
                        .is_none()
                );
                if replace_generation {
                    let previous = current_for_gate
                        .lock()
                        .unwrap()
                        .participant_generations
                        .insert("WI-PROVIDER".into(), 2);
                    assert_eq!(previous, Some(1));
                }
            } else {
                assert_eq!(id, "first-node");
            }
            if *current_for_gate.lock().unwrap() != recorded {
                return Err("composition_registered_scope_changed".into());
            }
            spawn()
        });
        let input = input(
            root.path(),
            state.path(),
            binding,
            vec![first, second],
            vec![CompositionPrecondition::satisfied(
                "synthetic-registered-generation",
            )],
        );
        let admission: ProcessAdmissionCheck = Arc::new(|_, accept| accept());
        let attempt = run_composition_with_process_gates(input, admission, gate)
            .expect("the attempt must retain its execution evidence");
        let observed = observed_first.lock().unwrap().clone().unwrap_or_else(|| {
            let reason = attempt.failure.as_deref().and_then(|detail| detail.split(':').next());
            panic!(
                "the next node must reach the start gate after the first attempt checkpoint: {}; reason={reason:?}",
                redacted_attempt_state(&attempt)
            );
        });
        let durable: CompositionAttempt = serde_json::from_slice(
            &fs::read(attempt_record_path(state.path(), &attempt.attempt_id)).unwrap(),
        )
        .unwrap();
        assert_eq!(durable.attempt_id, attempt.attempt_id);
        assert_eq!(durable.execution_records.first(), Some(&observed));
        assert_eq!(durable.execution_records, attempt.execution_records);
        let [_, second] = durable.execution_records.as_slice() else {
            panic!("expected accepted first and recorded second node");
        };
        assert_eq!(second.node_id, "second-node");
        if replace_generation {
            assert!(!durable.passed);
            assert_eq!(durable.processes_spawned, 1);
            assert!(!second.spawned && !second.reused);
            assert!(second.stdout.is_empty());
            assert!(
                second
                    .stderr
                    .contains("composition_registered_scope_changed")
            );
        } else {
            let failure_class = durable.failure.as_deref().and_then(|reason| {
                reason.split(':').next().filter(|class| {
                    class
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                })
            });
            let observer_unknown = durable
                .cleanup
                .as_ref()
                .and_then(|cleanup| cleanup.error.as_deref())
                .is_some_and(|error| error.starts_with("verifier_process_state_unknown:"));
            assert!(
                durable.passed,
                "unchanged scope must complete: {}; failure_class={failure_class:?} second_spawned={} second_passed={} second_exit={:?} observer_unknown={observer_unknown}",
                redacted_attempt_state(&durable),
                second.spawned,
                second.passed,
                second.exit_code
            );
            assert_eq!(durable.processes_spawned, 2);
            assert!(second.spawned && second.passed && !second.reused);
        }
    }
}

fn assert_successful_unowned_execution_and_observation(
    root: &mut TempDir,
    state: &mut TempDir,
    attempt: &CompositionAttempt,
) -> serde_json::Value {
    if attempt.execution_outcome == CompositionExecutionOutcome::Unknown
        && attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
    {
        preserve_unknown_fixture_owners(
            root,
            state,
            std::thread::current()
                .name()
                .unwrap_or("unknown-observer-test"),
            &attempt.attempt_id,
            Path::new(&attempt.isolated_worktree),
            attempt.failure.as_deref(),
        );
    }

    let root_path = root.path().to_path_buf();
    let state_path = state.path().to_path_buf();
    assert!(attempt.supervisor_receipt.is_none());
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records.len(), 1);
    let record = &attempt.execution_records[0];
    assert_eq!(record.node_id, "successful");
    assert!(record.spawned);
    assert!(!record.reused);
    assert!(record.passed);
    assert_eq!(record.exit_code, Some(0));
    assert!(!record.timed_out);
    assert_eq!(record.termination_signal, None);

    let value = serde_json::to_value(attempt).expect("serialize composition attempt");
    let persisted: serde_json::Value = serde_json::from_slice(
        &fs::read(attempt_record_path(&state_path, &attempt.attempt_id))
            .expect("durable attempt bytes"),
    )
    .expect("durable attempt JSON");
    assert_eq!(
        persisted, value,
        "durable result must match returned attempt"
    );
    assert!(persisted.get("supervisorReceipt").is_none());
    assert!(!attempt.is_coherent_successful_terminal());

    let worktree = Path::new(&attempt.isolated_worktree);
    match (
        value["executionOutcome"].as_str(),
        value["cleanupDisposition"].as_str(),
    ) {
        (Some("passed"), Some("cleaned")) => {
            assert!(attempt.passed);
            assert!(attempt.execution_evidence_complete);
            assert!(!attempt.owned_tree_termination_unknown);
            assert!(attempt.failure.is_none());
            let cleanup = attempt.cleanup.as_ref().expect("cleaned worktree record");
            assert!(cleanup.attempted);
            assert!(cleanup.removed);
            assert!(cleanup.error.is_none());
            assert!(!worktree.exists());
            assert!(!worktree_is_registered(&root_path, worktree));
        }
        (Some("unknown"), Some("retained")) => {
            assert!(!attempt.passed);
            assert!(!attempt.execution_evidence_complete);
            assert!(attempt.owned_tree_termination_unknown);
            assert!(attempt.cleanup.is_none());
            let failure = attempt.failure.as_deref().expect("observer failure");
            #[cfg(target_os = "linux")]
            {
                assert_expected_procfs_observer_failure(failure);
                assert!(worktree.is_dir(), "unknown worktree must be retained");
                assert!(worktree_is_registered(&root_path, worktree));
            }
            #[cfg(target_os = "macos")]
            {
                assert_eq!(
                    failure,
                    "verifier_process_state_unknown:lsof exited with status Some(1)"
                );
                assert!(worktree.is_dir(), "unknown worktree must be retained");
                assert!(worktree_is_registered(&root_path, worktree));
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            panic!("only the exact Linux procfs cwd EACCES outcome is accepted: {failure}");
        }
        outcome => panic!("unexpected execution/cleanup outcome: {outcome:?}; {attempt:?}"),
    }
    value
}

#[test]
fn composition_attempt_reports_execution_and_cleanup_separately() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("execution-cleanup-outcomes");
    let attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("successful", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("composition attempt");

    let value =
        assert_successful_unowned_execution_and_observation(&mut root, &mut state, &attempt);
    assert_eq!(value["schemaVersion"], 3);
}

#[test]
fn execution_pass_without_a_supervisor_receipt_is_not_terminal_or_reusable() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("missing-supervisor-receipt");
    let attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("successful", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("composition attempt");

    let _value =
        assert_successful_unowned_execution_and_observation(&mut root, &mut state, &attempt);
    assert!(attempt.supervisor_receipt.is_none());
    assert!(!attempt.is_coherent_successful_terminal());
}

#[test]
#[cfg(not(target_os = "macos"))]
fn coherent_supervisor_receipt_is_required_for_a_successful_terminal() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("coherent-supervisor-receipt");
    let mut attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("successful", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("composition attempt");
    let process_identity =
        current_composition_process_identity().expect("current process identity");
    let boot_id = composition_linux_boot_id().expect("Linux boot identity");
    #[cfg(target_os = "linux")]
    let backend = CompositionSupervisorBackend::LinuxSubreaper;
    #[cfg(all(unix, not(target_os = "linux")))]
    let backend = CompositionSupervisorBackend::UnixProcessGroup;
    #[cfg(windows)]
    let backend = CompositionSupervisorBackend::WindowsProcessGroup;
    let receipt = CompositionSupervisorReceipt {
        schema_version: 1,
        backend,
        attempt_id: attempt.attempt_id.clone(),
        run_nonce: "test-run-nonce".into(),
        generation: 1,
        registered_scope: None,
        owner: process_identity.clone(),
        supervisor: process_identity,
        linux_boot_id: if backend == CompositionSupervisorBackend::LinuxSubreaper {
            boot_id
        } else {
            None
        },
        environment_digest: digest("environment"),
        runtime_version: attempt.binding.verifier.runtime_version.clone(),
        runtime_digest: attempt.binding.verifier.runtime_digest.clone(),
        repository_id: attempt.binding.repository_id.clone(),
        target_sha: attempt.binding.target_sha.clone(),
        snapshot_digest: digest("snapshot"),
        command_plan_digest: attempt.identity.command_digest.clone(),
        input_environment_digest: digest("input-environment"),
        execution_records_digest: execution_records_digest(&attempt.execution_records),
        descendants_reaped_to_echild: backend == CompositionSupervisorBackend::LinuxSubreaper,
    };
    attempt.supervisor_receipt = Some(receipt);

    assert!(
        attempt.is_coherent_successful_terminal(),
        "synthetic receipt coherence failed: {}",
        redacted_attempt_state(&attempt),
    );
    attempt.cleanup_disposition = CompositionCleanupDisposition::Deferred;
    assert!(!attempt.is_coherent_successful_terminal());
    attempt.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
    attempt.execution_records[0].stdout.push_str("tampered");
    assert!(!attempt.is_coherent_successful_terminal());
}

#[test]
fn process_group_backend_does_not_claim_linux_echild_proof() {
    let process_identity =
        current_composition_process_identity().expect("current process identity");
    let execution = CompositionExecutionRecord {
        node_id: "successful".into(),
        program: "true".into(),
        args: Vec::new(),
        identity_digest: digest("process-group-execution"),
        spawned: true,
        reused: false,
        passed: true,
        exit_code: Some(0),
        termination_signal: None,
        stdout: String::new(),
        stderr: String::new(),
        output_digest: digest("process-group-output"),
        timed_out: false,
        predecessor_attempt_id: None,
    };
    let identity = identity("process-group-reap-proof");
    let mut attempt = CompositionAttempt {
        schema_version: 3,
        attempt_id: "composition-process-group-reap-proof".into(),
        binding: binding("target-sha", vec!["participant-sha".into()]),
        identity: identity.clone(),
        preconditions: vec![CompositionPrecondition::satisfied("identity-bound")],
        isolated_worktree: "/tmp/composition-process-group-reap-proof".into(),
        text_conflicts: Vec::new(),
        execution_records: vec![execution],
        processes_spawned: 1,
        reuse_decision: ReuseDecision {
            kind: ReuseDecisionKind::Execute,
            reason: "test execution".into(),
            predecessor_attempt_id: None,
        },
        passed: true,
        failure: None,
        execution_outcome: CompositionExecutionOutcome::Passed,
        execution_evidence_complete: true,
        supervisor_receipt: None,
        cleanup_disposition: CompositionCleanupDisposition::Cleaned,
        owner_termination_signal: None,
        cleanup: Some(CompositionCleanup {
            attempted: true,
            removed: true,
            error: None,
        }),
        recorded_at_unix_nanos: 1,
        owner_pid: Some(process_identity.process_id),
        process_observation_schema_version: 1,
        active_execution_node: None,
        active_process_group_id: None,
        active_process_group_identity: None,
        owned_tree_termination_unknown: false,
    };
    for (backend, nonce) in [
        (
            CompositionSupervisorBackend::UnixProcessGroup,
            "unix-process-group",
        ),
        (
            CompositionSupervisorBackend::WindowsProcessGroup,
            "windows-process-group",
        ),
    ] {
        attempt.supervisor_receipt = Some(CompositionSupervisorReceipt {
            schema_version: 1,
            backend,
            attempt_id: attempt.attempt_id.clone(),
            run_nonce: nonce.into(),
            generation: 1,
            registered_scope: None,
            owner: process_identity.clone(),
            supervisor: process_identity.clone(),
            linux_boot_id: None,
            environment_digest: digest("environment"),
            runtime_version: attempt.binding.verifier.runtime_version.clone(),
            runtime_digest: attempt.binding.verifier.runtime_digest.clone(),
            repository_id: attempt.binding.repository_id.clone(),
            target_sha: attempt.binding.target_sha.clone(),
            snapshot_digest: digest("snapshot"),
            command_plan_digest: identity.command_digest.clone(),
            input_environment_digest: digest("input-environment"),
            execution_records_digest: execution_records_digest(&attempt.execution_records),
            descendants_reaped_to_echild: false,
        });

        let receipt = attempt
            .supervisor_receipt
            .as_ref()
            .expect("supervisor receipt");
        assert!(!receipt.descendants_reaped_to_echild);
        assert!(
            attempt.is_coherent_successful_terminal(),
            "{backend:?} receipts must retain their platform semantics without claiming Linux ECHILD"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn composition_subreaper_test_helper() {
    if std::env::var_os("AI_COCKPIT_RUN_COMPOSITION_SUBREAPER_HELPER").is_none() {
        return;
    }
    assert_eq!(
        initialize_composition_supervisor_backend().expect("initialize subreaper"),
        CompositionSupervisorBackend::LinuxSubreaper
    );
    let mut release_pipe = [0; 2];
    let mut ready_pipe = [0; 2];
    assert_eq!(unsafe { libc::pipe(release_pipe.as_mut_ptr()) }, 0);
    assert_eq!(unsafe { libc::pipe(ready_pipe.as_mut_ptr()) }, 0);
    let started = Instant::now();
    let child = unsafe { libc::fork() };
    assert!(child >= 0, "fork direct verifier-like child");
    if child == 0 {
        unsafe {
            libc::close(release_pipe[1]);
            libc::close(ready_pipe[0]);
            if libc::setpgid(0, 0) != 0 {
                libc::_exit(2);
            }
            libc::alarm(6);
        }
        let mut release = 0_u8;
        if unsafe {
            libc::read(
                release_pipe[0],
                (&mut release as *mut u8).cast::<libc::c_void>(),
                1,
            )
        } != 1
            || release != b'A'
        {
            unsafe { libc::_exit(3) };
        }
        unsafe { libc::close(release_pipe[0]) };
        let grandchild = unsafe { libc::fork() };
        if grandchild == 0 {
            unsafe {
                libc::alarm(6);
                libc::close(libc::STDIN_FILENO);
                libc::close(libc::STDOUT_FILENO);
                libc::close(libc::STDERR_FILENO);
            }
            let ready = b'G';
            if unsafe {
                libc::write(
                    ready_pipe[1],
                    (&ready as *const u8).cast::<libc::c_void>(),
                    1,
                )
            } != 1
            {
                unsafe { libc::_exit(4) };
            }
            unsafe { libc::close(ready_pipe[1]) };
            loop {
                unsafe { libc::pause() };
            }
        }
        unsafe { libc::close(ready_pipe[1]) };
        if grandchild < 0 {
            unsafe { libc::_exit(5) };
        }
        loop {
            unsafe { libc::pause() };
        }
    }
    unsafe {
        libc::close(release_pipe[0]);
        libc::close(ready_pipe[1]);
    }
    let group_set = unsafe { libc::setpgid(child, child) };
    assert_eq!(
        group_set, 0,
        "place only test descendants in their own group"
    );
    assert_eq!(
        unsafe { libc::getpgid(child) },
        child,
        "verifier-like child retains its test-owned process group"
    );
    let release = b'A';
    assert_eq!(
        unsafe {
            libc::write(
                release_pipe[1],
                (&release as *const u8).cast::<libc::c_void>(),
                1,
            )
        },
        1
    );
    unsafe { libc::close(release_pipe[1]) };
    let mut ready = 0_u8;
    let ready_read = unsafe {
        libc::read(
            ready_pipe[0],
            (&mut ready as *mut u8).cast::<libc::c_void>(),
            1,
        )
    };
    unsafe { libc::close(ready_pipe[0]) };
    if ready_read != 1 || ready != b'G' {
        reap_subreaper_test_children_after_alarm();
        panic!("verifier-like grandchild did not become ready");
    }

    if let Err(error) = reap_composition_supervisor_descendants() {
        reap_subreaper_test_children_after_alarm();
        panic!("reaper did not prove complete child cleanup: {error}");
    }
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "reaper waited for the newly adopted live grandchild instead of rescanning it"
    );
    let mut status = 0;
    assert_eq!(unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

#[cfg(target_os = "linux")]
fn reap_subreaper_test_children_after_alarm() {
    let deadline = Instant::now() + Duration::from_secs(7);
    loop {
        let mut status = 0;
        let result = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if result > 0 {
            continue;
        }
        if result < 0 {
            let error = std::io::Error::last_os_error();
            assert_eq!(error.raw_os_error(), Some(libc::ECHILD));
            return;
        }
        assert!(
            Instant::now() < deadline,
            "test child cleanup exceeded deadline"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
fn private_subreaper_watchdog_tempdir() -> TempDir {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "cockpit-composition-subreaper-watchdog-{}-{sequence}",
        std::process::id()
    ));
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    builder
        .create(&path)
        .expect("create private subreaper watchdog directory");
    assert_eq!(
        fs::metadata(&path)
            .expect("watchdog directory metadata")
            .permissions()
            .mode()
            & 0o077,
        0,
        "subreaper watchdog directory must not allow group or other access"
    );
    TempDir {
        path,
        preserve_on_drop: false,
    }
}

#[cfg(target_os = "linux")]
#[test]
fn composition_supervisor_reaps_orphaned_descendants_to_echild() {
    let watchdog_directory = private_subreaper_watchdog_tempdir();
    let mut helper = Command::new(std::env::current_exe().expect("test binary path"));
    helper
        .args([
            "--exact",
            "composition_subreaper_test_helper",
            "--nocapture",
        ])
        .env("AI_COCKPIT_RUN_COMPOSITION_SUBREAPER_HELPER", "1")
        .env("TMPDIR", watchdog_directory.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = helper.spawn().expect("run isolated subreaper test helper");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut timed_out = false;
    loop {
        if child
            .try_wait()
            .expect("poll isolated subreaper test helper")
            .is_some()
        {
            break;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            let cleanup_deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < cleanup_deadline
                && child
                    .try_wait()
                    .expect("poll helper after descendant cleanup")
                    .is_none()
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            if child
                .try_wait()
                .expect("poll helper after cleanup deadline")
                .is_none()
            {
                child.kill().expect("stop timed-out isolated helper");
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child
        .wait_with_output()
        .expect("collect isolated subreaper test helper output");
    assert!(
        !timed_out,
        "subreaper helper exceeded its 10s external watchdog"
    );
    assert!(
        output.status.success(),
        "subreaper helper failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn failed_attempts_are_append_only_and_exact_identity_controls_reuse() {
    let root = repository_with_native_process_fixture();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![native_process_command("failure", &["exit", "17"])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first = run_composition(composition.clone()).expect("first attempt");
    std::thread::sleep(std::time::Duration::from_millis(1));
    let second = run_composition(composition.clone()).expect("retry attempt");
    assert_ne!(first.attempt_id, second.attempt_id);
    assert!(attempt_record_path(state.path(), &first.attempt_id).exists());
    assert!(attempt_record_path(state.path(), &second.attempt_id).exists());
    assert_eq!(
        classify_reuse(&first, &composition).kind,
        ReuseDecisionKind::Unknown
    );

    let mut changed = composition;
    changed.identity.interface_digest = digest("changed-interface");
    assert_eq!(
        classify_reuse(&first, &changed).kind,
        ReuseDecisionKind::Unknown
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn successful_exact_identity_allows_reuse_but_command_change_reexecutes() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("cheap", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    #[cfg(target_os = "linux")]
    let passed = run_composition_with_pure_cache_test_supervisor(composition.clone());
    #[cfg(not(target_os = "linux"))]
    let passed = run_composition(composition.clone());
    let passed = passed.expect("successful attempt");
    if !first_execution_passed_or_macos_observer_unknown(
        &passed,
        &mut root,
        &mut state,
        "successful_exact_identity_allows_reuse_but_command_change_reexecutes",
    ) {
        assert_eq!(
            classify_reuse(&passed, &composition).kind,
            ReuseDecisionKind::Unknown
        );
        return;
    }
    assert_eq!(
        classify_reuse(&passed, &composition).kind,
        ReuseDecisionKind::Unknown
    );

    let mut changed = composition;
    changed.commands = vec![command("cheap", "sh", &["-c", "false"])];
    changed.identity.command_digest = composition_commands_digest(&changed.commands);
    assert_eq!(
        classify_reuse(&passed, &changed).kind,
        ReuseDecisionKind::Unknown
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn repeated_exact_composition_reuses_only_when_inputs_are_observable() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("cheap", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );

    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("first attempt");
    let second =
        run_composition_with_pure_cache_test_supervisor(composition).expect("second attempt");

    assert!(first.passed);
    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "repeated_exact_composition_reuses_only_when_inputs_are_observable",
    );
    assert_eq!(second.execution_records.len(), 1);
    if cfg!(unix) {
        assert_eq!(second.processes_spawned, 0);
        assert!(!second.execution_records[0].spawned);
        assert!(second.execution_records[0].reused);
        assert_eq!(
            second.execution_records[0]
                .predecessor_attempt_id
                .as_deref(),
            Some(first.attempt_id.as_str())
        );
    } else {
        assert_eq!(second.processes_spawned, 1);
        assert!(second.execution_records[0].spawned);
        assert!(!second.execution_records[0].reused);
        assert_eq!(second.reuse_decision.kind, ReuseDecisionKind::Unknown);
    }
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn admission_change_blocks_reuse_even_when_no_process_would_start() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("reusable", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first =
        run_composition_with_test_supervisor(composition.clone()).expect("seed reusable receipt");
    assert!(first.passed);

    let admission_checked = Arc::new(AtomicBool::new(false));
    let was_admission_checked = Arc::clone(&admission_checked);
    let admission_check: ProcessAdmissionCheck = Arc::new(move |_node_id: &str, _accept| {
        was_admission_checked.store(true, Ordering::SeqCst);
        Err("coordination_safely_paused:late-request".into())
    });
    let start_gate: ProcessStartGate = std::sync::Arc::new(
        |_node_id: &str, _spawn: &mut dyn FnMut() -> Result<Child, String>| {
            Err("start gate must not run for a reused node".into())
        },
    );
    let blocked = run_composition_with_process_gates(composition, admission_check, start_gate)
        .expect("a denied reuse is preserved as a failed attempt");

    assert!(
        admission_checked.load(Ordering::SeqCst),
        "the cached result must reach the admission gate before reuse"
    );
    assert!(!blocked.passed);
    assert_ne!(
        blocked.execution_outcome,
        CompositionExecutionOutcome::Passed
    );
    assert_eq!(blocked.processes_spawned, 0);
    assert!(blocked.execution_records.is_empty());
    match blocked.cleanup_disposition {
        CompositionCleanupDisposition::Cleaned => {
            assert!(
                blocked.failure.as_deref()
                    == Some(
                        "composition_reuse_not_admitted:reusable:coordination_safely_paused:late-request"
                    ),
                "a cleanly observed attempt must retain the admission reason; failure={:?}",
                blocked.failure,
            );
            assert!(
                blocked
                    .cleanup
                    .as_ref()
                    .is_some_and(|cleanup| cleanup.removed && cleanup.error.is_none())
            );
            assert!(!Path::new(&blocked.isolated_worktree).exists());
            assert!(!worktree_is_registered(
                root.path(),
                Path::new(&blocked.isolated_worktree)
            ));
        }
        CompositionCleanupDisposition::Retained => {
            assert!(blocked.cleanup.is_none());
            match blocked.failure.as_deref() {
                Some(failure) if failure.starts_with("verifier_process_state_unknown:") => {
                    #[cfg(target_os = "linux")]
                    {
                        assert_expected_procfs_observer_failure(failure);
                        assert!(blocked.owned_tree_termination_unknown);
                        assert_eq!(
                            blocked.execution_outcome,
                            CompositionExecutionOutcome::Unknown
                        );
                        assert!(!blocked.execution_evidence_complete);
                    }
                    #[cfg(target_os = "macos")]
                    {
                        assert_eq!(
                            failure,
                            "verifier_process_state_unknown:lsof exited with status Some(1)"
                        );
                        assert!(blocked.owned_tree_termination_unknown);
                        assert_eq!(
                            blocked.execution_outcome,
                            CompositionExecutionOutcome::Unknown
                        );
                        assert!(!blocked.execution_evidence_complete);
                    }
                    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                    panic!("unexpected cleanup observation on non-Linux Unix: {failure}");
                }
                Some(failure) if failure.starts_with("verifier_descendant_active:") => {
                    let process_id = failure
                        .strip_prefix("verifier_descendant_active:")
                        .and_then(|value| value.parse::<u32>().ok())
                        .filter(|process_id| *process_id > 0)
                        .expect("numeric active process ID");
                    assert_eq!(failure, format!("verifier_descendant_active:{process_id}"));
                    assert!(!blocked.owned_tree_termination_unknown);
                    assert_eq!(
                        blocked.execution_outcome,
                        CompositionExecutionOutcome::Failed
                    );
                    assert!(blocked.execution_evidence_complete);
                }
                failure => panic!("unexpected retained-attempt reason: {failure:?}"),
            }
            assert!(Path::new(&blocked.isolated_worktree).is_dir());
            assert!(worktree_is_registered(
                root.path(),
                Path::new(&blocked.isolated_worktree)
            ));
        }
        disposition => panic!("denied reuse unexpectedly reached {disposition:?}"),
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, PartialEq, Eq)]
struct ProcfsStableIdentity {
    process_id: u32,
    start_time_ticks: u64,
    process_group_id: u32,
    session_id: u32,
}

#[cfg(target_os = "linux")]
fn procfs_decimal(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value.len() == 1 || !value.starts_with('0'))
}

#[cfg(target_os = "linux")]
fn parse_procfs_identity(identity: &str) -> Option<(ProcfsStableIdentity, char)> {
    let mut fields = identity
        .strip_prefix("observed(")?
        .strip_suffix(')')?
        .split(',');
    let process_id = fields.next()?.strip_prefix("pid=")?;
    let start_time_ticks = fields.next()?.strip_prefix("starttime_ticks=")?;
    let process_group_id = fields.next()?.strip_prefix("pgid=")?;
    let session_id = fields.next()?.strip_prefix("sid=")?;
    let state = fields.next()?.strip_prefix("state=")?;
    if fields.next().is_some()
        || ![process_id, start_time_ticks, process_group_id, session_id]
            .into_iter()
            .all(procfs_decimal)
        || state.len() != 1
        || !state.as_bytes()[0].is_ascii_alphabetic()
    {
        return None;
    }
    Some((
        ProcfsStableIdentity {
            process_id: process_id.parse().ok()?,
            start_time_ticks: start_time_ticks.parse().ok()?,
            process_group_id: process_group_id.parse().ok()?,
            session_id: session_id.parse().ok()?,
        },
        state.chars().next()?,
    ))
}

#[cfg(target_os = "linux")]
fn assert_expected_procfs_observer_failure(failure: &str) {
    assert!(
        expected_procfs_observer_failure(failure),
        "unexpected procfs diagnostic: {failure}"
    );
}

#[cfg(target_os = "linux")]
fn procfs_eacces_diagnostic(identity_before: &str, identity_after: &str) -> String {
    format!(
        "verifier_process_state_unknown:cannot inspect process pid=4242 filter_uid=Some(1000) phase=procfs.cwd error_kind=PermissionDenied errno={} identity_state=observed identity_before={identity_before} identity_after={identity_after} message=Permission denied (os error {}) working directory",
        libc::EACCES,
        libc::EACCES
    )
}

#[cfg(target_os = "linux")]
const FD_DIRECTORY_ESRCH_DIAGNOSTIC_REPLAY: &str = "cannot inspect process pid=248778 filter_uid=Some(1001) phase=procfs.fd-directory error_kind=PermissionDenied errno=13 identity_state=unknown identity_before=observed(pid=248778,starttime_ticks=86173,pgid=38553,sid=38553,state=R) identity_after=unknown(identity stat read failed error_kind=Uncategorized errno=3: No such process (os error 3)) message=Permission denied (os error 13) file descriptors";

#[cfg(target_os = "linux")]
fn expected_procfs_observer_failure(failure: &str) -> bool {
    let Some(diagnostic) =
        failure.strip_prefix("verifier_process_state_unknown:cannot inspect process pid=")
    else {
        return false;
    };
    let Some((process_id, rest)) = diagnostic.split_once(" filter_uid=Some(") else {
        return false;
    };
    let Some((uid, rest)) = rest.split_once(") phase=") else {
        return false;
    };
    if !procfs_decimal(process_id) || !procfs_decimal(uid) || uid.parse::<u32>().is_err() {
        return false;
    }
    let Some(process_id) = process_id.parse::<u32>().ok().filter(|pid| *pid > 0) else {
        return false;
    };
    let Some((envelope, identities)) = rest.split_once(" identity_before=") else {
        return false;
    };
    let Some((before, after_and_message)) = identities.split_once(" identity_after=") else {
        return false;
    };
    let Some((before, _)) = parse_procfs_identity(before) else {
        return false;
    };
    if before.process_id != process_id {
        return false;
    }
    match envelope {
        "procfs.cwd error_kind=PermissionDenied errno=13 identity_state=observed" => {
            let Some((after, message)) = after_and_message.split_once(" message=") else {
                return false;
            };
            let Some((after, _)) = parse_procfs_identity(after) else {
                return false;
            };
            before == after && message == "Permission denied (os error 13) working directory"
        }
        "procfs.fd-directory error_kind=PermissionDenied errno=13 identity_state=unknown" => {
            after_and_message
                == "unknown(identity stat read failed error_kind=Uncategorized errno=3: No such process (os error 3)) message=Permission denied (os error 13) file descriptors"
        }
        _ => false,
    }
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_observer_diagnostic_accepts_fd_directory_esrch_replay() {
    let failure = format!("verifier_process_state_unknown:{FD_DIRECTORY_ESRCH_DIAGNOSTIC_REPLAY}");
    assert!(expected_procfs_observer_failure(&failure));
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_observer_diagnostic_rejects_errno130() {
    let identity = "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)";
    let failure = procfs_eacces_diagnostic(identity, identity).replace("errno=13", "errno=130");
    assert!(!expected_procfs_observer_failure(&failure));
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_observer_diagnostic_rejects_cwd_extra() {
    let identity = "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)";
    let failure =
        procfs_eacces_diagnostic(identity, identity).replace("procfs.cwd", "procfs.cwd-extra");
    assert!(!expected_procfs_observer_failure(&failure));
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_observer_diagnostic_rejects_incomplete_or_extended_fields() {
    let identity = "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)";
    let cwd = procfs_eacces_diagnostic(identity, identity);
    let fd = format!("verifier_process_state_unknown:{FD_DIRECTORY_ESRCH_DIAGNOSTIC_REPLAY}");
    for valid in [&cwd, &fd] {
        assert!(expected_procfs_observer_failure(valid));
        for field in [
            "pid=",
            "filter_uid=",
            "phase=",
            "error_kind=",
            "errno=",
            "identity_state=",
            "identity_before=",
            "identity_after=",
            "message=",
        ] {
            let missing = valid.replacen(field, "", 1);
            assert!(
                !expected_procfs_observer_failure(&missing),
                "missing {field}: {missing}"
            );
            let duplicate = valid.replacen(field, &format!("{field}duplicate {field}"), 1);
            assert!(
                !expected_procfs_observer_failure(&duplicate),
                "duplicate {field}: {duplicate}"
            );
        }
        for invalid in [
            format!("{valid} trailing text"),
            format!("{valid}\n"),
            valid.replacen(" phase=", " extra=value phase=", 1),
            valid.replacen(") phase=", " phase=", 1),
            valid.replacen("filter_uid=Some(", "filter_uid=None(", 1),
            valid.replacen(
                "error_kind=PermissionDenied errno=13",
                "error_kind=NotFound errno=2",
                1,
            ),
        ] {
            assert!(!expected_procfs_observer_failure(&invalid), "{invalid}");
        }
    }
    for (from, to) in [
        ("pid=4242 filter_uid", "pid=42420 filter_uid"),
        ("Some(1000)", "Some(uid)"),
        ("Some(1000)", "Some(1000)extra"),
        ("Some(1000)", "Some(4294967296)"),
        ("identity_state=observed", "identity_state=unknown"),
        ("PermissionDenied errno", "PermissionDeniedExtra errno"),
        ("working directory", "file descriptors"),
        ("identity_after=observed(", "identity_after=unknown("),
    ] {
        let invalid = cwd.replacen(from, to, 1);
        assert!(!expected_procfs_observer_failure(&invalid), "{invalid}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_observer_diagnostic_rejects_malformed_identities() {
    let identity = "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)";
    for malformed in [
        "observed(starttime_ticks=7,pgid=41,sid=41,state=R)",
        "observed(pid=4242,pgid=41,sid=41,state=R)",
        "observed(pid=4242,starttime_ticks=7,sid=41,state=R)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,state=R)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R,pid=4242)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R,extra=1)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=RS)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=é)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state= )",
        "observed(pid=42420,starttime_ticks=7,pgid=41,sid=41,state=R)",
        "observed(pid=+4242,starttime_ticks=7,pgid=41,sid=41,state=R)",
        "observed(pid=4242,starttime_ticks=18446744073709551616,pgid=41,sid=41,state=R)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)extra",
    ] {
        for failure in [
            procfs_eacces_diagnostic(malformed, identity),
            procfs_eacces_diagnostic(identity, malformed),
        ] {
            assert!(!expected_procfs_observer_failure(&failure), "{failure}");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_observer_diagnostic_rejects_other_fd_directory_unknowns() {
    let valid = format!("verifier_process_state_unknown:{FD_DIRECTORY_ESRCH_DIAGNOSTIC_REPLAY}");
    for (from, to) in [
        ("pid=248778 filter_uid", "pid=2487780 filter_uid"),
        ("pid=248778,starttime", "pid=2487780,starttime"),
        ("procfs.fd-directory", "procfs.fd-directory-extra"),
        ("procfs.fd-directory", "procfs.fd-target:1"),
        ("identity_state=unknown", "identity_state=observed"),
        ("identity_before=observed(", "identity_before=unknown("),
        ("state=R)", "state=RS)"),
        ("identity_after=unknown(", "identity_after=observed("),
        (
            "error_kind=Uncategorized errno=3",
            "error_kind=NotFound errno=3",
        ),
        ("errno=3: No such process", "errno=13: No such process"),
        (
            "No such process (os error 3)",
            "No such process (os error 3) extra=value",
        ),
        (
            "Uncategorized errno=3: No such process (os error 3)",
            "NotFound errno=2: No such file or directory (os error 2)",
        ),
        ("file descriptors", "working directory"),
    ] {
        let invalid = valid.replacen(from, to, 1);
        assert!(!expected_procfs_observer_failure(&invalid), "{invalid}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_cwd_eacces_identity_accepts_state_transition() {
    let failure = procfs_eacces_diagnostic(
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=S)",
    );

    assert!(expected_procfs_observer_failure(&failure));
    assert_expected_procfs_observer_failure(&failure);
}

#[cfg(target_os = "linux")]
#[test]
fn procfs_cwd_eacces_identity_rejects_each_stable_field_change() {
    let identity_before = "observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R)";
    for identity_after in [
        "observed(pid=4243,starttime_ticks=7,pgid=41,sid=41,state=S)",
        "observed(pid=4242,starttime_ticks=8,pgid=41,sid=41,state=S)",
        "observed(pid=4242,starttime_ticks=7,pgid=42,sid=41,state=S)",
        "observed(pid=4242,starttime_ticks=7,pgid=41,sid=42,state=S)",
    ] {
        let failure = procfs_eacces_diagnostic(identity_before, identity_after);
        assert!(
            !expected_procfs_observer_failure(&failure),
            "stable identity change must fail closed: {identity_after}"
        );
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn pause_write_cannot_commit_between_reuse_admission_and_receipt_acceptance() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("reuse-pause-race");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("reusable", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first =
        run_composition_with_test_supervisor(composition.clone()).expect("seed reusable receipt");
    assert!(first.passed);

    let paused = Arc::new(Mutex::new(false));
    let check_paused = Arc::clone(&paused);
    let (checked_tx, checked_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    let resume_rx = Mutex::new(resume_rx);
    let admission_check: ProcessAdmissionCheck = Arc::new(move |_node_id: &str, accept| {
        let pause_state = check_paused.lock().expect("pause state");
        if *pause_state {
            return Err("coordination_safely_paused:late-request".into());
        }
        checked_tx
            .send(())
            .expect("signal completed admission check");
        resume_rx
            .lock()
            .expect("resume receiver")
            .recv()
            .expect("wait for pause commit");
        accept()
    });
    let start_gate: ProcessStartGate = Arc::new(
        |_node_id: &str, _spawn: &mut dyn FnMut() -> Result<Child, String>| {
            Err("start gate must not run for a reused node".into())
        },
    );

    let runner = std::thread::spawn(move || {
        run_composition_with_process_gates(composition, admission_check, start_gate)
            .expect("race attempt is durably recorded")
    });
    checked_rx
        .recv()
        .expect("reuse admission must be checked before acceptance");
    let pause_writer_state = Arc::clone(&paused);
    let (pause_attempting_tx, pause_attempting_rx) = mpsc::channel();
    let pause_writer = std::thread::spawn(move || {
        pause_attempting_tx
            .send(())
            .expect("signal pause write attempt");
        *pause_writer_state.lock().expect("pause state") = true;
    });
    pause_attempting_rx
        .recv()
        .expect("pause writer starts while admission synchronization is held");
    assert!(matches!(
        paused.try_lock(),
        Err(std::sync::TryLockError::WouldBlock)
    ));
    resume_tx
        .send(())
        .expect("allow the reuse path to continue");
    let attempt = runner.join().expect("composition worker");
    pause_writer.join().expect("pause writer");

    assert!(
        attempt.passed,
        "the cached receipt is accepted before a concurrent pause can commit: {}",
        redacted_attempt_state(&attempt),
    );
    assert!(attempt.execution_records[0].reused);
    assert!(*paused.lock().expect("pause state"));
}

#[test]
#[cfg(not(target_os = "macos"))]
fn failed_attempt_cannot_become_reusable_by_tampering_with_its_pass_flag() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("tampered-attempt-state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("must-fail", "false", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );

    let failed = run_composition(composition.clone()).expect("failed attempt is recorded");
    assert!(!failed.passed);
    let attempt_path = attempt_record_path(state.path(), &failed.attempt_id);
    let mut persisted: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempt_path).expect("persisted attempt bytes"))
            .expect("persisted attempt JSON");
    persisted["executionRecords"][0]["passed"] = serde_json::Value::Bool(true);
    fs::write(
        &attempt_path,
        serde_json::to_vec_pretty(&persisted).expect("serialize tampered attempt"),
    )
    .expect("tamper only the pass flag");

    let retry = run_composition(composition).expect("retry executes the required node");

    assert!(!retry.passed);
    assert_eq!(retry.processes_spawned, 1);
    assert!(retry.execution_records[0].spawned);
    assert!(!retry.execution_records[0].reused);
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn inherited_path_cannot_substitute_a_composition_verifier() {
    use std::os::unix::fs::PermissionsExt;

    fn binding_diagnostic() -> String {
        let valid_optional_home = |key| {
            std::env::var_os(key).is_none_or(|value| {
                let path = PathBuf::from(value);
                path.is_absolute()
                    && fs::symlink_metadata(&path).is_ok_and(|metadata| {
                        metadata.is_dir() && !metadata.file_type().is_symlink()
                    })
            })
        };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut candidates = Vec::new();
        if let Some(home) = &home {
            candidates.push(home.join(".cargo/bin"));
        }
        if let Some(cargo_home) = std::env::var_os("CARGO_HOME") {
            let cargo_home = PathBuf::from(cargo_home);
            if cargo_home.is_absolute() {
                candidates.push(cargo_home.join("bin"));
            }
        }
        candidates.extend(
            [
                "/usr/bin",
                "/bin",
                "/usr/local/bin",
                "/opt/homebrew/bin",
                "/opt/local/bin",
            ]
            .into_iter()
            .map(PathBuf::from),
        );
        let trusted_roots = candidates
            .into_iter()
            .filter_map(|path| fs::canonicalize(path).ok())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>();
        let first_cargo = trusted_roots
            .iter()
            .map(|root| root.join("cargo"))
            .find(|path| {
                fs::metadata(path).is_ok_and(|metadata| {
                    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
                })
            });
        let identity_trusted = first_cargo.as_ref().and_then(|path| {
            fs::canonicalize(path)
                .ok()
                .map(|identity| trusted_roots.iter().any(|root| identity.starts_with(root)))
        });
        format!(
            "home_canonical={} cargo_home_valid={} rustup_home_valid={} trusted_roots_present={} cargo_found={} cargo_identity_trusted={identity_trusted:?}",
            home.is_none_or(|path| fs::canonicalize(path).is_ok()),
            valid_optional_home("CARGO_HOME"),
            valid_optional_home("RUSTUP_HOME"),
            !trusted_roots.is_empty(),
            first_cargo.is_some(),
        )
    }

    if std::env::var_os("COMPOSITION_HOSTILE_PATH_CHILD").is_some() {
        let root = PathBuf::from(std::env::var_os("COMPOSITION_HOSTILE_PATH_ROOT").expect("root"));
        let state =
            PathBuf::from(std::env::var_os("COMPOSITION_HOSTILE_PATH_STATE").expect("state"));
        let base = run(&root, &["rev-parse", "refs/heads/main"]);
        let marker = state.join("fake-cargo-ran");
        let trusted_marker = state.join("trusted-cargo-ran");
        let attempt = run_composition(input(
            &root,
            &state,
            binding(&base, vec![base.clone(), base.clone()]),
            vec![command("required-cargo", "cargo", &["--version"])],
            vec![CompositionPrecondition::satisfied("identity-bound")],
        ))
        .expect("composition records the verifier result");
        assert!(
            !marker.exists(),
            "an inherited PATH entry must not substitute the Contract-required verifier"
        );
        assert!(
            attempt.passed,
            "the test-owned trusted cargo fixture must pass: outcome={:?} executable_unbound={} spawned={} fake_cargo_ran={} trusted_cargo_ran={} binding_diagnostic={}",
            attempt.execution_outcome,
            attempt.failure.as_deref() == Some("composition_executable_unbound"),
            attempt.processes_spawned,
            marker.exists(),
            trusted_marker.exists(),
            binding_diagnostic(),
        );
        assert_eq!(attempt.processes_spawned, 1);
        assert!(trusted_marker.exists(), "the trusted fixture must run");
        fs::remove_file(&trusted_marker).expect("reset trusted fixture marker");

        let mut unbound_override = input(
            &root,
            &state,
            binding(&base, vec![base.clone(), base.clone()]),
            vec![command("override-cargo", "cargo", &["--version"])],
            vec![CompositionPrecondition::satisfied("identity-bound")],
        );
        unbound_override.commands[0].environment.insert(
            "RUSTUP_TOOLCHAIN".into(),
            "missing-runtime-toolchain".into(),
        );
        let rejected = run_composition(unbound_override).expect("reject unbound override");
        assert!(!rejected.passed);
        assert_eq!(
            rejected.failure.as_deref(),
            Some("unbound_runtime_environment_override")
        );
        assert_eq!(rejected.processes_spawned, 0);
        assert!(
            !trusted_marker.exists(),
            "an unbound overlay must not start the trusted fixture"
        );
        assert!(
            !marker.exists(),
            "an unbound toolchain overlay must be rejected before process start"
        );
        return;
    }

    let root = repository();
    let state = tempdir("hostile-path-state");
    let fake_bin = tempdir("hostile-path-bin");
    let trusted_home = tempdir("trusted-cargo-home");
    let cargo_home = trusted_home.path().join(".cargo");
    let trusted_bin = cargo_home.join("bin");
    fs::create_dir_all(&trusted_bin).expect("create test-owned trusted cargo bin");
    let marker = state.path().join("fake-cargo-ran");
    let trusted_marker = state.path().join("trusted-cargo-ran");
    let fake_cargo = fake_bin.path().join("cargo");
    compile_native_mock(&fake_cargo, &cargo_mock_source(&marker, false));
    let fake_probe = Command::new(&fake_cargo)
        .status()
        .expect("probe test-owned fake cargo marker");
    assert!(fake_probe.success());
    assert!(marker.exists(), "fake cargo marker must detect execution");
    fs::remove_file(&marker).expect("reset fake cargo marker before composition");
    let trusted_cargo = trusted_bin.join("cargo");
    compile_native_mock(&trusted_cargo, &cargo_mock_source(&trusted_marker, true));

    let mut paths = vec![fake_bin.path().to_path_buf()];
    if let Some(system_path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&system_path));
    }
    let inherited_path = std::env::join_paths(paths).expect("hostile PATH");
    let child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "inherited_path_cannot_substitute_a_composition_verifier",
        ])
        .env("COMPOSITION_HOSTILE_PATH_CHILD", "1")
        .env("COMPOSITION_HOSTILE_PATH_ROOT", root.path())
        .env("COMPOSITION_HOSTILE_PATH_STATE", state.path())
        .env("HOME", trusted_home.path())
        .env("CARGO_HOME", &cargo_home)
        .env("PATH", inherited_path)
        .env("RUSTUP_TOOLCHAIN", "missing-runtime-toolchain")
        .env("RUSTFLAGS", "--runtime-must-not-inherit-this")
        .output()
        .expect("run isolated child with hostile inherited PATH");

    assert!(
        child.status.success(),
        "hostile PATH child failed; stdout: {}; stderr: {}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(!marker.exists(), "fake cargo must never run");
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn read_set_under_a_parent_symlink_is_not_reusable() {
    use std::os::unix::fs::symlink;

    let mut root = repository();
    let external = tempdir("read-set-symlink-target");
    fs::write(external.path().join("input.txt"), "external bytes\n").expect("external input");
    symlink(external.path(), root.path().join("linked"))
        .expect("symlink parent into external directory");
    run(root.path(), &["add", "linked"]);
    run(root.path(), &["commit", "-qm", "add linked input"]);
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("read-set-symlink-state");
    let mut external_read = command("external-read", "cat", &["linked/input.txt"]);
    external_read.input_paths = vec!["linked/input.txt".into()];
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![external_read],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );

    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("first composition");
    let second =
        run_composition_with_pure_cache_test_supervisor(composition).expect("second composition");

    assert!(first.passed);
    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "read_set_under_a_parent_symlink_is_not_reusable",
    );
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(!second.execution_records[0].reused);
}

include!("composition/process_worktree_recovery.rs");

#[test]
#[cfg(not(target_os = "macos"))]
fn changed_command_only_reexecutes_the_affected_node() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let first_input = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![
            command("stable", "true", &[]),
            command("changed", "true", &[]),
        ],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first = run_composition_with_pure_cache_test_supervisor(first_input.clone())
        .expect("first attempt");
    assert!(first.passed);

    let second_input = input(
        root.path(),
        state.path(),
        first_input.binding,
        vec![
            command("stable", "true", &[]),
            command("changed", "false", &[]),
        ],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let second =
        run_composition_with_pure_cache_test_supervisor(second_input).expect("second attempt");

    assert!(!second.passed);
    if cfg!(unix) {
        assert_eq!(second.processes_spawned, 1);
        assert!(!second.execution_records[0].spawned);
        assert!(second.execution_records[0].reused);
        assert!(second.execution_records[1].spawned);
    } else {
        assert_eq!(second.processes_spawned, 2);
        assert!(second.execution_records[0].spawned);
        assert!(!second.execution_records[0].reused);
        assert!(second.execution_records[1].spawned);
    }
    assert!(!second.execution_records[1].passed);
}

#[test]
#[cfg(not(target_os = "macos"))]
fn changed_source_file_only_reexecutes_nodes_that_observe_that_file() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-qb", "provider"]);
    fs::write(root.path().join("api.txt"), "api-v1\n").expect("api input");
    fs::write(root.path().join("docs.txt"), "docs-stable\n").expect("docs input");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "provider-v1"]);
    let first_head = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-q", "main"]);

    let mut state = tempdir("state");
    let mut api = command("api", "true", &[]);
    api.input_paths = vec!["api.txt".into()];
    let mut docs = command("docs", "true", &[]);
    docs.input_paths = vec!["docs.txt".into()];
    let first_input = input(
        root.path(),
        state.path(),
        binding(&base, vec![first_head.clone(), base.clone()]),
        vec![api.clone(), docs.clone()],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first = run_composition_with_pure_cache_test_supervisor(first_input.clone())
        .expect("first attempt");
    if !first_execution_passed_or_macos_observer_unknown(
        &first,
        &mut root,
        &mut state,
        "changed_source_file_only_reexecutes_nodes_that_observe_that_file",
    ) {
        assert_eq!(
            classify_reuse(&first, &first_input).kind,
            ReuseDecisionKind::Unknown
        );
        return;
    }

    run(root.path(), &["checkout", "-q", "provider"]);
    fs::write(root.path().join("api.txt"), "api-v2\n").expect("updated api input");
    run(root.path(), &["add", "api.txt"]);
    run(root.path(), &["commit", "-qm", "provider-api-v2"]);
    let second_head = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-q", "main"]);

    let second = run_composition_with_pure_cache_test_supervisor(input(
        root.path(),
        state.path(),
        binding(&base, vec![second_head, base.clone()]),
        vec![api, docs],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("second attempt");

    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "changed_source_file_only_reexecutes_nodes_that_observe_that_file",
    );
    assert_eq!(second.processes_spawned, if cfg!(unix) { 1 } else { 2 });
    let api_record = second
        .execution_records
        .iter()
        .find(|record| record.node_id == "api")
        .unwrap();
    let docs_record = second
        .execution_records
        .iter()
        .find(|record| record.node_id == "docs")
        .unwrap();
    assert!(api_record.spawned);
    assert!(!api_record.reused);
    assert_eq!(docs_record.spawned, !cfg!(unix));
    assert_eq!(docs_record.reused, cfg!(unix));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn changed_upstream_receipt_reexecutes_transitive_dependents_only() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-qb", "provider"]);
    fs::write(root.path().join("api.txt"), "api-v1\n").expect("api input");
    fs::write(root.path().join("docs.txt"), "docs-stable\n").expect("docs input");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "provider-v1"]);
    let first_head = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-q", "main"]);

    let mut state = tempdir("state");
    let mut source = command("source", "cat", &["api.txt"]);
    source.input_paths = vec!["api.txt".into()];
    let mut consumer = command("consumer", "true", &[]);
    consumer.depends_on = vec!["source".into()];
    let mut transitive = command("transitive", "true", &[]);
    transitive.depends_on = vec!["consumer".into()];
    let mut independent = command("independent", "true", &[]);
    independent.input_paths = vec!["docs.txt".into()];
    let commands = vec![
        source.clone(),
        consumer.clone(),
        transitive.clone(),
        independent.clone(),
    ];
    let first = run_composition_with_pure_cache_test_supervisor(input(
        root.path(),
        state.path(),
        binding(&base, vec![first_head.clone(), base.clone()]),
        commands.clone(),
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("first attempt");
    assert!(
        first.passed,
        "first dependency attempt: outcome={:?} complete={} lsof_partial_status_one={} other_failure={} post_failure_worktree_present={} post_failure_worktree_canonical={} cleanup={:?} owned_tree_unknown={} node_results={:?}",
        first.execution_outcome,
        first.execution_evidence_complete,
        first.failure.as_deref()
            == Some("verifier_process_state_unknown:lsof exited with status Some(1)"),
        first.failure.is_some()
            && first.failure.as_deref()
                != Some("verifier_process_state_unknown:lsof exited with status Some(1)"),
        Path::new(&first.isolated_worktree).exists(),
        fs::canonicalize(&first.isolated_worktree).is_ok(),
        first.cleanup_disposition,
        first.owned_tree_termination_unknown,
        first
            .execution_records
            .iter()
            .map(|record| (
                &record.node_id,
                record.passed,
                record.exit_code,
                record.termination_signal
            ))
            .collect::<Vec<_>>()
    );

    run(root.path(), &["checkout", "-q", "provider"]);
    fs::write(root.path().join("api.txt"), "api-v2\n").expect("updated api input");
    run(root.path(), &["add", "api.txt"]);
    run(root.path(), &["commit", "-qm", "provider-api-v2"]);
    let second_head = run(root.path(), &["rev-parse", "HEAD"]);
    run(root.path(), &["checkout", "-q", "main"]);

    let second = run_composition_with_pure_cache_test_supervisor(input(
        root.path(),
        state.path(),
        binding(&base, vec![second_head, base.clone()]),
        commands,
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("second attempt");

    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "changed_upstream_receipt_reexecutes_transitive_dependents_only",
    );
    assert_eq!(second.processes_spawned, if cfg!(unix) { 3 } else { 4 });
    for node_id in ["source", "consumer", "transitive"] {
        let record = second
            .execution_records
            .iter()
            .find(|record| record.node_id == node_id)
            .unwrap();
        assert!(record.spawned, "{node_id} must be re-executed");
        assert!(
            !record.reused,
            "{node_id} cannot reuse a stale dependency receipt"
        );
    }
    let independent = second
        .execution_records
        .iter()
        .find(|record| record.node_id == "independent")
        .unwrap();
    assert_eq!(independent.spawned, !cfg!(unix));
    assert_eq!(independent.reused, cfg!(unix));
}

#[test]
#[cfg(not(target_os = "macos"))]
fn actual_command_environment_change_invalidates_reuse_even_when_json_identity_is_stale() {
    let root = repository_with_native_process_fixture();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let mut first_command = native_process_command(
        "environment-check",
        &["env-equals", "COMPOSITION_FLAVOR", "one"],
    );
    first_command
        .environment
        .insert("COMPOSITION_FLAVOR".into(), "one".into());
    let mut first_input = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![first_command],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    first_input.timeout_seconds = 30;
    let first = run_composition_with_pure_cache_test_supervisor(first_input.clone())
        .expect("first attempt");
    assert!(first.passed, "first attempt: {first:?}");

    let mut second_input = first_input;
    second_input.commands[0]
        .environment
        .insert("COMPOSITION_FLAVOR".into(), "two".into());
    let second =
        run_composition_with_pure_cache_test_supervisor(second_input).expect("second attempt");

    assert!(!second.passed);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
}

#[test]
#[cfg(not(target_os = "macos"))]
fn inherited_environment_does_not_enter_runtime_child_or_invalidate_reuse() {
    let child_mode = std::env::var_os("COMPOSITION_ENV_CHILD").is_some();
    if child_mode {
        let root = PathBuf::from(std::env::var_os("COMPOSITION_ENV_ROOT").expect("root path"));
        let state = PathBuf::from(std::env::var_os("COMPOSITION_ENV_STATE").expect("state path"));
        let base = run(&root, &["rev-parse", "refs/heads/main"]);
        let check = command("inherited-environment-check", "env", &[]);
        let attempt = run_composition_with_pure_cache_test_supervisor(input(
            &root,
            &state,
            binding(&base, vec![base.clone(), base.clone()]),
            vec![check],
            vec![CompositionPrecondition::satisfied("identity-bound")],
        ))
        .expect("child composition attempt");
        assert!(attempt.passed, "child composition failed: {attempt:?}");
        return;
    }

    let root = repository();
    let state = tempdir("inherited-environment-state");
    for flavor in ["one", "two"] {
        let child = Command::new(std::env::current_exe().expect("integration-test executable"))
            .args([
                "--exact",
                "inherited_environment_does_not_enter_runtime_child_or_invalidate_reuse",
            ])
            .env("COMPOSITION_ENV_CHILD", "1")
            .env("COMPOSITION_ENV_ROOT", root.path())
            .env("COMPOSITION_ENV_STATE", state.path())
            .env("COMPOSITION_EXTERNAL_FLAVOR", flavor)
            .output()
            .expect("spawn separate test process");
        assert!(
            child.status.success(),
            "child process for flavor {flavor} failed with {:?}; stdout: {}; stderr: {}",
            child.status,
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
    }

    let mut attempts = fs::read_dir(state.path())
        .expect("composition state directory")
        .map(|entry| {
            let path = entry.expect("attempt entry").path();
            serde_json::from_slice::<serde_json::Value>(&fs::read(path).expect("attempt bytes"))
                .expect("attempt JSON")
        })
        .collect::<Vec<_>>();
    attempts.sort_by_key(|attempt| {
        attempt["recordedAtUnixNanos"]
            .as_u64()
            .expect("recorded timestamp")
    });
    assert_eq!(attempts.len(), 2, "both processes must persist an attempt");
    assert_eq!(attempts[0]["processesSpawned"], 1);
    assert_eq!(
        attempts[1]["processesSpawned"],
        if cfg!(unix) { 0 } else { 1 },
        "unobservable Windows read sets execute again instead of reusing"
    );
    assert_eq!(
        attempts[1]["executionRecords"][0]["reused"],
        cfg!(unix),
        "reuse is permitted only when the platform provides a bounded input-read proof"
    );
    assert!(
        !attempts[1]["executionRecords"][0]["stdout"]
            .as_str()
            .unwrap_or_default()
            .contains("COMPOSITION_EXTERNAL_FLAVOR")
    );
}

#[cfg(unix)]
#[test]
fn untrusted_absolute_executable_fails_before_spawn() {
    use std::os::unix::fs::PermissionsExt;

    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let executable = root.path().join("verify-tool");
    fs::write(&executable, "#!/bin/sh\nexit 0\n").expect("write initial verifier");
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))
        .expect("make initial verifier executable");
    let mut check = command("toolchain-check", executable.to_str().unwrap(), &[]);
    check.input_paths = vec!["README.md".into()];
    let first_input = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![check],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let attempt = run_composition(first_input).expect("attempt rejects untrusted executable");
    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 0);
    assert!(attempt.execution_records.is_empty());
    assert_eq!(
        attempt.failure.as_deref(),
        Some("composition_executable_unbound")
    );
}

#[cfg(unix)]
#[test]
fn unbound_command_path_override_fails_before_spawn() {
    use std::os::unix::fs::PermissionsExt;

    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let path_override = tempdir("command-path");
    let executable = path_override.path().join("sh");
    fs::write(&executable, "#!/bin/sh\nexit 0\n").expect("write initial command executable");
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))
        .expect("make command executable");
    let mut check = command("path-toolchain-check", "sh", &[]);
    check.environment.insert(
        "PATH".into(),
        path_override.path().to_string_lossy().into_owned(),
    );
    let first_input = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![check],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let attempt = run_composition(first_input).expect("attempt rejects PATH overlay");
    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 0);
    assert!(attempt.execution_records.is_empty());
    assert_eq!(
        attempt.failure.as_deref(),
        Some("unbound_runtime_environment_override")
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn unbounded_external_reads_execute_again_but_independent_node_reuses() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("unbounded-read-state");
    let external = tempdir("unbounded-read-source");
    let source = external.path().join("source.txt");
    fs::write(&source, "version-one\n").expect("write external source");
    let mut check = command("external-read", "cat", &[source.to_str().unwrap()]);
    check.input_paths = vec!["README.md".into()];
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![check, command("independent", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let original_json = serde_json::to_vec(&composition).expect("serialize composition input");

    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("first attempt");
    fs::write(&source, "version-two\n").expect("change external source without editing input");
    assert_eq!(
        serde_json::to_vec(&composition).expect("serialize unchanged composition input"),
        original_json
    );
    let second =
        run_composition_with_pure_cache_test_supervisor(composition).expect("second attempt");

    assert!(first.passed);
    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "unbounded_external_reads_execute_again_but_independent_node_reuses",
    );
    assert_eq!(first.processes_spawned, 2);
    assert_eq!(second.processes_spawned, if cfg!(unix) { 1 } else { 2 });
    assert!(!second.execution_records[0].reused);
    assert_eq!(second.execution_records[1].reused, cfg!(unix));
    assert!(second.execution_records[1].node_id == "independent");
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn relative_executable_uses_isolated_worktree_bytes_and_changes_identity() {
    let root = repository();
    let state = tempdir("relative-executable-state");
    let executable = root.path().join("tools/check");
    fs::create_dir_all(executable.parent().expect("tools parent")).expect("create tools directory");
    compile_native_mock(&executable, "fn main() {}");
    run(root.path(), &["add", "tools/check"]);
    run(root.path(), &["commit", "-qm", "add relative executable"]);
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let check = command("relative-check", "./tools/check", &[]);
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![check],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );

    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("first attempt");
    assert!(first.passed, "first attempt: {first:?}");
    assert_ne!(
        first.identity.toolchain_digest,
        CompositionIdentity::default().toolchain_digest,
        "the Runtime must hash the executable resolved from the isolated worktree"
    );

    compile_native_mock(&executable, "fn main() { std::process::exit(19); }");
    run(root.path(), &["add", "tools/check"]);
    run(
        root.path(),
        &["commit", "-qm", "change relative executable"],
    );
    let next_head = run(root.path(), &["rev-parse", "HEAD"]);
    let mut second_input = composition;
    second_input.binding.target_sha = next_head.clone();
    second_input.binding.participant_heads = vec![next_head.clone(), next_head];
    let second =
        run_composition_with_pure_cache_test_supervisor(second_input).expect("second attempt");

    assert!(!second.passed);
    assert_eq!(second.processes_spawned, 1);
    assert_eq!(second.execution_records[0].exit_code, Some(19));
    assert_ne!(
        second.identity.toolchain_digest,
        first.identity.toolchain_digest
    );
}

#[test]
fn empty_required_checks_fail_closed_without_a_worktree_or_process() {
    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("state");
    let attempt = run_composition(input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        Vec::new(),
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("empty composition attempt");

    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 0);
    assert_eq!(attempt.failure.as_deref(), Some("required_checks_empty"));
    assert!(
        attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| !cleanup.attempted)
    );
}

fn timed_out_composition_fixture(root: &TempDir, state: &TempDir) -> CompositionInput {
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![native_process_command(
            "timeout",
            &["announce-and-sleep", "60"],
        )],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    composition.timeout_seconds = 3;
    composition
}

#[test]
fn timed_out_node_is_durable_and_reports_cleanup() {
    #[allow(unused_mut)]
    let mut root = repository_with_native_process_fixture();
    #[allow(unused_mut)]
    let mut state = tempdir("state");
    let composition = timed_out_composition_fixture(&root, &state);
    #[cfg(target_os = "linux")]
    let attempt = run_composition_with_test_supervisor(composition)
        .expect("timeout composition attempt with owned supervisor proof");
    #[cfg(not(target_os = "linux"))]
    let attempt = run_composition(composition).expect("timeout composition attempt");
    #[cfg(target_os = "linux")]
    {
        let receipt = attempt
            .supervisor_receipt
            .as_ref()
            .expect("real Linux timeout supervisor receipt");
        assert_eq!(
            receipt.backend,
            CompositionSupervisorBackend::LinuxSubreaper
        );
        assert_eq!(receipt.attempt_id, attempt.attempt_id);
        assert!(receipt.descendants_reaped_to_echild);
        assert!(!attempt.owned_tree_termination_unknown);
        assert_eq!(
            attempt.execution_outcome,
            CompositionExecutionOutcome::Failed
        );
        assert!(attempt.execution_evidence_complete);
    }
    #[cfg(target_os = "macos")]
    let unknown = preserve_and_assert_macos_unknown(
        &mut root,
        &mut state,
        &attempt,
        "timed_out_node_is_durable_and_reports_cleanup",
    );
    #[cfg(windows)]
    {
        let worktree = Path::new(&attempt.isolated_worktree);
        if attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
            || attempt.owned_tree_termination_unknown
        {
            preserve_unknown_fixture_owners(
                &mut root,
                &mut state,
                "timed_out_node_is_durable_and_reports_cleanup",
                &attempt.attempt_id,
                worktree,
                attempt
                    .cleanup
                    .as_ref()
                    .and_then(|cleanup| cleanup.error.as_deref()),
            );
        }
        assert_eq!(
            attempt.cleanup_disposition,
            CompositionCleanupDisposition::Retained
        );
        assert!(attempt.owned_tree_termination_unknown);
        let cleanup = attempt
            .cleanup
            .as_ref()
            .expect("record of withheld worktree removal");
        assert!(!cleanup.attempted);
        assert!(!cleanup.removed);
        assert!(
            cleanup.error.as_deref().is_some_and(|error| {
                error.starts_with("fallback_descendant_cleanup_unconfirmed:")
            }),
            "unexpected Windows process-stop evidence: {cleanup:?}"
        );
        assert_eq!(
            attempt.execution_outcome,
            CompositionExecutionOutcome::Failed
        );
        assert!(attempt.execution_evidence_complete);
        assert!(worktree.is_dir());
        assert!(worktree_is_registered(root.path(), worktree));
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let unknown = false;

    assert!(!attempt.passed);
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records.len(), 1);
    let node = &attempt.execution_records[0];
    assert!(node.spawned && node.timed_out && !node.passed);
    assert!(!node.reused);
    assert!(
        node.stdout.contains("ready before timeout"),
        "real child never announced readiness: {node:?}"
    );
    #[cfg(not(windows))]
    if !unknown {
        assert!(
            attempt
                .cleanup
                .as_ref()
                .is_some_and(|cleanup| cleanup.attempted
                    && cleanup.removed
                    && cleanup.error.is_none()),
            "cleanup not confirmed: {:?}; {}",
            attempt.cleanup,
            redacted_attempt_state(&attempt)
        );
        assert_eq!(
            attempt.cleanup_disposition,
            CompositionCleanupDisposition::Cleaned
        );
    }
    let durable: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(state.path(), &attempt.attempt_id)).expect("durable attempt"),
    )
    .expect("decode durable attempt");
    assert_eq!(durable, attempt);
    assert!(!durable.is_coherent_successful_terminal());
    #[cfg(target_os = "linux")]
    {
        assert!(!Path::new(&attempt.isolated_worktree).exists());
        assert_unsupervised_timeout_retains_unproven_cleanup();
    }
}

#[cfg(target_os = "linux")]
fn assert_unsupervised_timeout_retains_unproven_cleanup() {
    let root = repository_with_native_process_fixture();
    let state = tempdir("unowned-timeout-state");
    let attempt = run_composition(timed_out_composition_fixture(&root, &state))
        .expect("unsupervised timeout attempt");
    assert!(attempt.supervisor_receipt.is_none());
    assert!(!attempt.passed);
    assert_eq!(attempt.execution_records.len(), 1);
    assert!(attempt.execution_records[0].spawned && attempt.execution_records[0].timed_out);
    let cleanup = attempt.cleanup.as_ref().expect("cleanup was withheld");
    assert!(!cleanup.attempted && !cleanup.removed);
    assert!(
        cleanup
            .error
            .as_deref()
            .is_some_and(|reason| reason.starts_with("fallback_descendant_cleanup_unconfirmed:"))
    );
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );
    assert!(attempt.owned_tree_termination_unknown);
    let worktree = Path::new(&attempt.isolated_worktree);
    assert!(worktree.is_dir() && worktree_is_registered(root.path(), worktree));
}

#[cfg(unix)]
#[test]
fn signal_terminated_node_is_durable_and_not_reusable() {
    #[allow(unused_mut)]
    let mut root = repository_with_native_process_fixture();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    #[allow(unused_mut)]
    let mut state = tempdir("signal-state");
    let attempt = run_composition_with_test_supervisor(input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("signal", NATIVE_PROCESS_FIXTURE, &["sigint-self"])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    ))
    .expect("signal-terminated composition attempt with owned supervisor proof");
    #[cfg(target_os = "macos")]
    let unknown = preserve_and_assert_macos_unknown(
        &mut root,
        &mut state,
        &attempt,
        "signal_terminated_node_is_durable_and_not_reusable",
    );
    #[cfg(not(target_os = "macos"))]
    let unknown = false;

    assert!(!attempt.passed);
    if !unknown {
        assert_eq!(
            attempt.execution_outcome,
            CompositionExecutionOutcome::Failed
        );
        assert!(attempt.execution_evidence_complete);
        assert_eq!(
            attempt.failure.as_deref(),
            Some("command_interrupted:signal=2")
        );
    }
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records[0].termination_signal, Some(2));
    assert!(!attempt.execution_records[0].reused);
    let receipt = attempt
        .supervisor_receipt
        .as_ref()
        .expect("real isolated supervisor receipt");
    assert_eq!(receipt.attempt_id, attempt.attempt_id);
    assert_eq!(attempt.owner_pid, Some(receipt.supervisor.process_id));
    assert_eq!(receipt.owner, receipt.supervisor);
    if !unknown {
        assert!(!attempt.owned_tree_termination_unknown);
    }
    #[cfg(target_os = "linux")]
    {
        assert_eq!(
            receipt.backend,
            CompositionSupervisorBackend::LinuxSubreaper
        );
        assert!(receipt.descendants_reaped_to_echild);
    }
    match attempt.cleanup_disposition {
        CompositionCleanupDisposition::Cleaned => {
            let cleanup = attempt.cleanup.as_ref().expect("cleaned signal attempt");
            assert!(cleanup.attempted);
            assert!(cleanup.removed);
            assert!(cleanup.error.is_none());
            assert!(!Path::new(&attempt.isolated_worktree).exists());
        }
        #[cfg(target_os = "macos")]
        CompositionCleanupDisposition::Retained if unknown => {
            assert!(attempt.cleanup.is_none());
            assert!(Path::new(&attempt.isolated_worktree).is_dir());
            assert!(worktree_is_registered(
                root.path(),
                Path::new(&attempt.isolated_worktree)
            ));
        }
        #[cfg(target_os = "linux")]
        CompositionCleanupDisposition::Deferred => {
            let cleanup = attempt.cleanup.as_ref().expect("deferred signal attempt");
            assert!(!cleanup.attempted);
            assert!(!cleanup.removed);
            let error = cleanup.error.as_deref().expect("external observer error");
            assert!(
                error.starts_with("verifier_process_state_unknown:cannot inspect process ")
                    && [" working directory", " file descriptors", " open files"]
                        .iter()
                        .any(|suffix| error.ends_with(suffix)),
                "unexpected observer error: {error}"
            );
            let retained = Path::new(&attempt.isolated_worktree);
            assert!(retained.is_dir(), "deferred signal tree must remain");
            let registration = format!("worktree {}", retained.display());
            assert!(
                run(root.path(), &["worktree", "list", "--porcelain"])
                    .lines()
                    .any(|line| line == registration),
                "deferred signal worktree registration must remain"
            );
        }
        other => panic!("unexpected signal cleanup disposition: {other:?}"),
    }
    let durable: serde_json::Value = serde_json::from_slice(
        &fs::read(attempt_record_path(state.path(), &attempt.attempt_id))
            .expect("durable signal attempt"),
    )
    .expect("signal attempt JSON");
    assert_eq!(durable["schemaVersion"], 3);
    assert_eq!(durable["executionRecords"][0]["terminationSignal"], 2);
    assert_eq!(durable["passed"], false);
}

#[test]
#[cfg(not(target_os = "macos"))]
fn composition_v2_attempt_reads_but_does_not_reuse_v1_history() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("legacy-composition-state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("check", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("write current attempt");
    assert!(first.passed, "seed attempt failed: {first:?}");
    let first_path = attempt_record_path(state.path(), &first.attempt_id);
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&first_path).expect("first attempt bytes"))
            .expect("first attempt JSON");
    legacy["schemaVersion"] = serde_json::json!(1);
    fs::write(
        &first_path,
        serde_json::to_vec_pretty(&legacy).expect("legacy attempt bytes"),
    )
    .expect("retain legacy attempt as v1");

    let second = run_composition_with_pure_cache_test_supervisor(composition)
        .expect("run without legacy reuse");

    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "composition_v2_attempt_reads_but_does_not_reuse_v1_history",
    );
    assert_eq!(second.processes_spawned, 1);
    assert!(!second.execution_records[0].reused);
    let preserved: serde_json::Value =
        serde_json::from_slice(&fs::read(&first_path).expect("preserved legacy bytes"))
            .expect("preserved legacy JSON");
    assert_eq!(preserved["schemaVersion"], 1);
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn composition_attempt_reads_legacy_logical_id_filename_and_preserves_it() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("legacy-attempt-filename");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("legacy-name", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("first attempt");
    assert!(first.passed, "first attempt failed: {first:?}");
    let portable_path = attempt_record_path(state.path(), &first.attempt_id);
    let legacy_path = state.path().join(format!("{}.json", first.attempt_id));
    fs::rename(&portable_path, &legacy_path).expect("simulate historical Unix filename");

    let second = run_composition_with_pure_cache_test_supervisor(composition)
        .expect("attempt should read legacy filename");

    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "composition_attempt_reads_legacy_logical_id_filename_and_preserves_it",
    );
    assert_eq!(second.processes_spawned, 0);
    assert!(second.execution_records[0].reused);
    assert!(
        legacy_path.is_file(),
        "historical attempt bytes are retained"
    );
    assert!(attempt_record_path(state.path(), &second.attempt_id).is_file());
}

#[test]
#[cfg(not(target_os = "macos"))]
fn composition_attempt_without_schema_version_is_not_reused() {
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut state = tempdir("missing-composition-schema-state");
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("check", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("write current attempt");
    let first_path = attempt_record_path(state.path(), &first.attempt_id);
    let mut historical: serde_json::Value =
        serde_json::from_slice(&fs::read(&first_path).expect("first attempt bytes"))
            .expect("first attempt JSON");
    historical
        .as_object_mut()
        .expect("attempt object")
        .remove("schemaVersion");
    fs::write(
        &first_path,
        serde_json::to_vec_pretty(&historical).expect("historical attempt bytes"),
    )
    .expect("retain pre-version history");

    let second = run_composition_with_pure_cache_test_supervisor(composition)
        .expect("run without historical reuse");

    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut root,
        &mut state,
        "composition_attempt_without_schema_version_is_not_reused",
    );
    assert_eq!(second.processes_spawned, 1);
    assert!(!second.execution_records[0].reused);
    let preserved: serde_json::Value =
        serde_json::from_slice(&fs::read(&first_path).expect("preserved history bytes"))
            .expect("preserved history JSON");
    assert!(preserved.get("schemaVersion").is_none());
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn installed_rust_toolchain_change_with_stale_json_reexecutes_reusable_node() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let home = tempdir("rustup-home");
    let proxy_dir = home.path().join(".cargo/bin");
    fs::create_dir_all(&proxy_dir).expect("create proxy directory");
    let rustup = proxy_dir.join("rustup");
    fs::write(&rustup, "#!/bin/sh\nexit 0\n").expect("write rustup proxy");
    fs::set_permissions(&rustup, fs::Permissions::from_mode(0o755))
        .expect("make rustup proxy executable");
    symlink("rustup", proxy_dir.join("cargo")).expect("create cargo proxy");

    let toolchain_name = "stable-x86_64-unknown-linux-gnu";
    let toolchain = home.path().join(".rustup/toolchains").join(toolchain_name);
    let toolchain_bin = toolchain.join("bin");
    fs::create_dir_all(&toolchain_bin).expect("create fake toolchain");
    fs::write(toolchain_bin.join("cargo"), b"cargo-v1").expect("write cargo identity");
    fs::write(toolchain_bin.join("rustc"), b"rustc-v1").expect("write rustc identity");
    let rustlib = toolchain.join("lib/rustlib");
    fs::create_dir_all(&rustlib).expect("create rustlib metadata");
    fs::write(rustlib.join("components"), b"rustc\nrust-std\n")
        .expect("write installed components");
    fs::write(
        rustlib.join(format!("manifest-{toolchain_name}")),
        b"toolchain-v1",
    )
    .expect("write toolchain manifest");
    let rustup_home = home.path().join(".rustup");
    fs::create_dir_all(&rustup_home).expect("create rustup home");
    fs::write(
        rustup_home.join("settings.toml"),
        "default_host_tuple = \"x86_64-unknown-linux-gnu\"\ndefault_toolchain = \"stable\"\n[overrides]\n",
    )
    .expect("write rustup settings");

    let root = repository();
    let state = tempdir("rustup-state");
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![command("toolchain-change", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let unchanged_input = serde_json::to_vec(&composition).expect("serialize stable input");
    let input_path = state.path().join("composition.input");
    fs::write(&input_path, unchanged_input).expect("write stable input JSON");

    let output = Command::new(std::env::current_exe().expect("current test executable"))
        .args(["--exact", "installed_toolchain_change_child", "--nocapture"])
        .env("HOME", home.path())
        .env_remove("CARGO_HOME")
        .env_remove("RUSTUP_HOME")
        .env("COCKPIT_TOOLCHAIN_TEST_INPUT", &input_path)
        .env("COCKPIT_TOOLCHAIN_TEST_INSTALL", &toolchain)
        .output()
        .expect("run isolated child test process");
    assert!(
        output.status.success(),
        "isolated toolchain test failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
#[cfg(not(target_os = "macos"))]
fn installed_toolchain_change_child() {
    let Ok(input_path) = std::env::var("COCKPIT_TOOLCHAIN_TEST_INPUT") else {
        return;
    };
    let toolchain = PathBuf::from(
        std::env::var("COCKPIT_TOOLCHAIN_TEST_INSTALL").expect("toolchain install path"),
    );
    let composition: CompositionInput =
        serde_json::from_slice(&fs::read(&input_path).expect("read unchanged composition JSON"))
            .expect("decode composition JSON");

    let first = run_composition_with_pure_cache_test_supervisor(composition.clone())
        .expect("first toolchain attempt");
    assert!(first.passed, "first attempt: {first:?}");
    assert_eq!(first.processes_spawned, 1);
    fs::write(toolchain.join("bin/rustc"), b"rustc-v2")
        .expect("update installed rustc without changing composition JSON");

    let repository_path = composition.repository_root.clone();
    let second = run_composition_with_pure_cache_test_supervisor(composition)
        .expect("second toolchain attempt");
    let mut repository_owner = TempDir {
        path: repository_path,
        preserve_on_drop: true,
    };
    let mut state_owner = TempDir {
        path: Path::new(&input_path)
            .parent()
            .expect("input parent")
            .to_path_buf(),
        preserve_on_drop: true,
    };
    assert_reuse_execution_or_macos_observer_unknown(
        &second,
        &mut repository_owner,
        &mut state_owner,
        "installed_toolchain_change_child",
    );
    assert_eq!(second.processes_spawned, 1, "changed toolchain must rerun");
    assert!(!second.execution_records[0].reused);
    assert_ne!(
        first.identity.toolchain_digest,
        second.identity.toolchain_digest
    );
}
