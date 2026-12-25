#![cfg(unix)]
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/native_fixture.rs"]
mod native_fixture;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

const WORK_ITEM: &str = "WI-SYNTH";
const RUNTIME_DIGEST: &str =
    "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const REPOSITORY_ID: &str =
    "sha256:2222222222222222222222222222222222222222222222222222222222222222";
const CONTRACT_DIGEST: &str =
    "sha256:3333333333333333333333333333333333333333333333333333333333333333";
const SNAPSHOT_DIGEST: &str =
    "sha256:4444444444444444444444444444444444444444444444444444444444444444";

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn invoke_artifact(arguments: &[&str], envs: &[(&str, &Path)]) -> Output {
    let mut command = Command::new(crate::stable_fixture_cli::path());
    command.arg("__hosted-runtime-artifacts").args(arguments);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn write_status(path: &Path, verified: bool) {
    let mut status = json!({
        "workItemId": WORK_ITEM,
        "repositoryId": REPOSITORY_ID,
        "sourceDigests": {
            "contract": CONTRACT_DIGEST,
            "repositorySnapshot": SNAPSHOT_DIGEST
        },
        "safeActions": [],
        "blockers": []
    });
    if verified {
        status["verification"] = json!("verified");
        status["evidenceFreshness"] = json!({"state":"fresh"});
    }
    fs::write(path, serde_json::to_vec(&status).unwrap()).unwrap();
}

#[test]
fn synthetic_receipt_sync_archive_seal_and_report_use_bound_artifacts() {
    let scratch = tempfile::tempdir().unwrap();
    let workspace = scratch.path().join("workspace");
    let execution = scratch.path().join("execution");
    for root in [&workspace, &execution] {
        fs::create_dir_all(root.join(".ai/evidence")).unwrap();
    }
    let runtime_status = scratch.path().join("runtime-status.json");
    let runtime = native_fixture::compile(
        scratch.path(),
        "synthetic runtime",
        r#"
    use std::{env, fs, io::{self, Write}, process};
    fn main() {
        if env::args().skip(1).take(2).collect::<Vec<_>>() == ["work-item", "status"] {
            let bytes = fs::read(env::var_os("SYNC_STATUS_JSON").unwrap()).unwrap();
            io::stdout().write_all(&bytes).unwrap();
        } else {
            process::exit(97);
        }
    }
    "#,
    );

    let receipt = json!({
        "workItemId": WORK_ITEM,
        "passed": true,
        "runtimeDigest": RUNTIME_DIGEST,
        "runtimeVersion": "ai-cockpit synthetic",
        "repositoryId": REPOSITORY_ID,
        "nodesPlanned": 1,
        "nodesExecuted": 1,
        "nodesReused": 0,
        "results": [{"nodeId":"synthetic-node","passed":true}],
        "planReceipt": {
            "workItemId": WORK_ITEM,
            "repositoryId": REPOSITORY_ID,
            "repositorySnapshotDigest": SNAPSHOT_DIGEST,
            "stage": "task",
            "executedNodes": ["synthetic-node"],
            "reusedNodes": [],
            "coverageManifest": {"nodeIds":["synthetic-node"]}
        }
    });
    let formal = json!({
        "workItemId": WORK_ITEM,
        "passed": true,
        "runtimeDigest": RUNTIME_DIGEST,
        "runtimeVersion": "ai-cockpit synthetic",
        "repositoryId": REPOSITORY_ID,
        "contractDigest": CONTRACT_DIGEST,
        "repositorySnapshotDigest": SNAPSHOT_DIGEST,
        "receipt": receipt
    });
    let formal_bytes = serde_json::to_vec_pretty(&formal).unwrap();
    let formal_path = execution.join(format!(".ai/evidence/{WORK_ITEM}.verification.json"));
    fs::write(&formal_path, &formal_bytes).unwrap();
    let verified_status = scratch.path().join("verified-status.json");
    let source_status = scratch.path().join("source-status.json");
    write_status(&verified_status, true);
    write_status(&source_status, false);
    write_status(&runtime_status, true);

    let workspace_status = scratch.path().join("workspace-status.json");
    let workspace_status_error = scratch.path().join("workspace-status.stderr");
    let archive = scratch.path().join("hosted-runtime-verification.json");
    let sync = invoke_artifact(
        &[
            "sync",
            runtime.to_str().unwrap(),
            workspace.to_str().unwrap(),
            execution.to_str().unwrap(),
            formal_path.to_str().unwrap(),
            verified_status.to_str().unwrap(),
            source_status.to_str().unwrap(),
            WORK_ITEM,
            RUNTIME_DIGEST,
            workspace_status.to_str().unwrap(),
            workspace_status_error.to_str().unwrap(),
        ],
        &[("SYNC_STATUS_JSON", &runtime_status)],
    );
    assert_eq!(sync.status.code(), Some(0), "{sync:?}");
    assert_eq!(
        fs::read(workspace.join(format!(".ai/evidence/{WORK_ITEM}.verification.json"))).unwrap(),
        formal_bytes
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&workspace_status).unwrap()).unwrap()["verification"],
        "verified"
    );

    let archived = invoke_artifact(
        &[
            "archive",
            formal_path.to_str().unwrap(),
            archive.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(archived.status.code(), Some(0), "{archived:?}");
    assert_eq!(fs::read(&archive).unwrap(), formal_bytes);

    let mut output = receipt.as_object().unwrap().clone();
    output.insert("plannedNodes".into(), json!(["synthetic-node"]));
    let output_bytes = serde_json::to_vec(&Value::Object(output)).unwrap();
    let output_path = scratch.path().join("hosted-runtime-execution.json");
    fs::write(&output_path, &output_bytes).unwrap();
    let seal = invoke_artifact(
        &[
            "seal",
            output_path.to_str().unwrap(),
            archive.to_str().unwrap(),
            "0123456789abcdef0123456789abcdef01234567",
            "null",
        ],
        &[("GITHUB_ACTIONS", Path::new("false"))],
    );
    assert_eq!(seal.status.code(), Some(0), "{seal:?}");
    let sealed: Value = serde_json::from_slice(&seal.stdout).unwrap();
    assert_eq!(sealed["schemaVersion"], 1);
    assert_eq!(sealed["source"], "runtime_stdout");
    assert_eq!(sealed["file"], "hosted-runtime-execution.json");
    assert_eq!(sealed["sha256"], digest(&output_bytes));
    assert!(sealed["providerContext"].is_null());
    assert_eq!(sealed["cargoContext"], Value::Null);
    assert!(
        sealed["environmentDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );

    let sealed_text = String::from_utf8(seal.stdout).unwrap();
    let report_path = scratch.path().join("hosted-runtime-orchestration.json");
    let report = invoke_artifact(
        &[
            "report",
            report_path.to_str().unwrap(),
            archive.to_str().unwrap(),
            WORK_ITEM,
            RUNTIME_DIGEST,
            execution.to_str().unwrap(),
            "passed",
            "passed",
            "",
            r#"["run_preflight"]"#,
            r#"["run_verification"]"#,
            sealed_text.trim(),
        ],
        &[],
    );
    assert_eq!(report.status.code(), Some(0), "{report:?}");
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(report["workItemId"], WORK_ITEM);
    assert_eq!(report["formalReceiptDigest"], digest(&formal_bytes));
    assert_eq!(report["executionRepository"], execution.to_str().unwrap());
    assert_eq!(report["preflightState"], "passed");
    assert_eq!(report["verificationState"], "passed");
    assert!(report["failureReason"].is_null());
    assert_eq!(report["initialActions"], json!(["run_preflight"]));
    assert_eq!(report["refreshedActions"], json!(["run_verification"]));
    assert_eq!(report["executionOutput"]["sha256"], digest(&output_bytes));

    let failed_report_path = scratch
        .path()
        .join("hosted-runtime-failed-orchestration.json");
    let failed_report = invoke_artifact(
        &[
            "report",
            failed_report_path.to_str().unwrap(),
            archive.to_str().unwrap(),
            WORK_ITEM,
            RUNTIME_DIGEST,
            execution.to_str().unwrap(),
            "failed",
            "failed",
            "preflight_failed",
            r#"["run_preflight"]"#,
            "[]",
            "null",
        ],
        &[],
    );
    assert_eq!(failed_report.status.code(), Some(0), "{failed_report:?}");
    let failed_report: Value =
        serde_json::from_slice(&fs::read(failed_report_path).unwrap()).unwrap();
    assert_eq!(failed_report["preflightState"], "failed");
    assert_eq!(failed_report["verificationState"], "failed");
    assert_eq!(failed_report["failureReason"], "preflight_failed");
}

fn git(repository: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

struct HostedRunnerFixture {
    _scratch: TempDir,
    root: PathBuf,
    repository: PathBuf,
    contract: PathBuf,
    status_counter: PathBuf,
    runtime: PathBuf,
    artifacts: PathBuf,
    runner_temp: PathBuf,
    call_log: PathBuf,
    caller: PathBuf,
    mode: String,
    expected_timeout: Option<String>,
}

impl HostedRunnerFixture {
    fn new(mode: &str) -> Self {
        Self::with_timeout(mode, json!(900), "modify_source")
    }

    fn with_timeout(mode: &str, max_timeout_seconds: Value, operation: &str) -> Self {
        Self::with_timeout_selection(
            mode,
            max_timeout_seconds,
            operation,
            Some(operation),
            "normal",
        )
    }

    fn with_timeout_selection(
        mode: &str,
        max_timeout_seconds: Value,
        policy_operation: &str,
        explicit_operation: Option<&str>,
        risk: &str,
    ) -> Self {
        let expected_timeout = max_timeout_seconds
            .as_u64()
            .map(|seconds| seconds.to_string());
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let repository = root.join("synthetic repository");
        fs::create_dir_all(repository.join(".ai/work-items/active")).unwrap();
        fs::create_dir_all(repository.join(".ai/evidence")).unwrap();
        fs::write(repository.join("README.md"), "synthetic hosted source\n").unwrap();
        fs::write(repository.join(".ai/evidence/.keep"), "\n").unwrap();
        let contract = repository.join(format!(".ai/work-items/active/{WORK_ITEM}.contract.json"));
        fs::write(
            &contract,
            serde_json::to_vec(&json!({
                "workItemId": WORK_ITEM,
                "verification": ["synthetic check"],
                "operation": explicit_operation,
                "risk": risk,
                "governanceProfile": {
                    "taskAuthorization": {
                        "agentActor": "agent:fixture",
                        "authoritySource": "fixture:explicit-owner"
                    }
                },
                "governancePolicy": {
                    "rules": [{
                        "operation": policy_operation,
                        "verificationRequirement": {
                            "maxTimeoutSeconds": max_timeout_seconds
                        }
                    }]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        git(&repository, &["init", "-q", "--template="]);
        git(
            &repository,
            &["config", "user.name", "Synthetic Hosted Runtime"],
        );
        git(
            &repository,
            &["config", "user.email", "hosted-runtime@example.invalid"],
        );
        git(&repository, &["add", "README.md", ".ai"]);
        git(&repository, &["commit", "-qm", "synthetic hosted source"]);

        let status_counter = root.join("status-count");
        let runtime = native_fixture::compile_with_json(
            &root,
            "synthetic-runtime",
            include_str!("support/hosted_runtime_fixture.rs"),
        );

        let caller = root.join("task-caller.json");
        fs::write(
            &caller,
            serde_json::to_vec(&json!({
                "schemaVersion": 1,
                "actor": "agent:fixture",
                "authoritySource": "fixture:explicit-owner",
                "assurance": "self_declared"
            }))
            .unwrap(),
        )
        .unwrap();

        let bin_directory = root.join("bin");
        fs::create_dir_all(&bin_directory).unwrap();
        let cargo = native_fixture::compile(&bin_directory, "cargo", "fn main() {}");
        fs::set_permissions(cargo, fs::Permissions::from_mode(0o700)).unwrap();

        let artifacts = root.join("artifacts");
        let runner_temp = root.join("runner temp");
        fs::create_dir_all(&runner_temp).unwrap();
        Self {
            _scratch: scratch,
            root: root.clone(),
            repository,
            contract,
            status_counter,
            runtime,
            artifacts,
            runner_temp,
            call_log: root.join("runtime-calls.jsonl"),
            caller,
            mode: mode.to_owned(),
            expected_timeout,
        }
    }

    fn invoke(&self, include_caller: bool, defer_cleanup: bool) -> Output {
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            env::var("PATH").unwrap_or_default()
        );
        let mut command = Command::new(crate::stable_fixture_cli::path());
        command
            .arg("__hosted-runtime-verification")
            .arg(&self.runtime)
            .arg(&self.repository)
            .arg(&self.contract)
            .arg(&self.artifacts)
            .env("AI_COCKPIT_NATIVE_BIN", crate::stable_fixture_cli::path())
            .env("FAKE_STATUS_COUNT", &self.status_counter)
            .env("FAKE_CALL_LOG", &self.call_log)
            .env("FAKE_MODE", &self.mode)
            .env(
                "FAKE_EXPECTED_TIMEOUT",
                self.expected_timeout.as_deref().unwrap_or_default(),
            )
            .env("EXPECTED_TASK_CALLER", &self.caller)
            .env("RUNNER_TEMP", &self.runner_temp)
            .env("PATH", path)
            .env("GITHUB_ACTIONS", "false")
            .env(
                "AI_COCKPIT_DEFER_WORKTREE_CLEANUP",
                if defer_cleanup { "true" } else { "false" },
            );
        if include_caller {
            command.arg("--task-caller").arg(&self.caller);
        }
        command.output().unwrap()
    }

    fn calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(&self.call_log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn report(&self) -> Value {
        serde_json::from_slice(
            &fs::read(self.artifacts.join("hosted-runtime-orchestration.json")).unwrap(),
        )
        .unwrap()
    }

    fn cleanup(&self) -> Value {
        serde_json::from_slice(
            &fs::read(self.artifacts.join("hosted-runtime-worktree-cleanup.json")).unwrap(),
        )
        .unwrap()
    }
}

fn option_value<'a>(arguments: &'a [String], option: &str) -> Option<&'a str> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == option)
        .map(|pair| pair[1].as_str())
}

#[test]
fn synthetic_hosted_runner_syncs_and_archives_a_regular_passed_receipt() {
    let fixture = HostedRunnerFixture::new("success");
    let runner = fixture.invoke(true, false);
    assert_eq!(runner.status.code(), Some(0), "{runner:?}");
    assert_eq!(
        fs::read(fixture.artifacts.join("hosted-runtime-prechecks.log")).unwrap(),
        b""
    );

    let formal_bytes = fs::read(
        fixture
            .repository
            .join(format!(".ai/evidence/{WORK_ITEM}.verification.json")),
    )
    .unwrap();
    assert_eq!(
        fs::read(fixture.artifacts.join("hosted-runtime-verification.json")).unwrap(),
        formal_bytes
    );
    let status_workspace: Value = serde_json::from_slice(
        &fs::read(
            fixture
                .artifacts
                .join("hosted-runtime-status-workspace.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(status_workspace["verification"], "verified");
    let orchestration = fixture.report();
    assert_eq!(orchestration["workItemId"], WORK_ITEM);
    assert_eq!(orchestration["formalReceiptDigest"], digest(&formal_bytes));
    assert_eq!(orchestration["verificationState"], "passed");
    assert_eq!(orchestration["preflightState"], "passed");
    assert!(orchestration["failureReason"].is_null());
    assert_eq!(orchestration["executionOutput"]["source"], "runtime_stdout");

    let calls = fixture.calls();
    let preflight = calls
        .iter()
        .find(|args| args.first().is_some_and(|arg| arg == "preflight"))
        .unwrap();
    let verify = calls
        .iter()
        .find(|args| args.first().is_some_and(|arg| arg == "verify"))
        .unwrap();
    assert_eq!(
        option_value(preflight, "--task-caller"),
        fixture.caller.to_str()
    );
    assert_eq!(
        option_value(verify, "--task-caller"),
        fixture.caller.to_str()
    );
    assert_eq!(option_value(verify, "--timeout-seconds"), Some("900"));
    assert_eq!(option_value(verify, "--workers"), Some("1"));
    assert!(
        calls
            .iter()
            .filter(|args| args.first().is_some_and(|arg| arg == "work-item"))
            .all(|args| !args.iter().any(|argument| argument == "--task-caller"))
    );

    let cleanup = fixture.cleanup();
    assert_eq!(cleanup["state"], "removed");
    assert_eq!(fs::read_dir(&fixture.runner_temp).unwrap().count(), 0);
    assert_eq!(
        git(&fixture.repository, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        1
    );

    let prior_call_count = calls.len();
    let reused = fixture.invoke(true, false);
    assert_eq!(reused.status.code(), Some(0), "{reused:?}");
    let reused_calls = fixture.calls();
    assert!(!reused_calls[prior_call_count..].iter().any(|args| {
        args.first()
            .is_some_and(|arg| arg == "preflight" || arg == "verify")
    }));
    assert_eq!(
        fs::read(fixture.artifacts.join("hosted-runtime-verification.json")).unwrap(),
        formal_bytes
    );
    let reused_report = fixture.report();
    assert_eq!(reused_report["verificationState"], "reused");
    assert_eq!(
        reused_report["preflightState"],
        "not_required_existing_fresh_receipt"
    );
    assert_eq!(fixture.cleanup()["state"], "not_needed_fresh_receipt");
}

#[test]
fn synthetic_hosted_runner_preserves_step_exit_report_and_cleanup() {
    for (mode, expected_exit, expected_step, expected_reason, verification_state) in [
        (
            "preflight-failure",
            23,
            "preflight",
            "preflight_failed",
            "not_started",
        ),
        (
            "verify-failure",
            37,
            "verify",
            "verification_failed",
            "failed",
        ),
    ] {
        let fixture = HostedRunnerFixture::new(mode);
        let runner = fixture.invoke(true, false);
        assert_eq!(
            runner.status.code(),
            Some(expected_exit),
            "{mode}: {runner:?}"
        );
        let report = fixture.report();
        assert_eq!(report["failureReason"], expected_reason);
        assert_eq!(report["verificationState"], verification_state);
        assert_eq!(
            report["preflightState"],
            if expected_step == "preflight" {
                "failed"
            } else {
                "passed"
            }
        );
        assert!(
            fs::read(fixture.artifacts.join("hosted-runtime-verification.json"))
                .unwrap()
                .is_empty()
        );
        assert_eq!(fixture.cleanup()["state"], "removed");
        let commands = fixture.calls();
        assert!(
            commands
                .iter()
                .any(|args| args.first().is_some_and(|arg| arg == expected_step))
        );
        if expected_step == "preflight" {
            assert!(
                !commands
                    .iter()
                    .any(|args| args.first().is_some_and(|arg| arg == "verify"))
            );
        } else {
            let preflight_position = commands
                .iter()
                .position(|args| args.first().is_some_and(|arg| arg == "preflight"))
                .unwrap();
            let verify_position = commands
                .iter()
                .position(|args| args.first().is_some_and(|arg| arg == "verify"))
                .unwrap();
            assert!(preflight_position < verify_position);
        }
        assert_eq!(
            git(&fixture.repository, &["worktree", "list", "--porcelain"])
                .lines()
                .filter(|line| line.starts_with("worktree "))
                .count(),
            1
        );
    }
}

#[test]
fn synthetic_hosted_runner_requires_explicit_caller_for_task_authorized_verification() {
    let fixture = HostedRunnerFixture::new("success");
    let runner = fixture.invoke(false, false);
    assert_eq!(runner.status.code(), Some(1), "{runner:?}");
    let report = fixture.report();
    assert_eq!(report["verificationState"], "invalidated");
    assert_eq!(report["failureReason"], "task_caller_required");
    assert_eq!(fixture.cleanup()["state"], "not_needed_fresh_receipt");
    assert!(!fixture.calls().iter().any(|args| {
        args.first()
            .is_some_and(|arg| arg == "preflight" || arg == "verify")
    }));
}

#[test]
fn synthetic_hosted_runner_rejects_caller_identity_mismatch() {
    let fixture = HostedRunnerFixture::new("caller-mismatch");
    fs::write(
        &fixture.caller,
        serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "actor": "agent:other",
            "authoritySource": "fixture:explicit-owner",
            "assurance": "self_declared"
        }))
        .unwrap(),
    )
    .unwrap();

    let runner = fixture.invoke(true, false);
    assert_eq!(runner.status.code(), Some(1), "{runner:?}");
    assert_eq!(fixture.report()["failureReason"], "preflight_failed");
    assert_eq!(fixture.report()["preflightState"], "failed");
    assert_eq!(fixture.cleanup()["state"], "removed");
    assert!(
        !fixture
            .calls()
            .iter()
            .any(|args| { args.first().is_some_and(|arg| arg == "verify") })
    );
}

#[test]
fn synthetic_hosted_runner_applies_timeout_policy_only_when_configured() {
    let bounded = HostedRunnerFixture::with_timeout("success", json!(73), "modify_source");
    let runner = bounded.invoke(true, false);
    assert_eq!(runner.status.code(), Some(0), "{runner:?}");
    let verify = bounded
        .calls()
        .into_iter()
        .find(|args| args.first().is_some_and(|arg| arg == "verify"))
        .unwrap();
    assert_eq!(option_value(&verify, "--timeout-seconds"), Some("73"));

    let unbounded =
        HostedRunnerFixture::with_timeout("timeout-unrelated", Value::Null, "read_only");
    let runner = unbounded.invoke(true, false);
    assert_eq!(runner.status.code(), Some(0), "{runner:?}");
    let verify = unbounded
        .calls()
        .into_iter()
        .find(|args| args.first().is_some_and(|arg| arg == "verify"))
        .unwrap();
    assert_eq!(option_value(&verify, "--timeout-seconds"), None);
}

#[test]
fn hosted_timeout_uses_the_same_explicit_and_legacy_risk_operation() {
    for (risk, explicit, policy) in [
        ("normal", None, "modify_source"),
        ("HIGH", None, "modify_source"),
        ("DeStRuCtIvE action", None, "production_destructive"),
        ("DeStRuCtIvE action", Some("release"), "release"),
    ] {
        let fixture = HostedRunnerFixture::with_timeout_selection(
            "success",
            json!(73),
            policy,
            explicit,
            risk,
        );
        let output = fixture.invoke(true, false);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{risk} {explicit:?}: {output:?}"
        );
        let verify = fixture
            .calls()
            .into_iter()
            .find(|args| args.first().is_some_and(|arg| arg == "verify"))
            .unwrap();
        assert_eq!(option_value(&verify, "--timeout-seconds"), Some("73"));
    }
}

#[test]
fn synthetic_hosted_runner_rejects_invalid_timeout_policy_before_verification() {
    for timeout in [json!(0), json!(-1), json!(1.5), json!("900"), json!(true)] {
        let fixture =
            HostedRunnerFixture::with_timeout("success", timeout.clone(), "modify_source");
        let runner = fixture.invoke(true, false);
        assert_eq!(runner.status.code(), Some(1), "{timeout}: {runner:?}");
        assert_eq!(
            fixture.report()["failureReason"],
            "verification_timeout_request_invalid",
            "{timeout}"
        );
        assert_eq!(fixture.cleanup()["state"], "removed", "{timeout}");
        assert!(
            !fixture
                .calls()
                .iter()
                .any(|args| { args.first().is_some_and(|arg| arg == "verify") })
        );
    }
}

#[test]
fn synthetic_hosted_runner_defers_worktree_for_receipt_consumer() {
    let fixture = HostedRunnerFixture::new("success");
    let runner = fixture.invoke(true, true);
    assert_eq!(runner.status.code(), Some(0), "{runner:?}");
    let cleanup = fixture.cleanup();
    assert_eq!(cleanup["state"], "deferred_for_consumer");
    let isolated = PathBuf::from(cleanup["isolatedRepository"].as_str().unwrap());
    assert!(isolated.is_dir());
    assert_eq!(
        git(&fixture.repository, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        2
    );
}

#[test]
fn hosted_verification_respects_prepared_hold_in_every_observed_checkout() {
    for (mode, expected_status, expected_preflight) in [
        ("prepared-held-source", 1, 0),
        ("prepared-held-isolated", 2, 0),
        ("prepared-held-after", 3, 1),
    ] {
        let fixture = HostedRunnerFixture::new(mode);
        let before = git(&fixture.repository, &["worktree", "list", "--porcelain"]);
        let output = fixture.invoke(true, false);
        let calls = fixture.calls();
        let count = |action: &str| {
            calls
                .iter()
                .filter(|args| args.first().is_some_and(|a| a == action))
                .count()
        };
        assert_eq!(count("preflight"), expected_preflight, "{mode}: {calls:?}");
        assert_eq!(count("verify"), 0, "{mode}: {calls:?}");
        assert_eq!(
            fs::read_to_string(&fixture.status_counter).unwrap(),
            expected_status.to_string(),
            "{mode}"
        );
        assert!(!output.status.success(), "{mode}: unexpected success");
        assert_eq!(
            fixture.report()["failureReason"],
            "prepared_start_retry_held"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("resolve"), "{mode}: {stderr}");
        assert_eq!(
            git(&fixture.repository, &["worktree", "list", "--porcelain"]),
            before,
            "{mode}: worktree leaked"
        );
    }
}

#[test]
fn hosted_verification_refuses_incomplete_status_in_every_observed_checkout() {
    for (mode, expected_status, expected_preflight) in [
        ("incomplete-status-source", 1, 0),
        ("incomplete-status-isolated", 2, 0),
        ("incomplete-status-after", 3, 1),
    ] {
        let fixture = HostedRunnerFixture::new(mode);
        let before = git(&fixture.repository, &["worktree", "list", "--porcelain"]);
        let output = fixture.invoke(true, false);
        let calls = fixture.calls();
        let count = |action: &str| {
            calls
                .iter()
                .filter(|args| args.first().is_some_and(|a| a == action))
                .count()
        };
        assert_eq!(count("preflight"), expected_preflight, "{mode}: {calls:?}");
        assert_eq!(count("verify"), 0, "{mode}: {calls:?}");
        assert_eq!(
            fs::read_to_string(&fixture.status_counter).unwrap(),
            expected_status.to_string(),
            "{mode}"
        );
        assert!(!output.status.success(), "{mode}: unexpected success");
        assert_eq!(
            git(&fixture.repository, &["worktree", "list", "--porcelain"]),
            before,
            "{mode}: worktree leaked"
        );
    }
}
