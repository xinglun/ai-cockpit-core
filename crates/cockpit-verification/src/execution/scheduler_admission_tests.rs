use super::*;

fn group(id: &str, weight: usize) -> VerificationCommand {
    VerificationCommand::new(id, "true", Vec::new(), VerificationReusePolicy::NeverReuse)
        .with_resource_weight(weight)
        .with_timeout_seconds(900)
}

fn complete_fixture(state: &mut SchedulerState, command: &VerificationCommand, passed: bool) {
    state.complete(
        &command.id,
        false,
        command.resource_weight,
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
            timeout_seconds: command.timeout_seconds,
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
    let a = state.take_ready().unwrap();
    let b = state.take_ready().unwrap();
    assert_eq!([a.id.as_str(), b.id.as_str()], ["a-shared", "b-shared"]);
    assert!(
        state.take_ready().is_none(),
        "late shared group overtook exclusive"
    );
    complete_fixture(&mut state, &a, true);
    assert!(
        state.take_ready().is_none(),
        "the other active holder must drain"
    );
    complete_fixture(&mut state, &b, true);
    let exclusive = state.take_ready().unwrap();
    assert_eq!(exclusive.id, "c-exclusive");
    assert_eq!(exclusive.timeout_seconds, 900);
    assert!(
        state.take_ready().is_none(),
        "exclusive reservation must hold all slots"
    );
    complete_fixture(&mut state, &exclusive, false);
    let remaining = std::array::from_fn::<_, 3, _>(|_| state.take_ready().unwrap().id);
    assert_eq!(remaining, ["d-shared", "e-shared", "f-shared"]);
    assert!(state.take_ready().is_none());
    #[cfg(target_os = "linux")]
    scheduler_observes_drain_full_occupancy_and_uncertain_cleanup_separately();
}

#[cfg(target_os = "linux")]
fn scheduler_observes_drain_full_occupancy_and_uncertain_cleanup_separately() {
    use crate::workspace_trace::scheduler_admission::{Decision, SchedulerTrace};

    let groups = vec![
        group("aa/test/shared", 1),
        group("bb/test/exclusive", 3),
        group("cc/test/later", 1),
    ];
    let mut state = SchedulerState::new(groups, 3);
    state.order_full_budget_reservations = true;
    state.admission_trace = Some(SchedulerTrace::new(3, Instant::now(), None).unwrap());

    let shared = state.take_ready_for_worker(0).unwrap();
    assert!(state.take_ready_for_worker(1).is_none());
    assert!(state.take_ready_for_worker(1).is_none());
    complete_fixture(&mut state, &shared, true);
    let exclusive = state.take_ready_for_worker(1).unwrap();
    assert_eq!(exclusive.id, "bb/test/exclusive");
    assert!(state.take_ready_for_worker(2).is_none());
    state.cleanup_uncertain = true;
    assert!(state.take_ready_for_worker(2).is_none());
    let mut empty = SchedulerState::new(Vec::new(), 3);
    empty.admission_trace = Some(SchedulerTrace::new(3, Instant::now(), None).unwrap());
    assert!(empty.take_ready_for_worker(0).is_none());
    assert_eq!(
        empty.admission_trace.take().unwrap().into_report().events[0].decision,
        Decision::NoReady
    );

    let report = state.admission_trace.take().unwrap().into_report();
    let actual = report
        .events
        .iter()
        .map(|event| {
            (
                event.decision,
                event.worker,
                event.call,
                event.reserved,
                event.available,
                event.group.as_deref(),
                event.weight,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        vec![
            (
                Decision::Admitted,
                0,
                1,
                1,
                2,
                Some("aa/test/shared"),
                Some(1)
            ),
            (
                Decision::OrderedDrain,
                1,
                1,
                1,
                2,
                Some("bb/test/exclusive"),
                Some(3)
            ),
            (
                Decision::Admitted,
                1,
                3,
                3,
                0,
                Some("bb/test/exclusive"),
                Some(3)
            ),
            (
                Decision::ResourceBlocked,
                2,
                1,
                3,
                0,
                Some("cc/test/later"),
                Some(1)
            ),
            (Decision::CleanupUncertain, 2, 2, 3, 0, None, None),
        ]
    );
    assert_eq!(report.suppressed, 1);
    assert_eq!(report.dropped, 0);
}
