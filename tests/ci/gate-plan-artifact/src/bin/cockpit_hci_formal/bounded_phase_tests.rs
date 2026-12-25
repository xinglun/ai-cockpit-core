#![cfg(unix)]

use super::*;
use bounded_child::ChildFailure;
use phase_report::Progress;
use std::time::{Duration, Instant};

const SCENARIO: &str = "COCKPIT_TEST_SYNTHETIC_PROOF_PHASE";

#[test]
fn synthetic_proof_phase_child() {
    use std::io::Write as _;

    match env::var(SCENARIO).as_deref() {
        Ok("wait") => std::thread::sleep(Duration::from_millis(900)),
        Ok("exit") => {
            writeln!(io::stdout(), "synthetic stdout").unwrap();
            writeln!(io::stderr(), "synthetic stderr").unwrap();
            std::process::exit(7);
        }
        Ok("descendant_pipe") => {
            let _owned_descendant = synthetic_child("wait").spawn().unwrap();
            std::process::exit(0);
        }
        Ok("flood") => {
            let mut stdout = io::stdout().lock();
            for _ in 0..130 {
                stdout.write_all(&[b'q'; 65_536]).unwrap();
            }
        }
        _ => {}
    }
}

fn synthetic_child(scenario: &str) -> Command {
    let mut child = Command::new(env::current_exe().unwrap());
    child
        .args([
            "bounded_phase_tests::synthetic_proof_phase_child",
            "--exact",
            "--nocapture",
        ])
        .env(SCENARIO, scenario);
    child
}

#[test]
fn hosted_proof_phase_timeout_reports_failure_without_waiting_for_a_late_green() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hci-governance-proof.json");
    fs::write(&path, b"{\"state\":\"passed\"}").unwrap();
    let revision = "b".repeat(40);
    let binding = json!({"schemaVersion":1,"kind":"hci_governance_proof",
        "route":"release","testedRevision":revision,"routeReceiptDigest":"sha256:test-bound-route",
        "sourceFiles":{"tests/ci/repository_gate_manifest.json":"sha256:test-bound-manifest"}
    });
    let mut progress = Progress::start(
        dir.path(),
        binding.clone(),
        Deadline::after(Duration::from_secs(4)),
    )
    .unwrap();
    let started_state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(started_state["state"], "running");
    assert_eq!(started_state["complete"], false);
    progress.native_complete("ci_hci_preceding");
    let started = Instant::now();
    let result = progress.phase("formal_proof", "stalled-formal-family", |deadline| {
        let running: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(running["state"], "running");
        assert_eq!(
            running["currentPhase"],
            json!({"phase":"formal_proof","unit":"stalled-formal-family"})
        );
        capture(
            &mut synthetic_child("wait"),
            "cockpit_verus_negative",
            deadline.limit(Duration::from_millis(55)),
        )
    });
    let error = result.expect_err("a late success is not a timely proof");
    let timeout = error.downcast_ref::<ChildFailure>().unwrap();
    assert_eq!(timeout.reason, "phase_deadline");
    assert_eq!(timeout.direct_reaped, Some(true));
    assert!(started.elapsed() < Duration::from_millis(850));
    let report: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (key, value) in binding.as_object().unwrap() {
        assert_eq!(value, &report[key]);
    }
    assert_eq!(report["state"], "failed");
    assert_eq!(report["complete"], false);
    assert_eq!(
        report["completedNativeGateIds"],
        json!(["ci_hci_preceding"])
    );
    assert_eq!(report["completedProofIds"], json!([]));
    assert_eq!(
        report["failure"],
        json!({
            "phase":"formal_proof","unit":"stalled-formal-family","operation":"cockpit_verus_negative",
            "reason":"phase_deadline","directChildReaped":true,"descendantCleanupConfirmed":false
        })
    );
}

#[test]
fn hosted_proof_phase_preserves_real_child_status_and_bounds_inherited_output() {
    let output = capture(
        &mut synthetic_child("exit"),
        "preserve exact child status",
        Deadline::after(Duration::from_secs(3)),
    )
    .unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&output.stdout).contains("synthetic stdout"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("synthetic stderr"));
    let error = capture(
        &mut synthetic_child("descendant_pipe"),
        "bound inherited stdout",
        Deadline::after(Duration::from_millis(80)),
    )
    .expect_err("an exited leader with open descendant output is not complete evidence");
    let timeout = error.downcast_ref::<ChildFailure>().unwrap();
    assert_eq!(timeout.reason, "phase_deadline");
    assert_eq!(timeout.direct_reaped, Some(true));
}

