use super::*;
use crate::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, archive_work_item_with_runtime,
    checkpoint_work_item, close_work_item_with_structured_decision_and_runtime,
    finish_work_item_with_runtime, preflight_work_item, record_verification_with_runtime,
    run_repository_verification, start_work_item_with_options,
};
use cockpit_protocol::{HumanDecision, PROTOCOL_VERSION};
use std::process::Command;
use tempfile::TempDir;

const WORK_ITEM_ID: &str = "WI-CLOSEOUT-TRANSACTION-TEST";
const CHILD_SOURCE: &str = "AI_COCKPIT_CLOSEOUT_CRASH_SOURCE";
const CHILD_DESTINATION: &str = "AI_COCKPIT_CLOSEOUT_CRASH_DESTINATION";

struct Fixture {
    source: TempDir,
    destination: TempDir,
    runtime: RuntimeContext,
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "1.0.0-closeout-recovery-test".into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"closeout-recovery-test-runtime"),
    }
}

fn observed_path_state(path: &Path) -> String {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => "directory".into(),
        Ok(metadata) if metadata.file_type().is_file() => "regular_file".into(),
        Ok(metadata) if metadata.file_type().is_symlink() => "symlink".into(),
        Ok(_) => "other".into(),
        Err(error) => format!("error({:?}, os={:?})", error.kind(), error.raw_os_error()),
    }
}

fn clone_failure_path_state(program: &str, args: &[&str], stderr: &str) -> String {
    if program != "git" || args.first() != Some(&"clone") || args.len() < 3 {
        return String::new();
    }
    let source = Path::new(args[args.len() - 2]);
    let destination = Path::new(args[args.len() - 1]);
    let destination_parent = destination.parent().unwrap_or(destination);
    let mut state = format!(
        " after clone exit: source={}, source_objects={}, destination_parent={}, destination={}, destination_objects={}",
        observed_path_state(source),
        observed_path_state(&source.join(".git/objects")),
        observed_path_state(destination_parent),
        observed_path_state(destination),
        observed_path_state(&destination.join(".git/objects")),
    );
    if let Some((_, suffix)) = stderr.rsplit_once("/.git/objects/") {
        let object = suffix
            .chars()
            .take_while(|character| character.is_ascii_hexdigit() || *character == '/')
            .collect::<String>();
        if let Some((directory, file)) = object.split_once('/')
            && directory.len() == 2
            && file.len() == 38
            && directory
                .chars()
                .all(|character| character.is_ascii_hexdigit())
            && file.chars().all(|character| character.is_ascii_hexdigit())
        {
            state.push_str(&format!(
                ", source_object={}, destination_object_parent={}, destination_object={}",
                observed_path_state(&source.join(".git/objects").join(&object)),
                observed_path_state(&destination.join(".git/objects").join(directory)),
                observed_path_state(&destination.join(".git/objects").join(&object)),
            ));
        }
    }
    state
}

fn command(root: &Path, program: &str, args: &[&str]) {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .expect("run fixture command");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let clone_path_state = if output.status.success() {
        String::new()
    } else {
        clone_failure_path_state(program, args, &stderr)
    };
    assert!(
        output.status.success(),
        "{program} {args:?} failed: {stderr}{clone_path_state}"
    );
}

fn git(root: &Path, args: &[&str]) {
    let _fixture_step = crate::windows_fixture_observation::step(15);
    command(root, "git", args);
}

fn assert_independent_fixture_clone(source: &Path, destination: &Path) {
    let head = |root: &Path| {
        let output = Command::new("git")
            .args(["rev-parse", "--verify", "HEAD^{commit}"])
            .current_dir(root)
            .output()
            .expect("read fixture HEAD");
        assert!(output.status.success(), "fixture HEAD must resolve");
        output.stdout
    };
    assert_eq!(head(source), head(destination), "clone must retain HEAD");
    assert_ne!(
        fs::canonicalize(source.join(".git")).expect("source Git directory"),
        fs::canonicalize(destination.join(".git")).expect("clone Git directory"),
        "clones must not share a Git directory"
    );
    assert!(
        !destination.join(".git/objects/info/alternates").exists(),
        "clone must not depend on source objects"
    );
    assert_eq!(
        fs::read(source.join("seed.txt")).expect("source seed"),
        fs::read(destination.join("seed.txt")).expect("clone seed"),
        "committed fixture bytes must match"
    );
    for relative in [
        format!(".ai/work-items/archive/{WORK_ITEM_ID}.contract.json"),
        format!(".ai/work-items/archive/{WORK_ITEM_ID}.archive.json"),
        format!(".ai/evidence/{WORK_ITEM_ID}.verification.json"),
    ] {
        assert_eq!(
            fs::read(source.join(&relative)).expect("source committed evidence"),
            fs::read(destination.join(&relative)).expect("clone committed evidence"),
            "fixture evidence differs: {relative}"
        );
    }
}

