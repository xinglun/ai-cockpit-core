use super::*;
use cockpit_verification::{CapturedOutputStream, TaskOutputCaptureRecord};
use sha2::{Digest, Sha256};
use std::fs;

#[test]
fn shared_behavior_rejects_warning_output_after_successful_cargo_tests() {
    let fixture = tempfile::tempdir().unwrap();
    let id = "shared-warning-parity-fixture";
    let (stdout, stderr) = task_output_capture_paths(fixture.path(), id);
    let normal = "running 1 test\ntest observed ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    let stream = |bytes: &[u8]| CapturedOutputStream {
        bytes_written: bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(bytes)),
        complete: true,
        failure: None,
    };
    let run = |suffix: &str, err: &str, complete: bool| {
        let output = format!("{normal}{suffix}");
        fs::write(&stdout, &output).unwrap();
        fs::write(&stderr, err).unwrap();
        let mut record = TaskOutputCaptureRecord {
            max_bytes: 4096,
            stdout: stream(output.as_bytes()),
            stderr: stream(err.as_bytes()),
            complete: true,
        };
        record.stdout.complete = complete;
        let command = ["cargo", "test", "--lib", "--", "--exact", "observed"]
            .map(str::to_owned)
            .to_vec();
        captured_result::finish(id, fixture.path(), Some(&record), 0, Some(command), true)
    };
    assert_eq!(run("", "", true).unwrap().0, 0);
    for (suffix, err) in [
        ("warning: fixture stdout diagnostic\n", ""),
        ("", "warning: fixture stderr diagnostic\n"),
        ("[diagnostic truncated]\n", ""),
    ] {
        let failure = run(suffix, err, true).unwrap_err();
        assert!(
            format!("{failure:#}").contains("quality gate rejected"),
            "{failure:#}"
        );
    }
    let incomplete = run("", "", false).unwrap_err();
    assert!(
        incomplete.to_string().contains("digest or completion"),
        "{incomplete:#}"
    );
    let mut native: cockpit_verification::VerificationExecutionRecord =
        serde_json::from_value(json!({
            "nodeId": id, "commandDigest": "not authority: test fixture", "spawned": true,
            "passed": false, "exitCode": 0, "stdout": "", "stderr": "",
            "stdoutTruncated": false, "stderrTruncated": false, "timedOut": false,
            "elapsedMs": 14
        }))
        .unwrap();
    let owned_stdout = normal.as_bytes();
    fs::write(&stdout, owned_stdout).unwrap();
    fs::write(&stderr, "").unwrap();
    native.task_output_capture = Some(TaskOutputCaptureRecord {
        max_bytes: 4096,
        stdout: stream(owned_stdout),
        stderr: stream(b""),
        complete: true,
    });
    let captured = |native: &cockpit_verification::VerificationExecutionRecord, name: &str| {
        let command = ["cargo", "test", "--lib", "--", "--exact", name]
            .map(str::to_owned)
            .to_vec();
        captured_result::observe_result(
            id,
            fixture.path(),
            std::slice::from_ref(native),
            &native.command_digest,
            900,
            Some(command),
            true,
        )
        .and_then(CheckObservation::require_pass)
    };
    let evidence = |error: anyhow::Error| {
        serde_json::to_value(error.downcast_ref::<CandidateCheckFailure>().unwrap()).unwrap()
    };
    captured(&native, "observed").unwrap();
    let suite = evidence(captured(&native, "other").unwrap_err());
    assert_eq!(suite["phase"], "suite_match_rejected");
    assert_eq!(suite["childExitCode"], 0);
    native.exit_code = Some(101);
    let child = evidence(captured(&native, "observed").unwrap_err());
    assert_eq!(child["phase"], "child_nonzero");
    assert_eq!(child["childExitCode"], 101);
    native.exit_code = None;
    native.termination_signal = Some(15);
    let signal = evidence(captured(&native, "observed").unwrap_err());
    assert_eq!(signal["phase"], "child_nonzero");
    assert!(signal["childExitCode"].is_null());
    assert_eq!(signal["childSignal"], 15);
    native.timed_out = true;
    assert_eq!(
        evidence(captured(&native, "observed").unwrap_err())["phase"],
        "supervisor_timed_out"
    );
    native.timed_out = false;
    native.exit_code = Some(0);
    native.termination_signal = None;
    fs::write(&stderr, "warning: fixture").unwrap();
    let fence = evidence(captured(&native, "observed").unwrap_err());
    assert_eq!(fence["phase"], "capture_fence_rejected");
    native.task_output_capture.as_mut().unwrap().stderr = stream(b"warning: fixture");
    let warning = evidence(captured(&native, "observed").unwrap_err());
    assert_eq!(warning["phase"], "warning_policy_rejected");
    assert_eq!(warning["timeoutSeconds"], 900);
    assert_eq!(warning["elapsedMs"], 14);
    assert_eq!(warning["captureReportedComplete"], true);
    assert!(warning.get("captureComplete").is_none());
    assert!(warning.get("diagnostic").is_none());
    assert!(!warning.to_string().contains("warning: fixture"));
}

