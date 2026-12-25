#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use serde_json::json;

#[cfg(unix)]
#[path = "support/native_fixture.rs"]
mod native_fixture;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

#[cfg(unix)]
use std::{
    path::PathBuf,
    process::Child,
    thread,
    time::{Duration, Instant},
};

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("controlled repository");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(directory.path())
                .status()
                .expect("git config")
                .success()
        );
    }
    fs::write(directory.path().join("README.md"), "fixture baseline\n").expect("baseline README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(directory.path())
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "fixture baseline"])
            .current_dir(directory.path())
            .status()
            .expect("git commit baseline")
            .success()
    );
    directory
}

fn run(binary: &str, repo: &Path, args: &[&str]) -> Output {
    Command::new(binary)
        .args(args)
        .args(["--repo"])
        .arg(repo)
        .current_dir(repo)
        .output()
        .expect("run ai-cockpit")
}

fn run_json(binary: &str, repo: &Path, args: &[&str]) -> serde_json::Value {
    let output = run(binary, repo, args);
    assert!(
        output.status.success(),
        "args={args:?}, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("machine-readable JSON")
}

fn start_fixture(binary: &str, repo: &Path, id: &str) {
    run_json(binary, repo, &["attach"]);
    let output = run(
        binary,
        repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "prove state, option, and Runtime behavior remain aligned",
            "--goal",
            "exercise a bounded controlled-repository consistency scenario",
            "--scope",
            "README.md",
            "--out-of-scope",
            "production behavior",
            "--authority",
            "authorized",
            "--acceptance",
            "test-data option must bind only inside the temporary fixture",
            "--required-evidence",
            "verification",
        ],
    );
    assert!(
        output.status.success(),
        "start stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let contract_path = repo
        .join(".ai/work-items/active")
        .join(format!("{id}.contract.json"));
    let mut value = contract(repo, id);
    value["agentCapability"] = serde_json::json!({
        "canImplement": true,
        "canVerify": true,
        "needsHumanDecision": true,
        "blockedReason": "controlled test data requires the option-selection path"
    });
    value["executionDecision"] = serde_json::json!({
        "status": "needs_human_decision",
        "reason": "controlled test data requires the option-selection path"
    });
    fs::write(
        contract_path,
        serde_json::to_vec_pretty(&value).expect("fixture contract JSON"),
    )
    .expect("mutate fixture contract");
}

fn start_review_free_fixture(binary: &str, repo: &Path, id: &str) {
    run_json(binary, repo, &["attach"]);
    let output = run(
        binary,
        repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "prove preflight and finish admissions remain consistent",
            "--goal",
            "exercise the fresh green preflight requirement in a controlled repository",
            "--scope",
            "README.md",
            "--out-of-scope",
            "production behavior",
            "--authority",
            "authorized",
            "--acceptance",
            "finish requires a current green preflight",
            "--required-evidence",
            "verification",
        ],
    );
    assert!(
        output.status.success(),
        "start stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn record_test_data_intent_alignment(repo: &Path, id: &str) {
    let input = tempfile::NamedTempFile::new().expect("intent alignment input");
    fs::write(
        input.path(),
        serde_json::to_vec_pretty(&json!({
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["tests/collaboration_consistency.rs"]
            }
        }))
        .expect("intent alignment JSON"),
    )
    .expect("write intent alignment input");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let output = Command::new(binary)
        .args(["work-item", "controls", "--id", id, "--input"])
        .arg(input.path())
        .args(["--repo"])
        .arg(repo)
        .output()
        .expect("record test-data intent alignment");
    assert!(
        output.status.success(),
        "controls stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn contract(repo: &Path, id: &str) -> serde_json::Value {
    serde_json::from_slice(
        &fs::read(
            repo.join(".ai/work-items/active")
                .join(format!("{id}.contract.json")),
        )
        .expect("contract"),
    )
    .expect("contract JSON")
}

fn summary(repo: &Path, id: &str) -> serde_json::Value {
    serde_json::from_slice(
        &fs::read(
            repo.join(".ai/work-items/active")
                .join(format!("{id}.summary.json")),
        )
        .expect("summary"),
    )
    .expect("summary JSON")
}

fn record_test_data_decision(repo: &Path, id: &str) {
    let contract_path = repo
        .join(".ai/work-items/active")
        .join(format!("{id}.contract.json"));
    let contract = contract(repo, id);
    let summary = summary(repo, id);
    let decision = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "contract-preflight-review",
        "decision": "confirm_review",
        "workItemId": id,
        "repositoryId": cockpit_repository::repository_id(repo),
        "contractDigest": cockpit_protocol::digest_json(&contract).expect("contract digest"),
        "preflightDecisionDigest": summary["preflightDecisionDigest"].clone(),
        "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"].clone(),
        "recordedAt": "2026-09-09T00:00:00Z",
        "recordedBy": "test-data:synthetic-human",
        "reason": "test fixture selects the offered confirm_review option"
    });
    let input = tempfile::NamedTempFile::new().expect("decision input");
    fs::write(
        input.path(),
        serde_json::to_vec_pretty(&json!({
            "decisionEvidence": decision,
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["tests/collaboration_consistency.rs"]
            }
        }))
        .expect("decision input JSON"),
    )
    .expect("write decision input");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let output = Command::new(binary)
        .args(["work-item", "controls", "--id", id, "--input"])
        .arg(input.path())
        .args(["--repo"])
        .arg(repo)
        .output()
        .expect("record test-data decision");
    assert!(
        output.status.success(),
        "controls stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        repo.join(".ai/decisions")
            .join(format!("{id}.preflight-review.json"))
            .is_file(),
        "the synthetic decision must be bound inside the temporary fixture"
    );
    assert!(contract_path.is_file());
}