fn fixture() -> Fixture {
    let _fixture_step = crate::windows_fixture_observation::step(13);
    let fixture_op_70 = crate::windows_fixture_observation::step(70);
    let source = tempfile::tempdir().expect("source repository");
    drop(fixture_op_70);
    let fixture_op_71 = crate::windows_fixture_observation::step(71);
    git(source.path(), &["init", "--quiet"]);
    drop(fixture_op_71);
    let fixture_op_72 = crate::windows_fixture_observation::step(72);
    attach(source.path()).expect("attach fixture repository");
    drop(fixture_op_72);
    let fixture_op_73 = crate::windows_fixture_observation::step(73);
    git(
        source.path(),
        &["config", "user.name", "Closeout Recovery Test"],
    );
    drop(fixture_op_73);
    let fixture_op_74 = crate::windows_fixture_observation::step(74);
    git(
        source.path(),
        &[
            "config",
            "user.email",
            "closeout-recovery-test@example.invalid",
        ],
    );
    drop(fixture_op_74);
    let fixture_op_75 = crate::windows_fixture_observation::step(75);
    fs::write(source.path().join("seed.txt"), "baseline\n").expect("write seed");
    drop(fixture_op_75);
    let fixture_op_76 = crate::windows_fixture_observation::step(76);
    git(source.path(), &["add", "-A"]);
    drop(fixture_op_76);
    let fixture_op_77 = crate::windows_fixture_observation::step(77);
    git(
        source.path(),
        &["commit", "--quiet", "-m", "fixture baseline"],
    );
    drop(fixture_op_77);

    let runtime = runtime();
    let fixture_op_78 = crate::windows_fixture_observation::step(78);
    start_work_item_with_options(
        source.path(),
        WORK_ITEM_ID,
        "recover an exact verified closeout",
        "preserve closeout identity across distinct checkouts",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["closeout recovery is identity-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start source Work Item");
    drop(fixture_op_78);
    let fixture_op_79 = crate::windows_fixture_observation::step(79);
    let contract = source.path().join(format!(
        ".ai/work-items/active/{WORK_ITEM_ID}.contract.json"
    ));
    drop(fixture_op_79);
    let fixture_op_80 = crate::windows_fixture_observation::step(80);
    preflight_work_item(source.path(), &contract).expect("preflight source");
    drop(fixture_op_80);
    let fixture_op_81 = crate::windows_fixture_observation::step(81);
    checkpoint_work_item(source.path(), WORK_ITEM_ID).expect("checkpoint source");
    drop(fixture_op_81);
    let fixture_op_82 = crate::windows_fixture_observation::step(82);
    let execution = run_repository_verification(
        source.path(),
        &RepositoryVerificationRequest {
            node_id: "closeout-transaction-source-verification".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec![".ai/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: Some(WORK_ITEM_ID.into()),
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify source");
    drop(fixture_op_82);
    if let [record] = execution.receipt.execution_records.as_slice() {
        crate::windows_fixture_observation::verification_return(record.spawned, record.timed_out, record.exit_code);
    }
    let fixture_op_83 = crate::windows_fixture_observation::step(83);
    record_verification_with_runtime(
        source.path(),
        WORK_ITEM_ID,
        &serde_json::to_value(execution.receipt).expect("verification receipt"),
        &runtime,
        &execution.final_snapshot,
    )
    .expect("record source verification");
    drop(fixture_op_83);
    let fixture_op_84 = crate::windows_fixture_observation::step(84);
    finish_work_item_with_runtime(source.path(), WORK_ITEM_ID, &runtime).expect("finish source");
    drop(fixture_op_84);
    let fixture_op_85 = crate::windows_fixture_observation::step(85);
    archive_work_item_with_runtime(source.path(), WORK_ITEM_ID, &runtime).expect("archive source");
    drop(fixture_op_85);
    let fixture_op_86 = crate::windows_fixture_observation::step(86);
    git(source.path(), &["add", "-A"]);
    drop(fixture_op_86);
    let fixture_op_87 = crate::windows_fixture_observation::step(87);
    git(
        source.path(),
        &["commit", "--quiet", "-m", "archive verified Work Item"],
    );
    drop(fixture_op_87);

    let fixture_op_88 = crate::windows_fixture_observation::step(88);
    let destination = tempfile::tempdir().expect("destination parent");
    drop(fixture_op_88);
    let fixture_op_89 = crate::windows_fixture_observation::step(89);
    let destination_path = destination.path().join("clone");
    drop(fixture_op_89);
    let fixture_op_90 = crate::windows_fixture_observation::step(90);
    git(
        source.path(),
        &[
            "clone",
            "--quiet",
            "--no-local",
            "--config",
            "core.autocrlf=false",
            source.path().to_str().expect("source path"),
            destination_path.to_str().expect("destination path"),
        ],
    );
    drop(fixture_op_90);
    let fixture_op_91 = crate::windows_fixture_observation::step(91);
    assert_independent_fixture_clone(source.path(), &destination_path);
    drop(fixture_op_91);
    close_work_item_with_structured_decision_and_runtime(
        source.path(),
        WORK_ITEM_ID,
        &HumanDecision {
            decision: "approved".into(),
            actor: "test-human".into(),
            authority_source: "closeout recovery transaction test".into(),
            reason: "source closeout is verified".into(),
            evidence_refs: vec![format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")],
            policy_refs: Vec::new(),
            decided_at: "2026-10-02T00:00:00Z".into(),
            resume_condition: None,
        },
        &runtime,
    )
    .expect("close source Work Item");

    Fixture {
        source,
        destination,
        runtime,
    }
}

fn destination(fixture: &Fixture) -> PathBuf {
    fixture.destination.path().join("clone")
}

fn close_path() -> PathBuf {
    PathBuf::from(format!(".ai/decisions/{WORK_ITEM_ID}.close.json"))
}

fn missing_import_paths(fixture: &Fixture) -> Vec<String> {
    let plan = plan_cross_checkout_closeout_recovery(
        &destination(fixture),
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
    )
    .expect("read-only source plan");
    let paths = plan["files"]
        .as_array()
        .expect("plan file list")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .filter(|path| *path != close_path().to_string_lossy())
        .filter(|path| {
            !path.ends_with(&format!("{WORK_ITEM_ID}.contract.json"))
                && !path.ends_with(&format!("{WORK_ITEM_ID}.archive.json"))
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let root = destination(fixture);
    for relative in &paths {
        let path = root.join(relative);
        if path.exists() {
            fs::remove_file(path).expect("remove fixture destination copy");
        }
    }
    assert!(!paths.is_empty(), "fixture needs missing payload files");
    paths
}

fn assert_no_closeout_commit(fixture: &Fixture) {
    let root = destination(fixture);
    assert!(
        !root.join(close_path()).exists(),
        "failed or interrupted recovery must not install the close marker"
    );
    if let Ok(status) =
        work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
    {
        assert_ne!(status.lifecycle_phase, "closed");
        assert!(status.blocking, "an incomplete closeout remains blocked");
    }
}

fn injected_failure(root: &Path) -> ObserverError {
    closeout_recovery_error(root, "closeout_recovery_test_injected", "injected failure")
}

#[test]
fn failed_recovery_preserves_installed_payload_for_safe_retry() {
    let _fixture_case = crate::windows_fixture_observation::case(11);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let first = missing
        .first()
        .expect("fixture needs a missing payload")
        .clone();
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                return Err(injected_failure(&root));
            }
            Ok(())
        },
    );
    assert!(result.is_err());
    assert!(
        root.join(&first).is_file(),
        "a published path must not be unlinked after a separate identity check"
    );
    assert_no_closeout_commit(&fixture);
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .expect("same-byte retry completes preserved partial payload");
}

#[test]
fn postcommit_reporting_error_preserves_close_marker_for_read_only_recheck() {
    let _fixture_case = crate::windows_fixture_observation::case(14);
    let fixture = fixture();
    let root = destination(&fixture);
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if matches!(step, CloseoutRecoveryStep::CloseDecisionInstalled) {
                return Err(injected_failure(&root));
            }
            Ok(())
        },
    );
    let error = result.expect_err("postcommit reporting fault must surface");
    assert!(
        error
            .to_string()
            .contains("closeout_recovery_committed_reporting_error"),
        "postcommit error must acknowledge that the close decision was installed: {error}"
    );
    assert!(
        root.join(close_path()).is_file(),
        "a committed close marker must not be unlinked"
    );
    let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("read-only recheck of committed lifecycle");
    assert_eq!(status.lifecycle_phase, "closed");
}

#[test]
fn postcommit_status_read_failure_reports_commit_without_unlinking_marker() {
    let _fixture_case = crate::windows_fixture_observation::case(15);
    let fixture = fixture();
    let root = destination(&fixture);
    let contract = root.join(format!(
        ".ai/work-items/archive/{WORK_ITEM_ID}.contract.json"
    ));
    let hidden_contract = root.join(format!(
        ".ai/work-items/archive/{WORK_ITEM_ID}.contract.json.test-hidden"
    ));
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if matches!(step, CloseoutRecoveryStep::CloseDecisionInstalled) {
                fs::rename(&contract, &hidden_contract)
                    .expect("simulate postcommit status I/O failure");
            }
            Ok(())
        },
    );
    let error = result.expect_err("status must fail after Contract becomes unreadable");
    assert!(
        error
            .to_string()
            .contains("closeout_recovery_committed_projection_unavailable"),
        "status read failure must be distinguished from an uncommitted attempt: {error}"
    );
    assert!(
        root.join(close_path()).is_file(),
        "close marker is already committed"
    );
    fs::rename(hidden_contract, contract).expect("restore test fixture Contract");
    let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("read-only recheck after I/O recovers");
    assert_eq!(status.lifecycle_phase, "closed");
}

