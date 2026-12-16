use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) fn permit(
    ready: &mpsc::Receiver<&'static str>,
    go: [mpsc::Sender<()>; 2],
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    let arrival = || ready.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    if !matches!(
        (arrival(), arrival()),
        (Ok("WI-A"), Ok("WI-B")) | (Ok("WI-B"), Ok("WI-A"))
    ) {
        return false;
    }
    for sender in go {
        if sender.send(()).is_err() {
            return false;
        }
    }
    true
}

#[test]
fn incomplete_arrival_never_releases_either_worker() {
    let (ready_tx, ready_rx) = mpsc::channel();
    ready_tx.send("WI-A").unwrap();
    let (a, wait_a) = mpsc::channel();
    let (b, wait_b) = mpsc::channel();
    assert!(!permit(&ready_rx, [a, b], Duration::ZERO));
    assert_eq!(
        wait_a.try_recv(),
        Err(mpsc::TryRecvError::Disconnected),
        "partial arrival released the race"
    );
    assert_eq!(
        wait_b.try_recv(),
        Err(mpsc::TryRecvError::Disconnected),
        "partial arrival released the race"
    );
}

#[test]
fn both_distinct_workers_are_required_to_release() {
    for second in ["WI-A", "WI-B"] {
        let (ready_tx, ready_rx) = mpsc::channel();
        ready_tx.send("WI-A").unwrap();
        ready_tx.send(second).unwrap();
        let (a, wait_a) = mpsc::channel();
        let (b, wait_b) = mpsc::channel();
        let complete = second == "WI-B";
        assert_eq!(permit(&ready_rx, [a, b], Duration::ZERO), complete);
        assert_eq!(wait_a.try_recv().is_ok(), complete);
        assert_eq!(wait_b.try_recv().is_ok(), complete);
    }
}