#[cfg(unix)]
fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.is_file() {
        assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
fn blocking_verification_command(repo: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let started = repo.join("verification.started");
    let release = repo.join("verification.release");
    let command = native_fixture::compile(
        repo,
        "verification-blocking",
        &format!(
            r#"fn main() {{
                use std::{{fs, path::Path, thread, time::Duration}};
                fs::File::create({started:?}).unwrap();
                let release = Path::new({release:?});
                while !release.is_file() {{
                    thread::sleep(Duration::from_millis(10));
                }}
            }}"#,
            started = started.to_str().expect("UTF-8 test path"),
            release = release.to_str().expect("UTF-8 test path"),
        ),
    );
    (command, started, release)
}

#[cfg(unix)]
fn spawn_interrupted_verify(
    binary: &str,
    repo: &Path,
    id: &str,
) -> (Child, tempfile::TempDir, PathBuf, PathBuf) {
    let command_dir = tempfile::tempdir().expect("verification fixture directory");
    let (command, started, release) = blocking_verification_command(command_dir.path());
    let mut verify = Command::new(binary);
    verify
        .args(["verify", "--work-item", id, "--command"])
        .arg(command)
        .args(["--repo"])
        .arg(repo);
    (
        verify.spawn().expect("spawn verification"),
        command_dir,
        started,
        release,
    )
}

fn checkpoint_with_confirmed_review(binary: &str, repo: &Path, id: &str) {
    start_fixture(binary, repo, id);

    let preflight = run_json(
        binary,
        repo,
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{id}.contract.json"),
        ],
    );
    assert_eq!(preflight["reviewState"], "needs_human_confirmation");
    let options = preflight["humanDecisionRequest"]["options"]
        .as_array()
        .expect("displayed options");
    assert!(
        options
            .iter()
            .any(|option| option["id"] == "confirm_review")
    );
    assert_eq!(
        preflight["humanDecisionRequest"]["status"],
        "needs_human_confirmation"
    );

    let before_decision = run(binary, repo, &["checkpoint", "--id", id]);
    assert!(!before_decision.status.success());
    assert!(String::from_utf8_lossy(&before_decision.stderr).contains("human confirmation"));

    record_test_data_decision(repo, id);
    let confirmed = run_json(
        binary,
        repo,
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{id}.contract.json"),
        ],
    );
    assert_eq!(confirmed["reviewState"], "human_decision_recorded");
    assert!(
        confirmed["safe_actions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "continue_to_checkpoint")
    );
    let checkpoint = run_json(binary, repo, &["checkpoint", "--id", id]);
    assert_eq!(checkpoint["state"], "checkpointed");
    let checkpointed = run_json(binary, repo, &["work-item", "status", "--id", id, "--json"]);
    assert_eq!(checkpointed["lifecyclePhase"], "checkpointed");
    assert_ne!(checkpointed["verification"], "verified");
}

#[cfg(unix)]
#[test]
fn interrupted_verification_holds_unconfirmed_owned_custody_without_redispatch() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-COLLAB-CONSISTENCY-INTERRUPTED";
    let repo = repository();
    checkpoint_with_confirmed_review(binary, repo.path(), id);
    let evidence = repo
        .path()
        .join(".ai/evidence")
        .join(format!("{id}.verification.json"));
    let (mut interrupted, _command_dir, started, release) =
        spawn_interrupted_verify(binary, repo.path(), id);
    wait_for(&started);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !summary(repo.path(), id)["processCleanup"]["entries"]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|entry| entry["state"] == "started"))
    {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for owned process start record"
        );
        thread::sleep(Duration::from_millis(10));
    }
    interrupted.kill().expect("interrupt verification process");
    let interrupted_status = interrupted.wait().expect("wait interrupted verification");
    assert!(!interrupted_status.success());
    fs::write(&release, b"release controlled child\n").expect("release fixture child");
    assert!(!evidence.exists(), "interruption must not publish a pass");

    let interrupted_projection = run_json(
        binary,
        repo.path(),
        &["work-item", "status", "--id", id, "--json"],
    );
    assert_eq!(interrupted_projection["lifecyclePhase"], "checkpointed");
    assert_ne!(
        interrupted_projection["evidenceFreshness"]["state"],
        "fresh"
    );
    let interrupted_outcome = run_json(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--json"],
    );
    assert_ne!(interrupted_outcome["state"], "verified");

    let blocked = run(
        binary,
        repo.path(),
        &["verify", "--work-item", id, "--command", "true"],
    );
    assert!(!blocked.status.success());
    let output: serde_json::Value =
        serde_json::from_slice(&blocked.stdout).unwrap_or_else(|error| {
            panic!(
                "expected structured restart hold: {error}; stderr={}",
                String::from_utf8_lossy(&blocked.stderr)
            )
        });
    assert_eq!(output["passed"], false);
    assert_eq!(output["processesSpawned"], 0);
    assert_eq!(output["executionRecords"][0]["spawned"], false);
    assert!(
        output["diagnosticSummary"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                let message = diagnostic["message"].as_str().unwrap_or_default();
                message.contains("verification_restart_held:project-command-0")
                    && message.contains("unconfirmed owned custody")
                    && message.contains("do not repeat the node")
            }),
        "{output:#}"
    );
    assert!(
        !evidence.exists(),
        "a held dispatch cannot publish verification evidence"
    );
}

