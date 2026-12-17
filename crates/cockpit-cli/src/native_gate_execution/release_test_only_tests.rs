use super::*;
use cockpit_verification::gate_plan::{
    GatePlanInput, REGISTERED_REPOSITORY_GATE_MANIFEST, plan_gate_route,
};

const HEAD: &str = "1111111111111111111111111111111111111111";
const BASE: &str = "2222222222222222222222222222222222222222";
const TREE: &str = "3333333333333333333333333333333333333333";

#[test]
fn full_candidate_manifest_projects_nonempty_cargo_test_rows_and_explicit_special_owners() {
    let bytes = REGISTERED_REPOSITORY_GATE_MANIFEST;
    let manifest = load_manifest(bytes).unwrap();
    let route = plan_gate_route(
        &manifest,
        &GatePlanInput {
            head_revision: HEAD.into(),
            base_revision: BASE.into(),
            stage: "release".into(),
            risk: "high".into(),
            manifest_digest: Digest::sha256_bytes(bytes).to_string(),
            ..GatePlanInput::default()
        },
    )
    .unwrap();
    for lane in NativeReleaseTestLane::registered() {
        let roles = select_registered_native_cargo(lane, HEAD, TREE, BASE, bytes, &route).unwrap();
        assert!(!roles.cargo_gates.is_empty());
        assert!(
            roles
                .requires_existing_native_handler
                .iter()
                .any(|gate| gate.id == "workspace_clippy" && is_canonical_native_clippy(gate))
        );
        assert_eq!(
            roles
                .requires_existing_native_handler
                .iter()
                .any(|gate| gate.id == "workspace_package_tests"),
            lane.os() == "linux",
        );
        for stock in &roles.cargo_gates {
            assert!(manifest.gates.iter().any(|registered| {
                registered.id == stock.id
                    && registered.command == stock.argv
                    && registered
                        .native_evidence
                        .iter()
                        .any(|need| need.platform.as_os() == lane.os())
            }));
            assert!(is_registered_cargo_test(&stock.argv));
        }
    }
    let first = NativeReleaseTestLane::registered().next().unwrap();
    assert!(select_registered_native_cargo(first, BASE, TREE, BASE, bytes, &route).is_err());
    let mut shortened = route.clone();
    shortened.execution_order.pop();
    assert!(select_registered_native_cargo(first, HEAD, TREE, BASE, bytes, &shortened).is_err());
    let _ = run_local_registered_cargo_gate;
    #[cfg(target_os = "linux")]
    let _ = run_linux_owned_workspace;
}

fn terminal_fixture() -> VerificationExecutionRecord {
    VerificationExecutionRecord {
        node_id: "native_fixture".into(),
        command_digest: "synthetic".into(),
        timeout_seconds: 15,
        deadline_ms: 15000,
        spawned: true,
        passed: true,
        command_result: None,
        unmanaged_descendants_unproved: false,
        cleanup_uncertainty: None,
        exit_code: Some(0),
        termination_signal: None,
        stdout_hex: String::new(),
        stderr_hex: String::new(),
        stdout_truncated: false,
        stderr_truncated: false,
        timed_out: false,
        elapsed_ms: 1,
        task_output_capture: None,
    }
}

