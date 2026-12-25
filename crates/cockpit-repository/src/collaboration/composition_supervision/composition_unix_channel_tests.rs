use super::*;
use std::os::unix::net::UnixStream;

fn pipe() -> (UnixStream, CompositionOutputPipe<UnixStream>) {
    let (writer, reader) = UnixStream::pair().expect("private owned socket pair");
    let reader = cockpit_verification::supervisor_pipe::FrameReader::new(
        reader,
        MAX_COMPOSITION_READY_BYTES * 2,
        MAX_COMPOSITION_READY_BYTES,
    )
    .expect("nonblocking frame reader");
    (
        writer,
        CompositionOutputPipe(std::cell::RefCell::new(reader)),
    )
}

#[test]
fn unterminated_oversized_frame_fails_without_waiting_for_eof() {
    let (mut writer, reader) = pipe();
    let start = Instant::now();
    let deadline = start + Duration::from_millis(100);
    let producer = std::thread::spawn(move || {
        let produced = cockpit_verification::supervisor_pipe::write_until(
            &mut writer,
            &vec![b'x'; MAX_COMPOSITION_READY_BYTES + 1],
            deadline,
        );
        (writer, produced)
    });
    let result = read_composition_message_until::<serde_json::Value>(
        &reader,
        deadline,
        MAX_COMPOSITION_READY_BYTES,
    );
    let (_held_writer, produced) = producer.join().expect("bounded oversize producer");
    assert!(
        produced.is_ok(),
        "fault bytes did not complete: {produced:?}"
    );
    assert!(
        result
            .as_ref()
            .is_err_and(|error| error.contains("byte limit")),
        "actual frame result: {result:?}"
    );
    assert!(start.elapsed() < Duration::from_millis(400));
}

#[test]
fn real_pipe_terminal_requires_natural_eof() {
    let (mut writer, reader) = pipe();
    writer
        .write_all(b"{\"original\":true}\n")
        .expect("complete terminal");
    let result = read_terminal_composition_message::<serde_json::Value>(
        &reader,
        Instant::now() + Duration::from_millis(35),
        MAX_COMPOSITION_READY_BYTES,
    );
    assert!(
        result.is_err(),
        "a held writer cannot certify terminal completion"
    );
}

#[test]
fn real_pipe_terminal_then_eof_keeps_exact_json() {
    let (mut writer, reader) = pipe();
    writer
        .write_all(b"{\"original\":true}\n")
        .expect("complete terminal");
    drop(writer);
    let result = read_terminal_composition_message::<serde_json::Value>(
        &reader,
        Instant::now() + Duration::from_secs(1),
        MAX_COMPOSITION_READY_BYTES,
    )
    .expect("natural terminal EOF");
    assert_eq!(result, serde_json::json!({"original":true}));
}

#[test]
fn partial_eof_and_invalid_utf8_are_not_diagnostics_or_empty_success() {
    for bytes in [&b"{\"partial\":"[..], &b"\xff\n"[..]] {
        let (mut writer, reader) = pipe();
        writer.write_all(bytes).expect("bounded fault bytes");
        drop(writer);
        let result = read_composition_message_until::<serde_json::Value>(
            &reader,
            Instant::now() + Duration::from_secs(1),
            MAX_COMPOSITION_READY_BYTES,
        );
        assert!(result.is_err(), "invalid frame was promoted");
    }
}

#[test]
fn unread_request_expires_in_the_shared_writer_without_a_reader_thread() {
    let (mut writer, _nonreading_peer) = UnixStream::pair().expect("private pair");
    let started = Instant::now();
    let result = cockpit_verification::supervisor_pipe::write_until(
        &mut writer,
        &vec![b'x'; 1024 * 1024],
        started + Duration::from_millis(35),
    );
    assert!(result.is_err_and(|error| error.kind() == io::ErrorKind::TimedOut));
    assert!(started.elapsed() < Duration::from_millis(250));
}

