use super::*;

#[test]
fn deadline_accepts_already_completed_streams_only_with_root_exit() {
    let deadline = Instant::now();
    let timely = Some(deadline);
    let (sender, receiver) = mpsc::sync_channel(4);
    assert!(!completed_at_pipe_deadline(
        true,
        false,
        || panic!("live channel cannot snapshot EOF evidence"),
        deadline,
        &receiver
    ));
    drop(sender);
    assert!(!completed_at_pipe_deadline(
        false,
        false,
        || (timely, timely),
        deadline,
        &receiver
    ));
    assert!(completed_at_pipe_deadline(
        true,
        false,
        || (timely, timely),
        deadline,
        &receiver
    ));
}

#[test]
fn deadline_rejects_late_or_missing_eof_even_after_disconnect() {
    let deadline = Instant::now();
    let timely = Some(deadline);
    let late = Some(deadline + Duration::from_nanos(1));
    let (sender, receiver) = mpsc::sync_channel(4);
    drop(sender);
    for (stdout, stderr) in [
        (late, timely),
        (timely, late),
        (None, timely),
        (timely, None),
    ] {
        assert!(!completed_at_pipe_deadline(
            true,
            false,
            || (stdout, stderr),
            deadline,
            &receiver
        ));
    }
    assert!(completed_at_pipe_deadline(
        true,
        false,
        || (timely, timely),
        deadline,
        &receiver
    ));
}

#[test]
fn deadline_refuses_pending_data_or_prior_failure_even_when_writers_closed() {
    let deadline = Instant::now();
    let timely = Some(deadline);
    let (sender, receiver) = mpsc::sync_channel(4);
    assert!(
        sender
            .send(BoundedReadMessage::Chunk(BoundedStream::Stdout, vec![1]))
            .is_ok()
    );
    drop(sender);
    assert!(!completed_at_pipe_deadline(
        true,
        false,
        || (timely, timely),
        deadline,
        &receiver
    ));
    for (timed_out, overflow, read_error) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        assert!(!completed_at_pipe_deadline(
            true,
            timed_out || overflow || read_error,
            || (timely, timely),
            deadline,
            &receiver,
        ));
    }
    assert!(completed_at_pipe_deadline(
        true,
        false,
        || (timely, timely),
        deadline,
        &receiver
    ));
}