#[test]
fn closeout_projection_only_ignores_exact_local_archive_observation() {
    let _fixture_case = crate::windows_fixture_observation::case(6);
    let fixture = fixture();
    let source = work_item_status_snapshot_with_runtime(
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
    )
    .expect("read source status");
    let note = crate::status_projection::TERMINAL_ARCHIVE_RESULT_VERIFIED;
    assert!(source.diagnostics.iter().any(|line| line == note));
    let mut destination = source.clone();
    destination.diagnostics.retain(|line| line != note);
    let projection = super::cross_checkout_closeout::historical_closeout_projection;
    let same = |left, right| projection(left) == projection(right);
    assert!(same(&source, &destination));
    assert!(same(&destination, &source));
    let mut other = destination.clone();
    other.diagnostics.push(format!("{note} changed"));
    assert!(!same(&source, &other));
    let mut wrong_verification = destination.clone();
    wrong_verification.verification = "not_ready".into();
    assert!(!same(&source, &wrong_verification));
}

#[test]
fn runtime_error_before_commit_preserves_partial_files_and_retry_completes() {
    let _fixture_case = crate::windows_fixture_observation::case(21);
    let first = fixture();
    let import_paths = missing_import_paths(&first);
    let failure_points = import_paths.len() + 4;
    drop(first);

    for fail_on in 1..=failure_points {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let mut writes_seen = 0;
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                let (origin, receipt) = proof_paths(&root);
                if step == CloseoutRecoveryStep::OriginBindingInstalled {
                    assert!(origin.is_file());
                    assert!(!receipt.exists());
                    assert!(!root.join(close_path()).exists());
                }
                if step == CloseoutRecoveryStep::RecoveryReceiptInstalled {
                    assert!(origin.is_file());
                    assert!(receipt.is_file());
                    assert!(!root.join(close_path()).exists());
                }
                writes_seen += 1;
                if writes_seen == fail_on {
                    return Err(injected_failure(&root));
                }
                Ok(())
            },
        );
        assert!(result.is_err(), "injected write point {fail_on} must fail");
        assert!(
            root.join(&missing[0]).is_file(),
            "first installed payload must be preserved"
        );
        if fail_on < failure_points {
            assert_no_closeout_commit(&fixture);
            recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
            )
            .expect("same-byte retry completes precommit failure");
        } else {
            assert!(
                root.join(close_path()).is_file(),
                "postcommit reporting failure must preserve close marker"
            );
        }
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read-only lifecycle recheck");
        assert_eq!(status.lifecycle_phase, "closed");
    }
}

