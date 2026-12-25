use super::*;

const FIXTURE_MODE: &str = "AI_COCKPIT_STARTUP_CHANNEL_FIXTURE";
const REQUEST_SIZE: usize = 1024 * 1024;

#[test]
fn startup_channel_fixture() {
    let Some(mode) = std::env::var_os(FIXTURE_MODE) else {
        return;
    };
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        unsafe { libc::_exit(97) };
    });
    if mode == "never-read" {
        std::thread::sleep(Duration::from_millis(700));
        std::process::exit(0);
    }
    let mut request = vec![0_u8; REQUEST_SIZE];
    std::io::stdin()
        .lock()
        .read_exact(&mut request)
        .expect("fixture reads the exact transport payload");
    assert!(request.iter().all(|byte| *byte == b'x'));
    write_supervisor_start_message(Some(std::process::id()), None)
        .expect("fixture sends a real Started frame");
    std::process::exit(0);
}

fn fixture(
    mode: &str,
) -> (
    Child,
    VerificationSupervisorMessages,
    std::thread::JoinHandle<()>,
) {
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "supervisor_startup_channel_tests::startup_channel_fixture",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(FIXTURE_MODE, mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn finite test-owned startup fixture");
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let descriptor = child.stdin.as_ref().expect("fixture stdin").as_raw_fd();
        let capacity = unsafe { libc::fcntl(descriptor, libc::F_SETPIPE_SZ, 4096) };
        assert!(capacity > 0 && capacity < REQUEST_SIZE as libc::c_int);
    }
    let stderr = child.stderr.take().expect("fixture stderr");
    let (sender, receiver) = mpsc::sync_channel(4);
    let reader = std::thread::spawn(move || read_supervisor_messages(stderr, sender));
    (
        child,
        VerificationSupervisorMessages::from_channel(receiver),
        reader,
    )
}

fn finish_fixture(mut child: Child, reader: std::thread::JoinHandle<()>) {
    drop(child.stdin.take());
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if child
            .try_wait()
            .expect("observe exact fixture child")
            .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "fixture did not reap in teardown"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    while !reader.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        reader.is_finished(),
        "fixture response reader did not finish"
    );
    reader.join().expect("fixture response reader");
}

#[test]
fn unread_request_returns_request_timeout_before_fixture_ttl() {
    let (mut child, receiver, reader) = fixture("never-read");
    let request = vec![b'x'; REQUEST_SIZE];
    let started = Instant::now();
    let result = exchange_verification_supervisor_startup(
        child.stdin.as_mut(),
        &request,
        &receiver,
        Duration::from_millis(80),
    );
    let elapsed = started.elapsed();
    finish_fixture(child, reader);
    assert!(
        matches!(result, Err(VerificationSupervisorStartupError::Request(ref error))
            if error.kind() == std::io::ErrorKind::TimedOut),
        "unread request must expire as a request timeout: {result:?}",
    );
    assert!(
        elapsed < Duration::from_millis(400),
        "phase took {elapsed:?}"
    );
}

#[test]
fn request_and_started_share_one_startup_deadline() {
    use std::os::unix::net::UnixStream;

    let (mut writer, mut reader) = UnixStream::pair().expect("owned startup socket pair");
    let (sender, receiver) = mpsc::sync_channel(1);
    let messages = VerificationSupervisorMessages::from_channel(receiver);
    let request = b"request\n";
    let started = Instant::now();
    let mut write_completed_at = None;
    let result = exchange_verification_supervisor_startup_with_writer(
        |deadline| {
            supervisor_pipe::write_until(&mut writer, request, deadline)?;
            let mut observed = [0_u8; 8];
            reader.read_exact(&mut observed)?;
            assert_eq!(&observed, request, "fixture read the complete request");
            write_completed_at = Some(started.elapsed());
            sender
                .send(Ok(VerificationSupervisorMessage::Started {
                    process_id: Some(123),
                    error: None,
                }))
                .expect("queue a complete Started frame");
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        },
        &messages,
        Duration::from_millis(250),
    );
    assert!(
        write_completed_at.is_some(),
        "request write must finish before testing receive: {result:?}"
    );
    assert!(
        matches!(
            result,
            Err(VerificationSupervisorStartupError::Receive(
                mpsc::RecvTimeoutError::Timeout
            ))
        ),
        "queued Started must not get a fresh deadline after request write at {write_completed_at:?}: {result:?}",
    );
}

#[test]
fn complete_request_and_timely_started_preserve_process_identity() {
    let (mut child, receiver, reader) = fixture("immediate-start");
    let child_id = child.id();
    let request = vec![b'x'; REQUEST_SIZE];
    let result = exchange_verification_supervisor_startup(
        child.stdin.as_mut(),
        &request,
        &receiver,
        Duration::from_secs(2),
    );
    finish_fixture(child, reader);
    assert!(
        matches!(result, Ok(VerificationSupervisorMessage::Started {
            process_id: Some(pid), error: None
        }) if pid == child_id),
        "timely Started retains the real child identity: {result:?}",
    );
}

#[test]
fn unix_pipe_delivers_started_before_reporting_missing_outcome() {
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "supervisor_startup_channel_tests::startup_channel_fixture",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(FIXTURE_MODE, "immediate-start")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn finite test-owned startup fixture");
    let child_pid = child.id();
    child
        .stdin
        .take()
        .expect("fixture stdin")
        .write_all(&vec![b'x'; REQUEST_SIZE])
        .expect("send fixture request");
    assert!(child.wait().expect("reap fixture").success());
    let (messages, mut reader) =
        supervisor_message_transport(child.stderr.take().expect("fixture stderr"))
            .expect("real Unix pipe transport");
    let started = messages.recv_timeout(Duration::from_secs(1));
    assert!(
        matches!(started, Ok(Ok(VerificationSupervisorMessage::Started {
            process_id: Some(pid), error: None
        })) if pid == child_pid),
        "complete Started frame must preserve the observed PID before EOF: {started:?}"
    );
    let missing = messages.recv_timeout(Duration::from_secs(1));
    assert!(
        matches!(missing, Ok(Err(ref reason)) if reason.contains("closed before a complete outcome")),
        "missing Outcome must remain a protocol failure: {missing:?}"
    );
    join_startup_reader(&mut reader);
}

#[test]
fn missing_request_pipe_remains_a_request_error() {
    let (_sender, receiver) = mpsc::sync_channel(4);
    let receiver = VerificationSupervisorMessages::from_channel(receiver);
    let result = exchange_verification_supervisor_startup(
        None,
        b"request\n",
        &receiver,
        Duration::from_millis(80),
    );
    assert!(
        matches!(result, Err(VerificationSupervisorStartupError::Request(ref error))
            if error.kind() == std::io::ErrorKind::BrokenPipe),
        "missing stdin must not become a receive timeout: {result:?}",
    );
}
