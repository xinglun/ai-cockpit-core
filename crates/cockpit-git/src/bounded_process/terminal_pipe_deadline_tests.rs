use super::*;

#[test]
fn deadline_accepts_already_completed_streams_only_with_root_exit() {
    let (sender, receiver) = mpsc::sync_channel(4);
    assert!(!completed_at_pipe_deadline(true, false, &receiver));
    drop(sender);
    assert!(!completed_at_pipe_deadline(false, false, &receiver));
    assert!(completed_at_pipe_deadline(true, false, &receiver));
}

#[test]
fn deadline_refuses_pending_data_or_prior_failure_even_when_writers_closed() {
    let (sender, receiver) = mpsc::sync_channel(4);
    assert!(
        sender
            .send(BoundedReadMessage::Chunk(BoundedStream::Stdout, vec![1]))
            .is_ok()
    );
    drop(sender);
    assert!(!completed_at_pipe_deadline(true, false, &receiver));
    for (timed_out, overflow, read_error) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        assert!(!completed_at_pipe_deadline(
            true,
            timed_out || overflow || read_error,
            &receiver,
        ));
    }
    assert!(completed_at_pipe_deadline(true, false, &receiver));
}
