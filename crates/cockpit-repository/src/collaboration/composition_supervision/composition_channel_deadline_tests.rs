use super::*;
use serde::Deserialize;
use std::time::Instant;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestFrame {
    value: String,
}

#[test]
fn ready_diagnostic_lines_cannot_restart_the_absolute_deadline() {
    let (sender, receiver) = mpsc::channel();
    let (first_diagnostic, first_diagnostic_received) = mpsc::channel();
    let producer = std::thread::spawn(move || {
        for _ in 0..5 {
            if sender.send(Ok("diagnostic\n".into())).is_err() {
                return;
            }
            let _ = first_diagnostic.send(());
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = sender.send(Ok("{\"value\":\"late\"}\n".into()));
    });
    first_diagnostic_received
        .recv_timeout(Duration::from_secs(1))
        .expect("first diagnostic is ready before the deadline starts");
    let started = Instant::now();
    let result = read_supervisor_message::<TestFrame>(&receiver, Some(Duration::from_millis(35)));
    let elapsed = started.elapsed();
    producer.join().expect("bounded diagnostic producer");
    assert!(
        result.is_err(),
        "late Ready received a renewed budget: {result:?}"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "read took {elapsed:?}"
    );
}

#[test]
fn oversized_ready_is_rejected_instead_of_deserialized() {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(Ok(format!("{{\"value\":\"{}\"}}\n", "x".repeat(65_536))))
        .expect("queue oversized frame");
    drop(sender);
    let result = read_supervisor_message::<TestFrame>(&receiver, Some(Duration::from_secs(1)));
    assert!(result.is_err(), "oversized Ready was accepted");
    assert!(result.unwrap_err().contains("byte limit"));
}

#[test]
fn malformed_json_protocol_is_not_skipped_as_diagnostic_text() {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(Ok("{\"value\":null}\n".into()))
        .expect("malformed protocol");
    sender
        .send(Ok("{\"value\":\"after-invalid\"}\n".into()))
        .expect("later valid frame");
    drop(sender);
    let result = read_supervisor_message::<TestFrame>(&receiver, Some(Duration::from_secs(1)));
    assert!(
        result.is_err(),
        "malformed expected JSON was skipped: {result:?}"
    );
}

#[test]
fn terminal_reply_without_natural_eof_is_not_success() {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(Ok("{\"value\":\"terminal\"}\n".into()))
        .expect("terminal frame");
    let (release_sender, release_receiver) = mpsc::channel();
    let producer = std::thread::spawn(move || {
        release_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("reader releases the held channel before its watchdog");
        drop(sender);
    });
    let started = Instant::now();
    let result = read_composition_terminal_until::<TestFrame>(
        &receiver,
        started + Duration::from_millis(35),
    );
    let elapsed = started.elapsed();
    release_sender
        .send(())
        .expect("held channel is released only after the reader returns");
    producer.join().expect("finite held channel");
    assert!(
        result.is_err(),
        "terminal without natural EOF was accepted: {result:?}"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "terminal took {elapsed:?}"
    );
}

#[test]
fn duplicate_terminal_reply_is_not_ignored() {
    let (sender, receiver) = mpsc::channel();
    for _ in 0..2 {
        sender
            .send(Ok("{\"value\":\"terminal\"}\n".into()))
            .expect("duplicate terminal");
    }
    drop(sender);
    let result = read_composition_terminal_until::<TestFrame>(
        &receiver,
        Instant::now() + Duration::from_secs(1),
    );
    assert!(
        result.is_err(),
        "a second terminal frame was ignored: {result:?}"
    );
}

#[test]
fn one_terminal_and_natural_eof_preserve_the_original_value() {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(Ok("{\"value\":\"original\"}\n".into()))
        .expect("terminal frame");
    drop(sender);
    let result = read_composition_terminal_until::<TestFrame>(
        &receiver,
        Instant::now() + Duration::from_secs(1),
    )
    .expect("complete channel");
    assert_eq!(result.value, "original");
}
