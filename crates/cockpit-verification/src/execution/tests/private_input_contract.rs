use super::*;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::os::fd::AsFd;

const INPUT: &str = "tests::private_input_contract::sealed_lane_fixture";
const ROUTE: &str = "verified ordinary fallback fixture";
const PREFIX: &str = "PRIVATE_OWNED_RECEIPT:";
const COVERAGE: &[u8] = b"complete dedicated workspace coverage fixture";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Lane {
    Main,
    Workspace,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    route: String,
    lane: Lane,
    nonce: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Terminal {
    route: String,
    lane: Lane,
    nonce: String,
    coverage: Option<Vec<u8>>,
}

#[test]
#[ignore = "private subprocess fixture; runs only through the sealed supervisor channel"]
fn sealed_lane_fixture() {
    use rustix::fs::{SealFlags, fcntl_get_seals};
    let stdin = std::io::stdin();
    let seals = fcntl_get_seals(stdin.as_fd()).expect("input is the kernel-sealed descriptor");
    assert!(
        seals.contains(SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL)
    );
    let mut input = Vec::new();
    stdin
        .take((MAX_PRIVATE_SUPERVISOR_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut input)
        .unwrap();
    assert!(input.len() <= MAX_PRIVATE_SUPERVISOR_INPUT_BYTES);
    let request: Request = serde_json::from_slice(&input).expect("one complete typed request");
    assert_eq!(request.route, ROUTE, "wrong verified route context");
    if request.nonce == "late-workspace-fixture" {
        std::thread::sleep(Duration::from_secs(4));
    }
    std::thread::sleep(Duration::from_millis(70));
    let result = Terminal {
        route: request.route,
        lane: request.lane,
        nonce: request.nonce,
        coverage: (request.lane == Lane::Workspace).then(|| COVERAGE.to_vec()),
    };
    println!("\n{PREFIX}{}", serde_json::to_string(&result).unwrap());
}

fn run(input: [Vec<u8>; 2], budget: Duration) -> (VerificationReceipt, Vec<VerificationCommand>) {
    let runtime = std::env::current_exe().unwrap();
    let commands = ["main", "workspace"]
        .into_iter()
        .zip(input)
        .map(|(id, bytes)| {
            VerificationCommand::new(
                id,
                runtime.to_str().unwrap(),
                ["--exact", INPUT, "--ignored", "--nocapture"]
                    .map(str::to_owned)
                    .to_vec(),
                VerificationReusePolicy::NeverReuse,
            )
            .with_timeout_seconds(8)
            .with_private_supervised_input(bytes)
            .unwrap()
        })
        .collect::<Vec<_>>();
    let start: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        commands.clone(),
        2,
        |_, _, _| Ok(()),
        start,
        direct_test_supervisor().with_owner_deadline(Instant::now() + budget),
    )
    .unwrap();
    (receipt, commands)
}

fn reconcile(
    receipt: &VerificationReceipt,
    commands: &[VerificationCommand],
    expected: [&Request; 2],
) -> bool {
    if !receipt.passed
        || receipt.processes_spawned != 2
        || receipt.execution_records.len() != 2
        || !receipt.receipt_candidates.is_empty()
        || expected[0].nonce == expected[1].nonce
    {
        return false;
    }
    for (command, request) in commands.iter().zip(expected) {
        let Some(record) = receipt
            .execution_records
            .iter()
            .find(|record| record.node_id == command.id)
        else {
            return false;
        };
        if !record.spawned
            || !record.passed
            || record.cleanup_uncertainty.is_some()
            || record.timed_out
            || record.exit_code != Some(0)
            || record.command_digest != command.command_digest()
            || record.stdout_truncated
        {
            return false;
        }
        let Some(output) = decode_hex_bytes(&record.stdout_hex) else {
            return false;
        };
        let Ok(output) = std::str::from_utf8(&output) else {
            return false;
        };
        let mut records = output.lines().filter_map(|line| line.strip_prefix(PREFIX));
        let Some(record) = records.next() else {
            return false;
        };
        if records.next().is_some() {
            return false;
        }
        let Ok(record) = serde_json::from_str::<Terminal>(record) else {
            return false;
        };
        let valid_coverage = if request.lane == Lane::Workspace {
            record.coverage.as_deref() == Some(COVERAGE)
        } else {
            record.coverage.is_none()
        };
        if !valid_coverage
            || record.route != request.route
            || record.nonce != request.nonce
            || record.lane != request.lane
        {
            return false;
        }
    }
    true
}

#[test]
fn private_supervisor_input_has_real_owned_two_lane_terminals_and_rejects_replay() {
    let main = Request {
        route: ROUTE.into(),
        lane: Lane::Main,
        nonce: "main-current".into(),
    };
    let workspace = Request {
        route: ROUTE.into(),
        lane: Lane::Workspace,
        nonce: "workspace-current".into(),
    };
    let selected = [&main, &workspace];
    let pair = || selected.map(|value| serde_json::to_vec(value).unwrap());
    let budget = Duration::from_secs(2);
    let (receipt, commands) = run(pair(), budget);
    assert!(reconcile(&receipt, &commands, selected), "{receipt:?}");

    let (receipt, commands) = run([pair()[0].clone(), pair()[0].clone()], budget);
    assert!(
        receipt.passed,
        "replayed content ran; the owner must reject it"
    );
    assert!(!reconcile(&receipt, &commands, selected));

    let wrong = Request {
        route: "different route".into(),
        ..workspace.clone()
    };
    let (receipt, commands) = run(
        [pair()[0].clone(), serde_json::to_vec(&wrong).unwrap()],
        budget,
    );
    assert!(!reconcile(&receipt, &commands, selected));
    assert!(!receipt.passed);

    let (receipt, commands) = run([pair()[0].clone(), b"{".to_vec()], budget);
    assert!(!reconcile(&receipt, &commands, selected));
    assert!(!receipt.passed);

    let late = Request {
        nonce: "late-workspace-fixture".into(),
        ..workspace.clone()
    };
    let (receipt, commands) = run(
        [pair()[0].clone(), serde_json::to_vec(&late).unwrap()],
        Duration::from_secs(1),
    );
    assert!(!reconcile(&receipt, &commands, [&main, &late]));
    assert!(
        receipt
            .execution_records
            .iter()
            .any(|r| r.node_id == "main" && r.passed)
    );
    assert!(
        receipt
            .execution_records
            .iter()
            .any(|r| r.node_id == "workspace" && r.timed_out)
    );

    let (receipt, commands) = run(pair(), Duration::ZERO);
    assert!(!reconcile(&receipt, &commands, selected));
    assert_eq!(receipt.processes_spawned, 0);
}