#[test]
fn detected_destination_addition_preserves_partial_recovery_and_user_file() {
    let _fixture_case = crate::windows_fixture_observation::case(10);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let user_path = root.join("user-race.txt");
    let mut injected = false;
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if !injected && matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                fs::write(&user_path, "concurrent user change\n")
                    .expect("simulate concurrent destination addition");
                injected = true;
            }
            Ok(())
        },
    );
    assert!(result.is_err(), "destination race must fail closed");
    assert!(user_path.exists(), "concurrent user file must be preserved");
    for relative in missing {
        assert!(
            root.join(relative).exists(),
            "published recovery evidence must remain for a safe retry"
        );
    }
    assert_no_closeout_commit(&fixture);
}

#[test]
fn preexisting_payload_deleted_before_commit_cannot_leave_close_marker() {
    let _fixture_case = crate::windows_fixture_observation::case(16);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let relative = missing
        .iter()
        .find(|path| path.ends_with(".task-report.md"))
        .expect("fixture needs a nonessential historical payload")
        .clone();
    fs::copy(fixture.source.path().join(&relative), root.join(&relative))
        .expect("seed identical preexisting payload");
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if matches!(step, CloseoutRecoveryStep::BeforeCloseDecision) {
                fs::remove_file(root.join(&relative))
                    .expect("simulate concurrent deletion of preexisting payload");
            }
            Ok(())
        },
    );
    assert!(
        result.is_err(),
        "missing planned payload must reject commit"
    );
    assert_no_closeout_commit(&fixture);
}

