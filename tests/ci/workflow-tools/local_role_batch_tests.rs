use std::{
    num::NonZeroUsize,
    sync::{Mutex, mpsc},
    time::Duration,
};

#[test]
fn second_role_can_start_while_first_runs_and_later_role_still_runs() {
    let (send, receive) = mpsc::channel();
    let receive = Mutex::new(receive);
    let seen = Mutex::new(Vec::new());
    let results = super::run_roles(
        &["held", "failed", "remaining"],
        NonZeroUsize::new(2).unwrap(),
        |role| {
            seen.lock().unwrap().push(*role);
            match *role {
                "held" => receive
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(|_| "roles executed sequentially"),
                "failed" => {
                    send.send(()).unwrap();
                    Err("real failure is retained")
                }
                _ => Ok(()),
            }
        },
    );
    assert_eq!(results, [Ok(()), Err("real failure is retained"), Ok(())]);
    let mut completed = seen.into_inner().unwrap();
    completed.sort_unstable();
    assert_eq!(completed, ["failed", "held", "remaining"]);
}

#[test]
fn one_slot_runs_every_role_once_in_plan_order() {
    let visits = Mutex::new(Vec::new());
    let results = super::run_roles(&[3, 2, 1], NonZeroUsize::MIN, |role| {
        visits.lock().unwrap().push(*role);
        *role
    });
    assert_eq!(results, [3, 2, 1]);
    assert_eq!(visits.into_inner().unwrap(), [3, 2, 1]);
}

#[test]
fn three_core_profile_defaults_to_two_and_accepts_measured_three() {
    let count = |value| NonZeroUsize::new(value).unwrap();
    assert_eq!(
        super::capacity(count(3), count(3), None),
        Ok((count(2), count(1)))
    );
    assert_eq!(
        super::capacity(count(3), count(3), Some("3")),
        Ok((count(3), count(1)))
    );
    assert!(super::capacity(count(3), count(3), Some("4")).is_err());
    assert!(super::capacity(count(3), count(3), Some("0")).is_err());
    assert_eq!(
        super::capacity(count(1), count(3), None),
        Ok((count(1), count(1)))
    );
}

#[test]
fn next_mac_role_starts_when_one_of_two_slots_is_free() {
    let (send, receive) = mpsc::channel();
    let receive = Mutex::new(receive);
    let results = super::run_roles(
        &["libraries-docs", "harness-a", "harness-b"],
        NonZeroUsize::new(2).unwrap(),
        |role| match *role {
            "libraries-docs" => receive
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(2))
                .map_err(|_| "a free slot did not start the pending harness"),
            "harness-a" => Ok(()),
            "harness-b" => send.send(()).map_err(|_| "libraries slot returned early"),
            _ => unreachable!(),
        },
    );
    assert_eq!(results, [Ok(()), Ok(()), Ok(())]);
}
