use super::*;

fn group(id: &str, weight: usize) -> VerificationCommand {
    VerificationCommand::new(id, "true", Vec::new(), VerificationReusePolicy::NeverReuse)
        .with_resource_weight(weight)
        .with_timeout_seconds(900)
}

fn complete_fixture(state: &mut SchedulerState, command: ReservedCommand, passed: bool) {
    let timeout_seconds = command.timeout_seconds;
    state.complete(
        command,
        ExecutionOutcome {
            spawned: true,
            passed,
            exit_code: Some(if passed { 0 } else { 1 }),
            termination_signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: 1,
            timeout_seconds,
            deadline_ms: 900_000,
            cleanup_uncertain: None,
            task_output_capture: None,
        },
    );
}

#[test]
fn supervisor_full_budget_group_blocks_overtaking_without_cancelling_unrelated_work() {
    let groups = vec![
        group("a-shared", 1),
        group("b-shared", 1),
        group("c-exclusive", 3),
        group("d-shared", 1),
        group("e-shared", 1),
        group("f-shared", 1),
    ];
    let mut unordered = SchedulerState::new(groups.clone(), 3);
    let _ = unordered.take_ready().unwrap();
    let _ = unordered.take_ready().unwrap();
    assert_eq!(unordered.take_ready().unwrap().id, "d-shared");

    let mut state = SchedulerState::new(groups, 3);
    state.order_full_budget_reservations = true;
    state.ready.push_front("missing-queue-entry".into());
    let a = state.take_ready().unwrap();
    let b = state.take_ready().unwrap();
    assert_eq!([a.id.as_str(), b.id.as_str()], ["a-shared", "b-shared"]);
    assert_eq!(state.reserved_resources, 2);
    assert!(
        state.take_ready().is_none(),
        "late shared group overtook exclusive"
    );
    complete_fixture(&mut state, a, true);
    assert_eq!(state.reserved_resources, 1);
    assert!(
        state.take_ready().is_none(),
        "the other active holder must drain"
    );
    complete_fixture(&mut state, b, true);
    assert_eq!(state.reserved_resources, 0);
    let exclusive = state.take_ready().unwrap();
    assert_eq!(exclusive.id, "c-exclusive");
    assert_eq!(exclusive.timeout_seconds, 900);
    assert_eq!(state.reserved_resources, 3);
    assert!(
        state.take_ready().is_none(),
        "exclusive reservation must hold all slots"
    );
    complete_fixture(&mut state, exclusive, false);
    assert_eq!(state.reserved_resources, 0);
    let remaining = std::array::from_fn::<_, 3, _>(|_| state.take_ready().unwrap().id.clone());
    assert_eq!(remaining, ["d-shared", "e-shared", "f-shared"]);
    assert!(state.take_ready().is_none());
}