#[test]
fn recovered_close_is_not_projected_closed_after_only_receipt_disappears() {
    let _fixture_case = crate::windows_fixture_observation::case(17);
    let fixture = fixture();
    let root = destination(&fixture);
    let plan =
        build_closeout_recovery_plan(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
            .expect("independent-checkout source plan");
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .expect("complete genuine recovery");
    let baseline = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("baseline status");
    assert_eq!(baseline.lifecycle_phase, "closed");
    assert!(!baseline.blocking);
    fs::remove_file(root.join(format!(
        ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
    )))
    .expect("remove only the required receipt");
    for file in &plan.files {
        assert_eq!(fs::read(root.join(&file.path)).unwrap(), file.bytes);
        assert_eq!(
            fs::read(fixture.source.path().join(&file.path)).unwrap(),
            file.bytes
        );
    }
    let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("read-only status remains queryable");
    assert_eq!(
        status.lifecycle_phase, "archived",
        "sole receipt deletion must revoke closed projection"
    );
    assert!(status.blocking);
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
    let error = start_work_item_with_options(
        &root,
        "WI-OVERLAPPING-CLOSEOUT",
        "overlapping change",
        "must wait for close integrity",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect_err("incomplete archived close must not release overlapping work");
    assert!(
        error.to_string().contains(WORK_ITEM_ID),
        "must diagnose the incomplete predecessor, not an unrelated dirty tree: {error}"
    );
}

fn proof_paths(root: &Path) -> (PathBuf, PathBuf) {
    (
        root.join(format!(
            ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-origin.json"
        )),
        root.join(format!(
            ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
        )),
    )
}

#[test]
fn closeout_recovery_preflight_preserves_all_receipt_binding_checks() {
    let _fixture_case = crate::windows_fixture_observation::case(7);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let plan =
        build_closeout_recovery_plan(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
            .unwrap();
    let origin = closeout_recovery_origin(&root, &plan, &fixture.runtime)
        .unwrap()
        .unwrap();
    let binding = serde_json::json!({
        "path": origin.path, "digest": Digest::sha256_bytes(&origin.bytes),
    });
    closeout_recovery_receipt(&root, &plan, &fixture.runtime, Some(binding)).unwrap();
    let (_, receipt_path) = proof_paths(&root);
    let receipt_bytes = fs::read(&receipt_path).unwrap();
    let receipt: serde_json::Value = serde_json::from_slice(&receipt_bytes).unwrap();
    for field in [
        "schemaVersion",
        "kind",
        "workItemId",
        "sourceRepositoryId",
        "destinationRepositoryId",
        "sourceSnapshotDigest",
        "contractDigest",
        "providerFacts",
        "runtimeVersion",
        "runtimeDigest",
        "fileDigests",
        "originBinding",
        "createdAt",
        "destinationSnapshotDigest",
    ] {
        let mut invalid = receipt.clone();
        invalid[field] = if receipt[field].is_null() {
            serde_json::json!("different binding")
        } else {
            serde_json::Value::Null
        };
        assert_ne!(
            invalid[field], receipt[field],
            "{field} must actually change"
        );
        let bytes = serde_json::to_vec(&invalid).unwrap();
        fs::write(&receipt_path, &bytes).unwrap();
        for result in [
            plan_cross_checkout_closeout_recovery(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
            ),
            recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
            ),
        ] {
            let error = result.expect_err("a missing receipt binding is rejected");
            assert!(
                error
                    .to_string()
                    .contains("closeout_recovery_receipt_conflict"),
                "field {field}: {error}"
            );
        }
        assert_eq!(fs::read(&receipt_path).unwrap(), bytes);
        for relative in &missing {
            assert!(!root.join(relative).exists(), "{field}: {relative}");
        }
        assert_no_closeout_commit(&fixture);
    }
    fs::write(&receipt_path, receipt_bytes).unwrap();
    let result = recover_cross_checkout_closeout(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
    )
    .expect("the exact existing v2 binding remains valid");
    assert_eq!(result["state"], "recovered");
}

#[test]
fn closeout_recovery_preflight_rejects_invalid_sidecars_without_payload_writes() {
    let _fixture_case = crate::windows_fixture_observation::case(8);
    for origin_case in [true, false] {
        for invalid in ["malformed", "directory", "large_invalid_bytes"] {
            let fixture = fixture();
            let missing = missing_import_paths(&fixture);
            let root = destination(&fixture);
            let (origin, receipt) = proof_paths(&root);
            let path = if origin_case { origin } else { receipt };
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            match invalid {
                "malformed" => fs::write(&path, b"{malformed").unwrap(),
                "directory" => fs::create_dir(&path).unwrap(),
                "large_invalid_bytes" => {
                    let file = fs::File::create(&path).unwrap();
                    file.set_len(MAX_EXTERNAL_EVIDENCE_BYTES as u64 + 1)
                        .unwrap();
                }
                _ => unreachable!(),
            }
            for result in [
                plan_cross_checkout_closeout_recovery(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime,
                ),
                recover_cross_checkout_closeout(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime,
                ),
            ] {
                assert!(result.is_err(), "{origin_case}: {invalid}");
            }
            for relative in &missing {
                assert!(
                    !root.join(relative).exists(),
                    "{origin_case}/{invalid}: {relative}"
                );
            }
            assert_no_closeout_commit(&fixture);
            assert!(path.exists(), "the conflicting sidecar is preserved");
        }
    }
}

#[cfg(unix)]
#[test]
fn closeout_recovery_preflight_rejects_sidecar_symlinks_without_following_them() {
    for origin_case in [true, false] {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let (origin, receipt) = proof_paths(&root);
        let path = if origin_case { origin } else { receipt };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let external = tempfile::NamedTempFile::new().unwrap();
        fs::write(external.path(), b"external bytes stay unchanged").unwrap();
        std::os::unix::fs::symlink(external.path(), &path).unwrap();
        assert!(
            plan_cross_checkout_closeout_recovery(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime
            )
            .is_err()
        );
        assert!(
            recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime
            )
            .is_err()
        );
        for relative in &missing {
            assert!(!root.join(relative).exists());
        }
        assert!(
            fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read(external.path()).unwrap(),
            b"external bytes stay unchanged"
        );
        assert_no_closeout_commit(&fixture);
    }
}

#[test]
fn closeout_recovery_receipt_race_after_preflight_still_preserves_pending_evidence() {
    let _fixture_case = crate::windows_fixture_observation::case(9);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let (_, receipt) = proof_paths(&root);
    let mut injected = false;
    let bytes = b"{\"schemaVersion\":1,\"sourceSnapshotDigest\":\"different\"}";
    let error = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if !injected && matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                fs::write(&receipt, bytes).unwrap();
                injected = true;
            }
            Ok(())
        },
    )
    .expect_err("a conflict created after preflight still fails closed");
    assert!(injected, "the race must occur after a real payload install");
    assert!(
        error
            .to_string()
            .contains("closeout_recovery_receipt_conflict")
    );
    assert_eq!(fs::read(receipt).unwrap(), bytes);
    for relative in missing {
        assert!(
            root.join(relative).exists(),
            "partial evidence stays recoverable"
        );
    }
    assert_no_closeout_commit(&fixture);
}