#[test]
fn multi_group_runner_needs_owned_terminal_and_every_actual_named_assertion() {
    let gate = RegisteredCargoGate {
        id: "native_fixture".into(),
        argv: [
            "cargo",
            "test",
            "--locked",
            "--offline",
            "--lib",
            "--",
            "--exact",
            "fixture::a",
            "fixture::b",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    };
    let correct = b"running 2 tests\ntest fixture::a ... ok\ntest fixture::b ... ok\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    let only_one = b"running 1 test\ntest fixture::a ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    let zero = b"running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    assert!(require_registered_test_output(&gate, correct, b"").is_ok());
    assert!(require_registered_test_output(&gate, only_one, b"").is_err());
    assert!(require_registered_test_output(&gate, zero, b"").is_err());
    assert!(require_registered_test_output(&gate, correct, b"warning: synthetic\n").is_err());
    assert!(
        require_registered_test_output(
            &gate,
            &[correct.as_slice(), b"warning: synthetic\n"].concat(),
            b""
        )
        .is_err()
    );
    assert!(
        require_registered_test_output(
            &gate,
            &[correct.as_slice(), correct.as_slice()].concat(),
            b""
        )
        .is_err()
    );
    let mut record = terminal_fixture();
    assert!(require_process_terminal(&record, &gate.id, "synthetic").is_ok());
    assert!(require_process_terminal(&record, &gate.id, "foreign").is_err());
    record.timed_out = true;
    assert!(require_process_terminal(&record, &gate.id, "synthetic").is_err());
    record.timed_out = false;
    record.termination_signal = Some(15);
    assert!(require_process_terminal(&record, &gate.id, "synthetic").is_err());
}

#[test]
fn native_terminal_failure_reports_bounded_bound_fields_only() {
    local_entry::assert_mac_phase_diagnostics_require_bound_direct_failure_status();
    #[cfg(windows)]
    local_entry::assert_catalog_scope();
    let gate = "native_fixture";
    let target = "aarch64-unknown-linux-gnu";
    let accepted = terminal_fixture();
    let selected = require_owned_native_terminal(
        std::slice::from_ref(&accepted),
        gate,
        "synthetic",
        target,
        975,
    )
    .unwrap();
    assert!(std::ptr::eq(selected, &accepted));

    let mut nonzero = terminal_fixture();
    nonzero.exit_code = Some(101);
    let mut timed_out = terminal_fixture();
    timed_out.timed_out = true;
    let mut cleanup = terminal_fixture();
    cleanup.cleanup_uncertainty = serde_json::from_value(serde_json::json!({
        "phase":"private-fixture-phase",
        "reason":"private-fixture-cleanup-text",
        "remainingPids":[17],
        "remainingPidsTruncated":false
    }))
    .unwrap();
    cleanup.stderr_hex = "private-fixture-stream".into();
    let mut signaled = terminal_fixture();
    signaled.termination_signal = Some(15);

    for (record, expected_conditions, exit, signal, timeout, cleanup) in [
        (nonzero, "missing_or_nonzero_exit", 101, None, false, false),
        (timed_out, "timed_out", 0, None, true, false),
        (cleanup, "cleanup_uncertain", 0, None, false, true),
        (signaled, "termination_signal", 0, Some(15), false, false),
    ] {
        assert!(
            require_owned_native_terminal(
                std::slice::from_ref(&record),
                gate,
                "synthetic",
                target,
                975,
            )
            .is_err()
        );
        let observed = native_terminal_failure(&record, gate, "synthetic", target, 975);
        assert_eq!(observed["gate"], gate);
        assert_eq!(observed["target"], target);
        assert_eq!(observed["elapsedMs"], 975);
        assert_eq!(observed["exitCode"], exit);
        assert_eq!(observed["signal"], serde_json::json!(signal));
        assert_eq!(observed["timedOut"], timeout);
        assert_eq!(observed["cleanupUncertain"], cleanup);
        assert_eq!(observed["receiptIdentityMatches"], true);
        assert_eq!(
            observed["failedConditions"],
            serde_json::json!([expected_conditions])
        );
        let serialized = observed.to_string();
        assert!(serialized.len() < 1024 && !serialized.contains("private-fixture"));
    }

    let mut unrelated = terminal_fixture();
    unrelated.exit_code = Some(101);
    unrelated.termination_signal = Some(15);
    unrelated.timed_out = true;
    for (id, digest, expected_conditions) in [
        (gate, "foreign", vec!["command_digest_mismatch"]),
        ("different_gate", "synthetic", vec!["node_id_mismatch"]),
    ] {
        assert!(
            require_owned_native_terminal(
                std::slice::from_ref(&unrelated),
                id,
                digest,
                target,
                975,
            )
            .is_err()
        );
        let foreign = native_terminal_failure(&unrelated, id, digest, target, 975);
        assert_eq!(foreign["receiptIdentityMatches"], false);
        assert_eq!(
            foreign["failedConditions"],
            serde_json::json!(expected_conditions)
        );
        for field in [
            "spawned",
            "passed",
            "exitCode",
            "signal",
            "timedOut",
            "cleanupUncertain",
            "captureComplete",
        ] {
            assert!(foreign[field].is_null(), "{field}");
        }
    }

    for invalid_gate in ["", "private-fixture\ninvalid", "☃", &"a".repeat(129)] {
        let invalid = native_terminal_failure(&unrelated, invalid_gate, "synthetic", target, 975);
        assert_eq!(invalid["gate"], "unprintable_gate_id");
        assert!(!invalid.to_string().contains("private-fixture"));
    }
    assert_eq!(native_failure_gate_label(&"a".repeat(128)), "a".repeat(128));

    let duplicate = [terminal_fixture(), terminal_fixture()];
    for records in [&[][..], duplicate.as_slice()] {
        assert!(require_owned_native_terminal(records, gate, "synthetic", target, 975).is_err());
        let count = native_terminal_count_failure(gate, target, 975, records.len());
        assert_eq!(count["gate"], gate);
        assert_eq!(count["target"], target);
        assert_eq!(count["elapsedMs"], 975);
        assert_eq!(count["recordCount"], records.len());
        assert_eq!(
            count["failedConditions"],
            serde_json::json!(["wrong_owned_record_count"])
        );
        assert!(count.get("exitCode").is_none());
        assert!(count.get("timedOut").is_none());
    }
}
