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