fn assert_integrity_blocked(root: &Path, runtime: &RuntimeContext) {
    let status = work_item_status_snapshot_with_runtime(root, WORK_ITEM_ID, runtime).unwrap();
    assert_eq!(status.lifecycle_phase, "archived");
    assert!(status.blocking);
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn required_origin_and_receipt_reject_invalid_bindings_without_fallback() {
    let _fixture_case = crate::windows_fixture_observation::case(19);
    let fixture = fixture();
    let root = destination(&fixture);
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .unwrap();
    let (origin_path, receipt_path) = proof_paths(&root);
    let origin_bytes = fs::read(&origin_path).unwrap();
    let receipt_bytes = fs::read(&receipt_path).unwrap();
    let origin: serde_json::Value = serde_json::from_slice(&origin_bytes).unwrap();
    let receipt: serde_json::Value = serde_json::from_slice(&receipt_bytes).unwrap();
    assert_eq!(receipt["schemaVersion"], 2);
    for path in [&origin_path, &receipt_path] {
        fs::remove_file(path).unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
        fs::write(path, b"{malformed").unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
        fs::write(&origin_path, &origin_bytes).unwrap();
        fs::write(&receipt_path, &receipt_bytes).unwrap();
    }
    let wrong = serde_json::json!(Digest::sha256_bytes(b"different binding"));
    for (pointer, value) in [
        ("/schemaVersion", serde_json::json!(1)),
        (
            "/originBinding/path",
            serde_json::json!(".ai/decisions/other.origin.json"),
        ),
        ("/originBinding/digest", wrong.clone()),
        ("/workItemId", serde_json::json!("WI-OTHER")),
        ("/sourceRepositoryId", wrong.clone()),
        ("/destinationRepositoryId", wrong.clone()),
        ("/sourceSnapshotDigest", wrong.clone()),
        ("/contractDigest", wrong.clone()),
        ("/runtimeDigest", wrong.clone()),
        ("/runtimeVersion", serde_json::json!("different-runtime")),
        (
            "/providerFacts",
            serde_json::json!({"provider":"different"}),
        ),
        ("/fileDigests", serde_json::json!([])),
    ] {
        let mut changed = receipt.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        fs::write(&receipt_path, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
    }
    fs::write(&receipt_path, &receipt_bytes).unwrap();
    for (pointer, value) in [
        ("/schemaVersion", serde_json::json!(2)),
        (
            "/requiredRecoveryReceipt/schemaVersion",
            serde_json::json!(1),
        ),
        (
            "/requiredRecoveryReceipt/path",
            serde_json::json!(".ai/decisions/other.recovery.json"),
        ),
        (
            "/closeDecision/path",
            serde_json::json!(".ai/decisions/other.close.json"),
        ),
        ("/closeDecision/digest", wrong.clone()),
        ("/closeDecision/sizeBytes", serde_json::json!(0)),
        ("/contractDigest", wrong.clone()),
        (
            "/providerFacts",
            serde_json::json!({"provider":"different"}),
        ),
    ] {
        let mut changed = origin.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let bytes = serde_json::to_vec(&changed).unwrap();
        let mut paired = receipt.clone();
        for key in ["contractDigest", "providerFacts"] {
            paired[key] = changed[key].clone();
        }
        paired["originBinding"]["digest"] = serde_json::json!(Digest::sha256_bytes(&bytes));
        fs::write(&origin_path, bytes).unwrap();
        fs::write(&receipt_path, serde_json::to_vec(&paired).unwrap()).unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
    }
    let mut changed = origin.clone();
    changed["fileDigests"]
        .as_array_mut()
        .unwrap()
        .retain(|f| !f["path"].as_str().unwrap().ends_with(".task-report.md"));
    assert_ne!(changed["fileDigests"], origin["fileDigests"]);
    let bytes = serde_json::to_vec(&changed).unwrap();
    let mut paired = receipt.clone();
    paired["fileDigests"] = changed["fileDigests"].clone();
    paired["originBinding"]["digest"] = serde_json::json!(Digest::sha256_bytes(&bytes));
    fs::write(&origin_path, bytes).unwrap();
    fs::write(&receipt_path, serde_json::to_vec(&paired).unwrap()).unwrap();
    assert_integrity_blocked(&root, &fixture.runtime);
    fs::write(&origin_path, origin_bytes).unwrap();
    fs::write(&receipt_path, receipt_bytes).unwrap();
    assert_eq!(
        work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .unwrap()
            .lifecycle_phase,
        "closed"
    );
}

#[test]
fn required_proof_loss_before_close_preserves_partial_recovery_and_retry() {
    let _fixture_case = crate::windows_fixture_observation::case(20);
    for remove_origin in [true, false] {
        let fixture = fixture();
        let root = destination(&fixture);
        let (origin, receipt) = proof_paths(&root);
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if step == CloseoutRecoveryStep::BeforeCloseDecision {
                    fs::remove_file(if remove_origin { &origin } else { &receipt }).unwrap();
                }
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_no_closeout_commit(&fixture);
        assert!(if remove_origin {
            receipt.is_file()
        } else {
            origin.is_file()
        });
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        assert_eq!(
            work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
                .unwrap()
                .lifecycle_phase,
            "closed"
        );
    }
}

#[cfg(unix)]
#[test]
fn required_recovery_proofs_reject_symlinks() {
    let fixture = fixture();
    let root = destination(&fixture);
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .unwrap();
    let (origin, receipt) = proof_paths(&root);
    for path in [origin, receipt] {
        let bytes = fs::read(&path).unwrap();
        let external = tempfile::NamedTempFile::new().unwrap();
        fs::write(external.path(), &bytes).unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(external.path(), &path).unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
        assert!(
            recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime
            )
            .is_err()
        );
        assert!(
            fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_file(&path).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

#[test]
fn supported_retry_restores_each_required_proof_and_accepts_a_recovered_source() {
    let _fixture_case = crate::windows_fixture_observation::case(23);
    let fixture = fixture();
    let root = destination(&fixture);
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .unwrap();
    let (origin, receipt) = proof_paths(&root);
    let origin_bytes = fs::read(&origin).unwrap();
    for path in [&origin, &receipt] {
        fs::remove_file(path).unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
        let result = recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        assert_eq!(result["changedPaths"].as_array().unwrap().len(), 1);
        assert_eq!(fs::read(&origin).unwrap(), origin_bytes);
        let again = recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        assert_eq!(again["changedPaths"], serde_json::json!([]));
    }
    let receipt_bytes = fs::read(&receipt).unwrap();
    fs::write(root.join("second-hop.txt"), "new source context\n").unwrap();
    git(&root, &["add", "second-hop.txt"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Closeout Test",
            "-c",
            "user.email=closeout@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "second-hop source context",
        ],
    );
    let later = tempfile::tempdir().unwrap();
    let later_root = later.path().join("clone");
    git(
        fixture.source.path(),
        &[
            "clone",
            "--quiet",
            "--no-local",
            "--config",
            "core.autocrlf=false",
            fixture.source.path().to_str().unwrap(),
            later_root.to_str().unwrap(),
        ],
    );
    assert_independent_fixture_clone(fixture.source.path(), &later_root);
    recover_cross_checkout_closeout(&later_root, &root, WORK_ITEM_ID, &fixture.runtime).unwrap();
    assert_eq!(fs::read(&origin).unwrap(), origin_bytes);
    assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);
    assert_ne!(fs::read(proof_paths(&later_root).0).unwrap(), origin_bytes);
    assert_eq!(
        work_item_status_snapshot_with_runtime(&later_root, WORK_ITEM_ID, &fixture.runtime)
            .unwrap()
            .lifecycle_phase,
        "closed"
    );
}

#[test]
fn ordinary_close_and_existing_v1_recovery_keep_legacy_semantics_and_bytes() {
    let _fixture_case = crate::windows_fixture_observation::case(13);
    let fixture = fixture();
    assert_eq!(
        work_item_status_snapshot_with_runtime(
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime
        )
        .unwrap()
        .lifecycle_phase,
        "closed"
    );
    let root = destination(&fixture);
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .unwrap();
    let (origin, receipt) = proof_paths(&root);
    let mut legacy = read_json(&receipt).unwrap();
    legacy["schemaVersion"] = serde_json::json!(1);
    legacy.as_object_mut().unwrap().remove("originBinding");
    let bytes = serde_json::to_vec_pretty(&legacy).unwrap();
    fs::remove_file(&origin).unwrap();
    fs::write(&receipt, &bytes).unwrap();
    assert_eq!(
        work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .unwrap()
            .lifecycle_phase,
        "closed"
    );
    let result = recover_cross_checkout_closeout(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
    )
    .unwrap();
    assert_eq!(result["changedPaths"], serde_json::json!([]));
    assert!(!origin.exists());
    assert_eq!(fs::read(&receipt).unwrap(), bytes);
}

#[test]
fn recovered_close_is_not_projected_closed_after_payload_disappears() {
    let _fixture_case = crate::windows_fixture_observation::case(18);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let relative = missing
        .iter()
        .find(|path| path.ends_with(".task-report.md"))
        .expect("fixture needs historical payload")
        .clone();
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if matches!(step, CloseoutRecoveryStep::CloseDecisionInstalled) {
                fs::remove_file(root.join(&relative))
                    .expect("simulate deletion after close marker publication");
            }
            Ok(())
        },
    );
    assert!(
        result.is_err(),
        "recovery must not report success with a missing receipt-bound payload"
    );
    assert!(
        root.join(close_path()).is_file(),
        "postcommit failure must preserve marker"
    );
    let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("read-only status of incomplete recovered close");
    assert_ne!(
        status.lifecycle_phase, "closed",
        "missing receipt-bound evidence must prevent a closed projection"
    );
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
    assert!(status.unknowns.contains(&"frozen_usage_invalid".into()));
    assert!(
        crate::read_work_item_usage(&root, WORK_ITEM_ID, None).is_err(),
        "direct usage query must still reject the damaged close evidence"
    );
}

#[test]
fn tampered_recovery_receipt_cannot_omit_missing_archived_payload() {
    let _fixture_case = crate::windows_fixture_observation::case(24);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .expect("complete recovery");
    let relative = missing
        .iter()
        .find(|path| path.ends_with(".task-report.md"))
        .expect("fixture needs archived task report")
        .clone();
    let receipt_path = root.join(format!(
        ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
    ));
    let mut receipt: serde_json::Value = read_json(&receipt_path).expect("read recovery receipt");
    receipt["fileDigests"]
        .as_array_mut()
        .expect("file digests")
        .retain(|file| file["path"] != relative);
    fs::write(
        &receipt_path,
        serde_json::to_vec_pretty(&receipt).expect("serialize receipt"),
    )
    .expect("tamper fixture receipt");
    fs::remove_file(root.join(&relative)).expect("remove omitted archived payload");
    let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("read-only status after tamper");
    assert_ne!(
        status.lifecycle_phase, "closed",
        "receipt omissions cannot launder missing archived evidence"
    );
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
    assert!(status.unknowns.contains(&"frozen_usage_invalid".into()));
    assert!(
        crate::read_work_item_usage(&root, WORK_ITEM_ID, None).is_err(),
        "direct usage query must still reject the damaged close evidence"
    );
}

#[test]
fn modified_racing_target_and_other_payloads_are_never_unlinked() {
    let _fixture_case = crate::windows_fixture_observation::case(12);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let mut modified_path = None;
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if modified_path.is_none()
                && let CloseoutRecoveryStep::FileInstalled(relative) = step
            {
                fs::write(root.join(&relative), "concurrent replacement\n")
                    .expect("simulate concurrent write to installed path");
                modified_path = Some(relative);
            }
            Ok(())
        },
    );
    assert!(
        result.is_err(),
        "modified destination race must fail closed"
    );
    let modified_path = modified_path.expect("race hook ran");
    assert_eq!(
        fs::read_to_string(root.join(&modified_path)).expect("preserved concurrent bytes"),
        "concurrent replacement\n"
    );
    for relative in missing.into_iter().filter(|path| path != &modified_path) {
        assert!(
            root.join(relative).exists(),
            "other published evidence must remain untouched"
        );
    }
    assert_no_closeout_commit(&fixture);
}