const FIXTURE_MODE: &str = "AI_COCKPIT_COMPOSITION_CHANNEL_OWNED_FIXTURE";
#[test]
fn owned_child_fixture() {
    let Some(mode) = std::env::var_os(FIXTURE_MODE) else {
        return;
    };
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        unsafe { libc::_exit(97) };
    });
    let nonce = std::env::var("AI_COCKPIT_COMPOSITION_CHANNEL_WITNESS").expect("fixture nonce");
    let mut stdout = io::stdout().lock();
    stdout.write_all(b"\n").expect("separate libtest prefix");
    serde_json::to_writer(
        &mut stdout,
        &serde_json::json!({"pid":std::process::id(),"nonce":nonce}),
    )
    .expect("witness");
    stdout
        .write_all(b"\n")
        .and_then(|()| stdout.flush())
        .expect("bounded witness line");
    drop(stdout);
    if mode == "delay" {
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub(super) struct FixtureChild {
    pub(super) child: Child,
    pub(super) reaped: bool,
    _witness_output: Option<CompositionOutputPipe>,
}
impl FixtureChild {
    pub(super) fn new(mode: &str) -> Self {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Witness {
            pid: u32,
            nonce: String,
        }
        let nonce = new_composition_run_nonce();
        let mut child =
            Command::new(std::env::current_exe().expect("absolute test executable"))
                .args([
                    "--exact",
                    "collaboration::composition_supervision::composition_unix_channel_tests::owned_child_fixture",
                    "--nocapture",
                ])
                .env(FIXTURE_MODE, mode)
                .env("AI_COCKPIT_COMPOSITION_CHANNEL_WITNESS", &nonce)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("owned TTL fixture");
        let output = match child
            .stdout
            .take()
            .ok_or("missing fixture witness output")
            .and_then(|stdout| {
                supervisor_output_channel(stdout, MAX_COMPOSITION_READY_BYTES)
                    .map_err(|_| "fixture output setup")
            }) {
            Ok(output) => output,
            Err(error) => {
                let cleanup = cleanup_owned_composition_child(
                    &mut child,
                    Instant::now() + Duration::from_secs(2),
                );
                panic!("{error}; {cleanup:?}");
            }
        };
        let mut fixture = Self {
            child,
            reaped: false,
            _witness_output: Some(output),
        };
        let witness = read_composition_message_until::<Witness>(
            fixture._witness_output.as_ref().expect("output"),
            Instant::now() + Duration::from_secs(1),
            MAX_COMPOSITION_READY_BYTES,
        );
        if !witness.is_ok_and(|witness| witness.pid == fixture.child.id() && witness.nonce == nonce)
        {
            let cleanup = fixture.cleanup();
            panic!("exact fixture pid/nonce witness missing; {cleanup:?}");
        }
        fixture
    }
    fn cleanup(&mut self) -> Result<String, String> {
        let result = terminate_composition_child_until(
            &mut self.child,
            Instant::now() + Duration::from_secs(1),
        );
        if result.is_ok() {
            self.reaped = true;
        }
        result
    }
}
impl Drop for FixtureChild {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        if cockpit_verification::supervisor_pipe::observe_owned_child_exit(&self.child).is_ok() {
            let _ = self.child.kill();
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match self.child.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        }
    }
}

#[test]
fn eof_cannot_replace_real_worker_exit() {
    let mut fixture = FixtureChild::new("delay");
    let result = finish_composition_child_until(
        &mut fixture.child,
        Instant::now() + Duration::from_millis(35),
    );
    let cleanup = fixture.cleanup();
    assert!(result.is_err_and(|error| error.contains("reaped=false")));
    assert!(cleanup.is_ok(), "test-owned final cleanup: {cleanup:?}");
}

#[test]
fn natural_worker_exit_is_observed_and_reaped() {
    let mut fixture = FixtureChild::new("normal");
    let result =
        finish_composition_child_until(&mut fixture.child, Instant::now() + Duration::from_secs(1));
    fixture.reaped = result.is_ok();
    assert!(result.is_ok_and(|status| status.success()));
}

#[test]
fn reaped_pid_never_authorizes_late_cleanup_signals() {
    let mut fixture = FixtureChild::new("normal");
    let status =
        finish_composition_child_until(&mut fixture.child, Instant::now() + Duration::from_secs(1));
    fixture.reaped = status.is_ok();
    assert!(status.is_ok_and(|status| status.success()));
    let cleanup = terminate_composition_child_until(
        &mut fixture.child,
        Instant::now() + Duration::from_millis(50),
    );
    assert!(cleanup.is_err_and(
        |error| error.contains("wait ownership lost") && error.contains("no further signal")
    ));
}

#[test]
fn bounded_encoder_keeps_exact_limit_and_never_truncates() {
    let frame = encode_composition_frame(&serde_json::json!({"x":"original"}), 128).expect("frame");
    assert_eq!(
        encode_composition_frame(&serde_json::json!({"x":"original"}), frame.len())
            .expect("exact limit"),
        frame
    );
    assert!(
        encode_composition_frame(&serde_json::json!({"x":"original"}), frame.len() - 1).is_err()
    );
}