#[test]
fn candidate_failure_adds_only_capture_bound_registered_cargo_diagnostics() {
    let manifest = cockpit_verification::gate_plan::load_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let regression = manifest
        .pre_push_regressions
        .iter()
        .find(|row| row.id == "candidate_preflight_registration_growth")
        .unwrap();
    let selector = format!(
        "{}::candidate_failure_adds_only_capture_bound_registered_cargo_diagnostics",
        module_path!()
    );
    let selector = selector.split_once("::").unwrap().1;
    assert!(regression.exact_tests.iter().any(|name| name == selector));
    let fixture = tempfile::tempdir().unwrap();
    let id = "registered-cargo-fixture";
    let (stdout, stderr) = task_output_capture_paths(fixture.path(), id);
    let registered = "running 1 test\ntest observed ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    let run = |captured: &str,
               diagnostic: &str,
               name: &str,
               complete: bool,
               authentic: bool,
               expected: &str| {
        let stream = |bytes: &[u8]| CapturedOutputStream {
            bytes_written: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
            complete,
            failure: None,
        };
        fs::write(&stdout, captured).unwrap();
        fs::write(&stderr, diagnostic).unwrap();
        let mut record: cockpit_verification::VerificationExecutionRecord =
            serde_json::from_value(serde_json::json!({
                "nodeId": if authentic { id } else { "foreign" }, "commandDigest": "fixture identity",
                "spawned": true, "passed": false, "exitCode": 101, "stdout": "", "stderr": "",
                "stdoutTruncated": false, "stderrTruncated": false, "timedOut": false,
                "elapsedMs": 14
            })).unwrap();
        record.task_output_capture = Some(TaskOutputCaptureRecord {
            max_bytes: 4096,
            stdout: stream(captured.as_bytes()),
            stderr: stream(diagnostic.as_bytes()),
            complete,
        });
        let argv = ["cargo", "test", "--lib", "--", "--exact", name].map(str::to_owned);
        let failure = captured_result::observe_result(
            id,
            fixture.path(),
            &[record],
            expected,
            900,
            Some(argv.to_vec()),
            true,
        )
        .and_then(CheckObservation::require_pass)
        .unwrap_err();
        serde_json::to_value(failure.downcast_ref::<CandidateCheckFailure>().unwrap()).unwrap()
    };
    let stderr = "     Running unittests src/lib.rs (/private/sensitive/path)\nerror: test failed, to rerun pass --lib\n";
    let value = run(
        registered,
        stderr,
        "observed",
        true,
        true,
        "fixture identity",
    );
    assert_eq!(value["phase"], "child_nonzero");
    assert_eq!(value["diagnostic"]["kind"], "registered_libtest_failure");
    assert_eq!(
        value["diagnostic"]["failedSelectors"],
        serde_json::json!(["observed"])
    );
    assert!(!value.to_string().contains("/private"));
    let compile = run(
        "",
        "error: could not compile fixture due to one previous error\n",
        "observed",
        true,
        true,
        "fixture identity",
    );
    assert_eq!(compile["diagnostic"]["kind"], "cargo_compile_failure");
    for bad in [
        run(
            registered,
            stderr,
            "foreign",
            true,
            true,
            "fixture identity",
        ),
        run(
            registered,
            stderr,
            "observed",
            false,
            true,
            "fixture identity",
        ),
        run(
            registered,
            stderr,
            "observed",
            true,
            false,
            "fixture identity",
        ),
        run(registered, stderr, "observed", true, true, "foreign digest"),
        run(
            &format!("{registered}{registered}"),
            stderr,
            "observed",
            true,
            true,
            "fixture identity",
        ),
        run(
            "test observed ... FAILED\n",
            "",
            "observed",
            true,
            true,
            "fixture identity",
        ),
    ] {
        assert!(bad.get("diagnostic").is_none(), "{bad}");
    }
}
