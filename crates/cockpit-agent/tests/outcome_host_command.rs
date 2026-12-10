use std::fs;
use std::path::Path;
use std::process::Command;

use cockpit_agent::{
    AgentError, CommandOutcomeMessageHost, OutcomeAssistantMessageEvent, OutcomeMessageHost,
    assistant_message_events, deliver_outcome,
};
use cockpit_core::Digest;
use cockpit_protocol::{OutcomeDelivery, OutcomeDeliverySegment};

fn delivery(work_item_id: &str) -> OutcomeDelivery {
    let first = format!("Outcome: 🟢 {work_item_id}\nWhat was completed\n");
    let second = "Evidence and next action\n".to_owned();
    let body = format!("{first}{second}");
    let archive = Digest::sha256_bytes(format!("archive:{work_item_id}").as_bytes());
    let delivery_id = Digest::sha256_bytes(format!("delivery:{work_item_id}").as_bytes());
    let segments = [first, second]
        .into_iter()
        .enumerate()
        .map(|(index, body)| OutcomeDeliverySegment {
            schema_version: 1,
            delivery_id: delivery_id.clone(),
            work_item_id: work_item_id.into(),
            archive_identity: archive.clone(),
            language: "en".into(),
            part: index as u32 + 1,
            total_parts: 2,
            body_digest: Digest::sha256_bytes(body.as_bytes()),
            body,
        })
        .collect();
    OutcomeDelivery {
        schema_version: 1,
        delivery_id,
        work_item_id: work_item_id.into(),
        archive_identity: archive,
        language: "en".into(),
        view: "full".into(),
        body: body.clone(),
        body_digest: Digest::sha256_bytes(body.as_bytes()),
        body_summary: format!("Outcome: 🟢 {work_item_id}"),
        segments,
        delivery_state: "prepared".into(),
        host_confirmation: "unknown".into(),
        next_action: "forward".into(),
        outcome: None,
        legacy_outcome: None,
        error: None,
    }
}

fn compile_host_fixture(directory: &Path) -> std::path::PathBuf {
    let source = directory.join("host.rs");
    let binary = directory.join(if cfg!(windows) { "host.exe" } else { "host" });
    fs::write(
        &source,
        r#"
use std::env;
use std::fs::OpenOptions;
use std::io::{Read, Write};
fn main() {
    let args: Vec<String> = env::args().collect();
    if args.get(1).is_some_and(|mode| mode == "--background-writeback") {
        std::thread::sleep(std::time::Duration::from_secs(6));
        return;
    }
    if args.get(1).is_some_and(|mode| mode == "--oversized-receipt") {
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input).unwrap();
        assert!(!input.is_empty());
        let _ = std::io::stdout().write_all(&vec![b'x'; 64 * 1024 + 1]);
        return;
    }
    if args.get(1).is_some_and(|mode| mode == "--return-before-background-writeback") {
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input).unwrap();
        assert!(!input.is_empty());
        let _worker = std::process::Command::new(env::current_exe().unwrap())
            .arg("--background-writeback")
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        OpenOptions::new().create(true).append(true).open(&args[2]).unwrap()
            .write_all(b"host completed").unwrap();
        println!("{{\"deliveryId\":\"{}\",\"part\":{},\"segmentDigest\":\"{}\",\"accepted\":true,\"displayed\":true}}", args[3], args[4], args[5]);
        return;
    }
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let mut file = OpenOptions::new().create(true).append(true).open(&args[1]).unwrap();
    file.write_all(input.as_bytes()).unwrap();
    file.write_all(b"\n").unwrap();
    println!("{{\"deliveryId\":\"{}\",\"part\":{},\"segmentDigest\":\"{}\",\"accepted\":true,\"displayed\":true}}", args[2], args[3], args[4]);
}
"#,
    )
    .expect("write host fixture");
    assert!(
        Command::new("rustc")
            .args(["--edition", "2021"])
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .status()
            .expect("compile host fixture")
            .success()
    );
    binary
}

#[test]
fn command_host_emits_and_confirms_real_assistant_message_events() {
    let directory = tempfile::tempdir().expect("tempdir");
    let event_log = directory.path().join("assistant-events.jsonl");
    let binary = compile_host_fixture(directory.path());
    let first = delivery("WI-COMMAND-FIRST");
    let second = delivery("WI-COMMAND-SECOND");
    let args = vec![
        event_log.clone().into_os_string(),
        "{deliveryId}".into(),
        "{part}".into(),
        "{segmentDigest}".into(),
    ];
    let mut host = CommandOutcomeMessageHost::new(binary).with_args(args);
    let first_report = deliver_outcome(&first, &mut host, None).expect("first delivery");
    let second_report = deliver_outcome(&second, &mut host, None).expect("second delivery");
    assert_eq!(first_report.delivery_state, "display_confirmed");
    assert_eq!(second_report.delivery_state, "display_confirmed");

    let events = fs::read_to_string(event_log).expect("assistant event log");
    assert_eq!(events.lines().count(), 4);
    let first_event: OutcomeAssistantMessageEvent =
        serde_json::from_str(events.lines().next().expect("first event"))
            .expect("assistant event contract");
    assert_eq!(
        first_event,
        assistant_message_events(&first)[0],
        "the external host receives the same event that the conversation handoff exposes"
    );
    assert!(events.contains("WI-COMMAND-FIRST"));
    assert!(events.contains("WI-COMMAND-SECOND"));
    assert!(events.contains("assistant_message"));
    assert!(events.contains("What was completed"));
    assert!(events.contains("Evidence and next action"));
}

#[test]
fn command_host_marks_delivery_unknown_when_output_does_not_complete_before_deadline() {
    let directory = tempfile::tempdir().expect("tempdir");
    let completed = directory.path().join("completed");
    let binary = compile_host_fixture(directory.path());
    let event = delivery("WI-COMMAND-OUTPUT-INCOMPLETE");
    let args = vec![
        "--return-before-background-writeback".into(),
        completed.clone().into_os_string(),
        "{deliveryId}".into(),
        "{part}".into(),
        "{segmentDigest}".into(),
    ];
    let mut host = CommandOutcomeMessageHost::new(binary)
        .with_args(args)
        .with_timeout(std::time::Duration::from_secs(2));
    let started = std::time::Instant::now();
    let result = deliver_outcome(&event, &mut host, None);

    assert_eq!(
        fs::read(&completed).unwrap_or_else(|error| panic!(
            "host did not reach completion: {error}; result={result:?}"
        )),
        b"host completed"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    let error = result.expect_err("a receipt from an incomplete host output is not confirmation");
    let AgentError::DeliveryFailed {
        sent_parts,
        progress,
        message,
    } = error
    else {
        panic!("expected an interrupted delivery, got {error}");
    };
    assert_eq!(sent_parts, 0);
    assert!(progress.confirmed.is_empty());
    assert!(message.contains("timed out"), "{message}");
}

#[test]
fn command_host_rejects_receipts_over_the_capture_limit() {
    let directory = tempfile::tempdir().expect("tempdir");
    let binary = compile_host_fixture(directory.path());
    let event = delivery("WI-COMMAND-RECEIPT-OVERSIZE");
    let mut host = CommandOutcomeMessageHost::new(binary).with_args(["--oversized-receipt".into()]);
    let error = host
        .send_message(&event.segments[0])
        .expect_err("oversized output cannot confirm a delivery");
    assert!(
        error.to_string().contains("receipt exceeds 65536 bytes"),
        "{error}"
    );
}