#[test]
fn source_change_during_recovery_preserves_pending_destination_writes() {
    let _fixture_case = crate::windows_fixture_observation::case(22);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let source_change = fixture.source.path().join("seed.txt");
    let mut injected = false;
    let result = recover_cross_checkout_closeout_with_hook(
        &root,
        fixture.source.path(),
        WORK_ITEM_ID,
        &fixture.runtime,
        |step, _| {
            if !injected && matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                fs::write(&source_change, "concurrent source change\n")
                    .expect("simulate concurrent source change");
                injected = true;
            }
            Ok(())
        },
    );
    assert!(result.is_err(), "source snapshot change must fail closed");
    assert_eq!(
        fs::read_to_string(source_change).expect("external source change remains"),
        "concurrent source change\n"
    );
    for relative in missing {
        assert!(
            root.join(relative).exists(),
            "source drift must leave published destination files for inspection"
        );
    }
    assert_no_closeout_commit(&fixture);
}

#[test]
fn crash_child() {
    let (Some(source), Some(destination)) = (
        std::env::var_os(CHILD_SOURCE),
        std::env::var_os(CHILD_DESTINATION),
    ) else {
        return;
    };
    let source = PathBuf::from(source);
    let destination = PathBuf::from(destination);
    let runtime = runtime();
    let _ = recover_cross_checkout_closeout_with_hook(
        &destination,
        &source,
        WORK_ITEM_ID,
        &runtime,
        |step, _| {
            if matches!(step, CloseoutRecoveryStep::RecoveryReceiptInstalled) {
                std::process::abort();
            }
            Ok(())
        },
    );
}

