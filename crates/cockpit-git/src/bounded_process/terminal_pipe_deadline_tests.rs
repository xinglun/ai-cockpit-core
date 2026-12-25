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

#[test]
fn deadline_stream_ordering_covers_all_none_early_exact_late_pairs() {
    let deadline = Instant::now() + Duration::from_secs(1);
    let early = Some(deadline - Duration::from_nanos(1));
    let exact = Some(deadline);
    let late = Some(deadline + Duration::from_nanos(1));
    for (stdout, stdout_timely) in [(None, false), (early, true), (exact, true), (late, false)] {
        for (stderr, stderr_timely) in [(None, false), (early, true), (exact, true), (late, false)]
        {
            assert_eq!(
                streams_completed_by_deadline(stdout, stderr, deadline),
                stdout_timely && stderr_timely
            );
        }
    }
}

#[test]
fn bounded_terminal_cleanup_never_waits_on_unobserved_exit() {
    let source = include_str!("../bounded_process.rs");
    let owned = source
        .split_once("struct BoundedProcess {")
        .unwrap()
        .1
        .split_once("mod windows_job {")
        .unwrap()
        .0;
    let execution = source
        .split_once("fn bounded_process_output_inner_with_reader_spawner")
        .unwrap()
        .1
        .split_once("fn streams_completed_by_deadline")
        .unwrap()
        .0;
    let reader_failure = source
        .split_once("fn fail_bounded_reader_start(")
        .unwrap()
        .1
        .split_once("mod bounded_reader_spawn_failure_tests")
        .unwrap()
        .0;
    assert!(
        !owned.contains(".wait()"),
        "owned process cleanup may wait without terminal evidence"
    );
    assert!(
        !execution.contains(".wait()"),
        "bounded execution may wait without terminal evidence"
    );
    assert!(
        !reader_failure.contains(".wait()"),
        "reader failure may wait without terminal evidence"
    );
    assert!(
        !execution.contains("Err(error) => {\n                    process_exit_observed = true;"),
        "a wait error is not an observed exit"
    );
}

#[test]
fn bounded_reap_preserves_only_observed_root_status() {
    use std::io::{Error, ErrorKind};
    let start = Instant::now();
    let pending = poll_terminal_until(start + Duration::from_millis(20), || {
        Ok::<Option<u8>, _>(None)
    })
    .unwrap();
    assert_eq!(pending, None);
    assert!(start.elapsed() < Duration::from_secs(1));
    let mut observations = [Err(Error::from(ErrorKind::Interrupted)), Ok(Some(7))].into_iter();
    assert_eq!(
        poll_terminal_until(Instant::now() + Duration::from_millis(50), || observations
            .next()
            .unwrap())
        .unwrap(),
        Some(7)
    );
    assert_eq!(
        poll_terminal_until::<()>(Instant::now(), || Err(Error::from(ErrorKind::Other)))
            .unwrap_err()
            .kind(),
        ErrorKind::Other
    );
}