#[test]
fn displayed_option_state_and_runtime_transition_stay_consistent_through_resume() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-COLLAB-CONSISTENCY";
    let repo = repository();
    checkpoint_with_confirmed_review(binary, repo.path(), id);
    let evidence = repo
        .path()
        .join(".ai/evidence")
        .join(format!("{id}.verification.json"));
    let resumed = run_json(
        binary,
        repo.path(),
        &["verify", "--work-item", id, "--command", "true"],
    );
    assert_eq!(resumed["passed"], true);
    assert!(evidence.is_file(), "resume must publish current evidence");
    let resumed_projection = run_json(
        binary,
        repo.path(),
        &["work-item", "status", "--id", id, "--json"],
    );
    assert_eq!(resumed_projection["lifecyclePhase"], "checkpointed");
    assert_eq!(resumed_projection["verification"], "verified");
    assert_eq!(resumed_projection["evidenceFreshness"]["state"], "fresh");
    assert!(
        resumed_projection["blockers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        resumed_projection["actionExplanation"]["admissionState"],
        "allowed"
    );
    assert!(
        resumed_projection["safeActions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "run_preflight")
    );
    assert!(
        !resumed_projection["safeActions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "finish")
    );
    assert!(
        !resumed_projection["humanDecisionRequired"]
            .as_bool()
            .unwrap()
    );
    assert!(
        !resumed_projection["unknowns"]
            .as_array()
            .expect("status unknowns")
            .iter()
            .any(|unknown| unknown == "preflight_decision_evidence_invalid")
    );

    let premature_finish = run(binary, repo.path(), &["finish", "--id", id]);
    assert!(
        !premature_finish.status.success(),
        "finish must remain withheld until a fresh green preflight"
    );
}

#[test]
fn finish_requires_fresh_green_preflight_after_verification() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-COLLAB-FRESH-PREFLIGHT";
    let repo = repository();
    start_review_free_fixture(binary, repo.path(), id);
    record_test_data_intent_alignment(repo.path(), id);

    let contract = format!(".ai/work-items/active/{id}.contract.json");
    run_json(binary, repo.path(), &["preflight", "--contract", &contract]);
    run_json(binary, repo.path(), &["checkpoint", "--id", id]);
    run_json(
        binary,
        repo.path(),
        &["verify", "--work-item", id, "--command", "true"],
    );

    let summary_path = repo
        .path()
        .join(".ai/work-items/active")
        .join(format!("{id}.summary.json"));
    let mut summary = summary(repo.path(), id);
    summary["preflightState"] = json!("yellow");
    fs::write(
        summary_path,
        serde_json::to_vec_pretty(&summary).expect("serialize yellow preflight fixture"),
    )
    .expect("write yellow preflight fixture");

    let verified_projection = run_json(
        binary,
        repo.path(),
        &["work-item", "status", "--id", id, "--json"],
    );
    assert_eq!(verified_projection["verification"], "verified");
    assert!(
        verified_projection["safeActions"]
            .as_array()
            .expect("safe actions after verification")
            .iter()
            .any(|action| action == "run_preflight")
    );
    assert!(
        !verified_projection["safeActions"]
            .as_array()
            .expect("safe actions after verification")
            .iter()
            .any(|action| action == "finish")
    );
    assert!(
        !run(binary, repo.path(), &["finish", "--id", id])
            .status
            .success(),
        "finish must be withheld before fresh green preflight"
    );

    let fresh_preflight = run_json(binary, repo.path(), &["preflight", "--contract", &contract]);
    assert_eq!(fresh_preflight["state"], "green", "{fresh_preflight:#}");
    let green_projection = run_json(
        binary,
        repo.path(),
        &["work-item", "status", "--id", id, "--json"],
    );
    assert!(
        green_projection["safeActions"]
            .as_array()
            .expect("safe actions after green preflight")
            .iter()
            .any(|action| action == "finish")
    );
    let finished = run_json(binary, repo.path(), &["finish", "--id", id]);
    assert_eq!(finished["outcome"]["verification"]["status"], "verified");
}