#[test]
fn abrupt_exit_before_close_is_pending_and_retry_completes() {
    let _fixture_case = crate::windows_fixture_observation::case(5);
    let fixture = fixture();
    let missing = missing_import_paths(&fixture);
    let root = destination(&fixture);
    let output = Command::new(std::env::current_exe().expect("current test executable"))
        .args([
            "--exact",
            "lifecycle::cross_checkout_closeout_tests::crash_child",
            "--nocapture",
        ])
        .env(CHILD_SOURCE, fixture.source.path())
        .env(CHILD_DESTINATION, &root)
        .output()
        .expect("spawn simulated abrupt-exit child");
    assert!(
        !output.status.success(),
        "child must abort after writing recovery payload and before the close marker"
    );
    for relative in &missing {
        assert!(
            root.join(relative).exists(),
            "the interrupted child should leave its exact atomic payload for retry"
        );
    }
    assert!(
        root.join(format!(
            ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
        ))
        .exists(),
        "recovery intent receipt precedes the close marker"
    );
    assert_no_closeout_commit(&fixture);

    recover_cross_checkout_closeout(&root, fixture.source.path(), WORK_ITEM_ID, &fixture.runtime)
        .expect("retry completes interrupted recovery");
    let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        .expect("read completed destination lifecycle");
    assert_eq!(status.lifecycle_phase, "closed");
    assert!(!status.blocking);
}