#[test]
fn hosted_proof_phase_refuses_truncated_child_evidence() {
    let error = capture(
        &mut synthetic_child("flood"),
        "excess proof output",
        Deadline::after(Duration::from_secs(4)),
    )
    .expect_err("over-budget output must not look like a complete verdict");
    let failure = error.downcast_ref::<ChildFailure>().unwrap();
    assert_eq!(failure.reason, "phase_output_limit");
    assert_eq!(failure.direct_reaped, Some(true));
}

#[test]
fn hosted_proof_phase_gate_refuses_another_manifest_id_bin_or_flags() {
    let named = named_native_gate_tests(HOSTED_PROOF_PHASE_GATE).unwrap();
    let exact = [
        "cargo",
        "test",
        "--locked",
        "--offline",
        "--manifest-path",
        STANDALONE_PHASE_MANIFEST,
        "--bin",
        "cockpit-hci-formal",
        "--",
        "--exact",
    ]
    .into_iter()
    .chain(named.iter().copied())
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let validate = |id, command: &[String]| validate_native_gate_command(id, command, named);
    assert!(validate(HOSTED_PROOF_PHASE_GATE, &exact).is_ok());
    assert!(validate("ci_hci_other", &exact).is_err());
    for (index, value) in [
        (5, "Cargo.toml"),
        (7, "cockpit-ci-revision-binding"),
        (9, "--no-run"),
        (10, "bounded_phase_tests::synthetic_proof_phase_child"),
    ] {
        let mut wrong = exact.clone();
        wrong[index] = value.into();
        assert!(validate(HOSTED_PROOF_PHASE_GATE, &wrong).is_err());
    }
    let mut extra = exact.clone();
    extra.push("--ignored".into());
    assert!(validate(HOSTED_PROOF_PHASE_GATE, &extra).is_err());
    let advisory = named_native_gate_tests(HOSTED_ACTIVE_NOTICE_GATE).unwrap();
    let mut advisory_command = exact[..10].to_vec();
    advisory_command[7] = "cockpit-ci-select-route".into();
    advisory_command.extend(advisory.iter().map(|test| (*test).to_owned()));
    assert!(
        validate_native_gate_command(HOSTED_ACTIVE_NOTICE_GATE, &advisory_command, advisory)
            .is_ok()
    );
    assert!(validate_native_gate_command(HOSTED_ACTIVE_NOTICE_GATE, &exact, named).is_err());
    assert!(
        validate_native_gate_command(HOSTED_PROOF_PHASE_GATE, &advisory_command, advisory).is_err()
    );
    assert!(
        validate_native_gate_command(HOSTED_ACTIVE_NOTICE_GATE, &advisory_command, &[]).is_err()
    );
}

#[test]
fn hosted_independent_blob_custody_rejects_late_stream() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().canonicalize().unwrap();
    fs::write(source.join("unit.rs"), b"let x = 1;").unwrap();
    let revision = "a".repeat(40);
    let progress = Progress::start(
        &source,
        json!({"testedRevision":revision,"bindingState":"pending"}),
        Deadline::after(Duration::from_secs(4)),
    )
    .unwrap();
    let start = Instant::now();
    let result = progress.phase("initial_source_binding", &revision, |deadline| {
        let receipt: Value =
            serde_json::from_slice(&fs::read(source.join("hci-governance-proof.json")).unwrap())
                .unwrap();
        assert_eq!(receipt["state"], "running");
        assert_eq!(receipt["currentPhase"]["phase"], "initial_source_binding");
        bind_blob_command(
            Command::new("sleep").arg("0.9"),
            &source,
            &revision,
            &BTreeSet::from(["unit.rs"]),
            deadline.limit(Duration::from_millis(70)),
        )
    });
    assert!(start.elapsed() < Duration::from_millis(850));
    let error = result.unwrap_err();
    let child = error.downcast_ref::<ChildFailure>().unwrap();
    assert_eq!(child.reason, "phase_deadline");
    assert_eq!(child.direct_reaped, Some(true));
    let receipt: Value =
        serde_json::from_slice(&fs::read(source.join("hci-governance-proof.json")).unwrap())
            .unwrap();
    assert_eq!(receipt["state"], "failed");
    assert_eq!(receipt["complete"], false);
    assert_eq!(receipt["bindingState"], "pending");
    assert_eq!(receipt["failure"]["phase"], "initial_source_binding");
    assert_eq!(
        receipt["failure"]["operation"],
        "bind committed source blob batch"
    );
    assert_eq!(receipt["failure"]["reason"], "phase_deadline");
}
