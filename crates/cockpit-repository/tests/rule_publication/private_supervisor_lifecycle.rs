use super::*;
use cockpit_repository::rule_supervisor_transport::{
    VerifiedRuleSupervisorConnection, serve_rule_supervisor_once,
};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const CHILD_TEST: &str = "supervisor_entry::private_supervisor_lifecycle::isolated_pipe_worker";
const READY: &str = "V5_SYNTHETIC_PIPE_READY";
const MARKER: &str = "AI_COCKPIT_TEST_V5_SYNTHETIC_PIPE_WORKER";

fn channel() -> Digest {
    sha("fixture-owned connection correlation")
}

#[test]
#[ignore = "spawned only by the private supervisor lifecycle test"]
fn isolated_pipe_worker() {
    if std::env::var_os(MARKER).as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let (mut publication, binding, receipt) = host();
    let session = Session {
        binding,
        receipt,
        publish: true,
        inspect: false,
        revoke: false,
    };
    let correlation = channel();
    let trusted = VerifiedRuleSupervisorConnection::new(&correlation, &session).unwrap();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    writeln!(output, "{READY}").unwrap();
    output.flush().unwrap();
    serve_rule_supervisor_once(
        &mut input,
        &mut output,
        Some(&trusted),
        &mut publication,
        &mut Revocation::default(),
    )
    .unwrap();
}

struct OwnedWorker {
    child: Child,
    reply: Receiver<serde_json::Value>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl OwnedWorker {
    fn spawn() -> Self {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                CHILD_TEST,
                "--nocapture",
                "--test-threads=1",
            ])
            .env(MARKER, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start exact private supervisor test child");
        let (_, reply) = mpsc::sync_channel(1);
        let mut worker = Self {
            child,
            reply,
            reader: None,
        };
        let output = worker.child.stdout.take().unwrap();
        let (started, ready) = mpsc::sync_channel(1);
        let (send, reply) = mpsc::sync_channel(1);
        worker.reply = reply;
        worker.reader = Some(std::thread::spawn(move || {
            let mut output = BufReader::new(output.take(4096));
            let mut line = String::new();
            while output.read_line(&mut line).unwrap_or(0) != 0 {
                if line.trim_end().ends_with(READY) {
                    let _ = started.send(());
                    let mut bytes = [0; 4];
                    if output.read_exact(&mut bytes).is_ok() {
                        let length = u32::from_be_bytes(bytes) as usize;
                        if (1..=1024).contains(&length) {
                            let mut frame = vec![0u8; length];
                            if output.read_exact(&mut frame).is_ok()
                                && let Ok(value) = serde_json::from_slice(&frame)
                            {
                                let _ = send.send(value);
                            }
                        }
                    }
                    let _ = io::copy(&mut output, &mut io::sink());
                    return;
                }
                line.clear();
            }
        }));
        ready
            .recv_timeout(Duration::from_secs(10))
            .expect("private synthetic worker did not signal readiness");
        worker
    }

    fn send(&mut self, bytes: &[u8]) {
        self.child.stdin.as_mut().unwrap().write_all(bytes).unwrap();
    }

    fn close_input(&mut self) {
        self.child.stdin.take();
    }

    fn wait(&mut self, deadline: Duration) -> (bool, ExitStatus) {
        let end = Instant::now() + deadline;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return (false, status);
            }
            if Instant::now() >= end {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        self.close_input();
        let status = self.child.wait().unwrap();
        (true, status)
    }
}

impl Drop for OwnedWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        self.close_input();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn publish_frame() -> Vec<u8> {
    let (_, _, receipt) = host();
    let body = serde_json::to_vec(&json!({
        "action":"publish", "review":receipt, "rules":String::from_utf8_lossy(VALID_DRAFT)
    }))
    .unwrap();
    let channel = channel();
    let mut frame = ((channel.as_str().len() + body.len()) as u32)
        .to_be_bytes()
        .to_vec();
    frame.extend_from_slice(channel.as_str().as_bytes());
    frame.extend_from_slice(&body);
    frame
}

#[test]
fn private_supervisor_owned_child_stops_at_idle_and_partial_frame_deadline() {
    let frame = publish_frame();
    let prefix = &frame[..frame.len() - 1];
    for packet in [b"".as_slice(), prefix] {
        let mut worker = OwnedWorker::spawn();
        worker.send(packet);
        let start = Instant::now();
        let (timed_out, status) = worker.wait(Duration::from_millis(300));
        assert!(timed_out);
        assert!(!status.success());
        assert_eq!(worker.child.try_wait().unwrap(), Some(status));
        assert!(worker.child.stdin.is_none());
        worker.reader.take().unwrap().join().unwrap();
        assert_eq!(
            worker.reply.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    let mut worker = OwnedWorker::spawn();
    worker.send(prefix);
    worker.close_input();
    assert_eq!(
        worker.reply.recv_timeout(Duration::from_secs(5)).unwrap(),
        json!({"status":"invalid_frame"})
    );
    let (timed_out, status) = worker.wait(Duration::from_secs(5));
    assert!(!timed_out);
    assert!(status.success());

    let mut worker = OwnedWorker::spawn();
    worker.send(&frame);
    worker.close_input();
    assert_eq!(
        worker.reply.recv_timeout(Duration::from_secs(5)).unwrap(),
        json!({"status":"published","revision":sha("remote commit revision")})
    );
    let (timed_out, status) = worker.wait(Duration::from_secs(5));
    assert!(!timed_out);
    assert!(status.success());
}
