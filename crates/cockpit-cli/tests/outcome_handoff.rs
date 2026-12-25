#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use std::{path::Path, process::Command};

mod common;

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(directory.path())
                .status()
                .expect("git config")
                .success()
        );
    }
    std::fs::write(directory.path().join("README.md"), "fixture baseline\n")
        .expect("baseline README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(directory.path())
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "fixture baseline"])
            .current_dir(directory.path())
            .status()
            .expect("git commit baseline")
            .success()
    );
    directory
}

fn run(binary: &str, repo: &Path, args: &[&str]) -> std::process::Output {
    Command::new(binary)
        .args(args)
        .args(["--repo"])
        .arg(repo)
        .current_dir(repo)
        .output()
        .expect("run ai-cockpit")
}

fn run_json(binary: &str, repo: &Path, args: &[&str]) -> serde_json::Value {
    let output = run(binary, repo, args);
    assert!(
        output.status.success(),
        "args={args:?}, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("machine-readable stdout JSON")
}

fn compile_host_fixture(directory: &Path) -> std::path::PathBuf {
    let source = directory.join("outcome-host.rs");
    let binary = directory.join(if cfg!(windows) {
        "outcome-host.exe"
    } else {
        "outcome-host"
    });
    std::fs::write(
        &source,
        r#"
use std::env;
use std::fs::OpenOptions;
use std::io::{Read, Write};
fn value(input: &str, key: &str) -> String {
    let needle = format!("\"{}\":\"", key);
    let start = input.find(&needle).unwrap() + needle.len();
    input[start..].split('"').next().unwrap().to_owned()
}
fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let path = env::var("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG").unwrap();
    let mut log = OpenOptions::new().create(true).append(true).open(path).unwrap();
    log.write_all(input.as_bytes()).unwrap();
    log.write_all(b"\n").unwrap();
    let delivery = value(&input, "deliveryId");
    let digest = value(&input, "bodyDigest");
    let part = input.split("\"part\":").nth(1).unwrap().split(',').next().unwrap();
    if env::var("AI_COCKPIT_OUTCOME_HOST_FAIL_PART").ok().as_deref() == Some(part) {
        std::process::exit(7);
    }
    println!("{{\"deliveryId\":\"{}\",\"part\":{},\"segmentDigest\":\"{}\",\"accepted\":true,\"displayed\":true}}", delivery, part, digest);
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

fn checkpointed(binary: &str, work_item_id: &str, verified: bool) -> tempfile::TempDir {
    let repo = repository();
    run_json(binary, repo.path(), &["attach"]);
    run_json(
        binary,
        repo.path(),
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            work_item_id,
            "--intent",
            "make the lifecycle handoff directly visible",
            "--goal",
            "preserve machine output while presenting the human outcome",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "human outcome is directly visible",
            "--required-evidence",
            "verification",
        ],
    );
    common::plan(binary, repo.path(), work_item_id);
    run_json(
        binary,
        repo.path(),
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{work_item_id}.contract.json"),
        ],
    );
    run_json(binary, repo.path(), &["checkpoint", "--id", work_item_id]);
    if verified {
        run_json(
            binary,
            repo.path(),
            &["verify", "--work-item", work_item_id, "--command", "true"],
        );
    }
    repo
}

fn assert_handoff(stderr: &[u8], prefix: &str, sections: &[&str]) {
    let text = String::from_utf8(stderr.to_vec()).expect("UTF-8 human handoff");
    assert!(text.starts_with(prefix), "stderr={text}");
    for section in sections {
        assert!(
            text.contains(section),
            "missing {section:?} in stderr={text}"
        );
    }
}

#[test]
fn default_lifecycle_commands_emit_localized_handoffs_without_changing_stdout_json() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    for (language, id, success, unknowns, decisions, next, decision_label) in [
        (
            "en",
            "WI-HANDOFF-EN",
            "Outcome: 🟢 Declared verification passed",
            "Unknowns",
            "Human decisions",
            "Next action",
            "Decision: approved",
        ),
        (
            "zh-CN",
            "WI-HANDOFF-ZH",
            "Outcome: 🟢 已声明的验证通过",
            "未知项",
            "人工决定",
            "下一步",
            "决定: approved",
        ),
        (
            "ja",
            "WI-HANDOFF-JA",
            "Outcome: 🟢 宣言された検証済み",
            "不明点",
            "人間の判断",
            "次のアクション",
            "判断: approved",
        ),
    ] {
        let repo = checkpointed(binary, id, true);
        let fallback_language = if language == "en" { "ja" } else { "en" };
        let finish = Command::new(binary)
            .args(["finish", "--repo"])
            .arg(repo.path())
            .args(["--id", id, "--language", language])
            .env("AI_COCKPIT_LANGUAGE", fallback_language)
            .output()
            .expect("finish");
        assert!(finish.status.success());
        let finish_json: serde_json::Value =
            serde_json::from_slice(&finish.stdout).expect("finish stdout JSON");
        assert_eq!(finish_json["workItemId"], id);
        assert_eq!(finish_json["state"], "finish_ready");
        assert_handoff(&finish.stderr, success, &[unknowns, decisions, next]);

        let archive = Command::new(binary)
            .args(["archive", "--repo"])
            .arg(repo.path())
            .args(["--id", id])
            .args(["--language", language])
            .env("AI_COCKPIT_LANGUAGE", fallback_language)
            .output()
            .expect("archive");
        assert!(archive.status.success());
        let archive_json: serde_json::Value =
            serde_json::from_slice(&archive.stdout).expect("archive stdout JSON");
        assert_eq!(archive_json["workItemId"], id);
        assert_eq!(archive_json["outcomeDelivery"]["view"], "full");
        assert_eq!(
            archive_json["outcomeDelivery"]["language"],
            match language {
                "en" => "en",
                "zh-CN" => "zh",
                "ja" => "ja",
                _ => unreachable!(),
            }
        );
        let archive_body = archive_json["outcomeDelivery"]["body"]
            .as_str()
            .expect("archive full body");
        assert!(!archive_body.is_empty());
        assert_eq!(archive_json["humanHandoff"], archive_body);
        assert_eq!(
            String::from_utf8(archive.stderr.clone())
                .expect("archive handoff UTF-8")
                .trim_end(),
            archive_body
        );
        let archive_prefix = match language {
            "en" => "Outcome: 🟢 Declared verification passed",
            "zh-CN" => "Outcome: 🟢 已声明的验证通过",
            "ja" => "Outcome: 🟢 宣言された検証済み",
            _ => unreachable!(),
        };
        assert_handoff(
            &archive.stderr,
            archive_prefix,
            &[unknowns, decisions, next],
        );

        common::record_deleted(binary, repo.path(), id);
        let close = Command::new(binary)
            .args(["close", "--repo"])
            .arg(repo.path())
            .args([
                "--id",
                id,
                "--human-decision",
                "approved",
                "--actor",
                "human:owner",
                "--authority-source",
                "reviewed-evidence",
                "--reason",
                "the evidence was reviewed",
                "--evidence-ref",
                ".ai/evidence/verification.json",
                "--policy-ref",
                "repository-policy",
                "--decided-at",
                "2026-08-24T00:00:00Z",
                "--resume-condition",
                "none",
                "--language",
                language,
            ])
            .env("AI_COCKPIT_LANGUAGE", fallback_language)
            .output()
            .expect("close");
        assert!(
            close.status.success(),
            "close stderr={}",
            String::from_utf8_lossy(&close.stderr)
        );
        let close_json: serde_json::Value =
            serde_json::from_slice(&close.stdout).expect("close stdout JSON");
        assert_eq!(close_json["workItemId"], id);
        assert_handoff(
            &close.stderr,
            success,
            &[unknowns, decisions, next, decision_label],
        );
    }
}

#[test]
fn explicit_json_mode_suppresses_handoff_and_keeps_machine_stdout() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-HANDOFF-JSON";
    let repo = checkpointed(binary, id, true);

    for command in ["finish", "archive"] {
        let output = run(binary, repo.path(), &[command, "--id", id, "--json"]);
        assert!(
            output.status.success(),
            "{command} stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("lifecycle stdout JSON");
        assert_eq!(json["workItemId"], id);
        if command == "archive" {
            assert_eq!(json["outcomeDelivery"]["view"], "full");
            assert_eq!(
                json["outcomeDelivery"]["deliveryState"],
                "returned_to_consumer"
            );
            assert_eq!(json["outcomeDelivery"]["workItemId"], id);
            let body = json["outcomeDelivery"]["body"].as_str().expect("full body");
            assert!(body.contains("Task Result"));
            assert!(body.contains("Problems found"));
            assert!(body.contains("Evidence"));
            assert!(!body.is_empty());
            assert_eq!(json["humanHandoff"], body);
            assert_eq!(json["hostDeliveryMode"], "full_handoff_only");
            assert_eq!(json["deliveryReport"]["deliveryState"], "unknown");
            assert_eq!(json["deliveryReport"]["hostConfirmation"], "unknown");
            assert_eq!(json["hostDisplayConfirmation"], "unknown");
            let events = json["assistantMessageEvents"]
                .as_array()
                .expect("conversation-facing assistant message events");
            let segments = json["outcomeDelivery"]["segments"]
                .as_array()
                .expect("delivery segments");
            assert_eq!(events.len(), segments.len());
            for (event, segment) in events.iter().zip(segments) {
                assert_eq!(event["schemaVersion"], 1);
                assert_eq!(event["event"], "assistant_message");
                assert_eq!(event["segment"], *segment);
            }
        }
        assert!(!String::from_utf8_lossy(&output.stderr).contains("Outcome:"));
    }

    common::record_deleted(binary, repo.path(), id);
    let close = run(
        binary,
        repo.path(),
        &[
            "close",
            "--id",
            id,
            "--json",
            "--human-decision",
            "approved",
            "--actor",
            "human:owner",
            "--authority-source",
            "reviewed-evidence",
            "--reason",
            "the evidence was reviewed",
            "--evidence-ref",
            ".ai/evidence/verification.json",
            "--policy-ref",
            "repository-policy",
            "--decided-at",
            "2026-08-24T00:00:00Z",
            "--resume-condition",
            "none",
        ],
    );
    assert!(
        close.status.success(),
        "close stderr={}",
        String::from_utf8_lossy(&close.stderr)
    );
    let close_json: serde_json::Value =
        serde_json::from_slice(&close.stdout).expect("close stdout JSON");
    assert_eq!(close_json["workItemId"], id);
    assert!(!String::from_utf8_lossy(&close.stderr).contains("Outcome:"));
}

#[test]
fn archive_normal_output_has_the_same_full_body_as_structured_stdout() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-HANDOFF-ARCHIVE-FULL";
    let repo = checkpointed(binary, id, true);
    let finish = run(binary, repo.path(), &["finish", "--id", id]);
    assert!(finish.status.success());
    let archive = run(binary, repo.path(), &["archive", "--id", id]);
    assert!(
        archive.status.success(),
        "{}",
        String::from_utf8_lossy(&archive.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&archive.stdout).expect("archive JSON");
    let body = json["outcomeDelivery"]["body"].as_str().expect("full body");
    let stderr = String::from_utf8(archive.stderr).expect("human UTF-8");
    assert_eq!(stderr, format!("{body}\n"));
    assert!(body.contains("What was completed"));
    assert!(body.contains("Problems found"));
    assert!(body.contains("Human decisions"));
    assert!(body.contains("Next action"));
}

#[test]
fn archived_outcome_delivery_query_reuses_the_full_body_without_rearchiving() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-ARCHIVE-DELIVERY-QUERY";
    let repo = checkpointed(binary, id, true);
    let finish = run(binary, repo.path(), &["finish", "--id", id]);
    assert!(finish.status.success());
    let archive = run(binary, repo.path(), &["archive", "--id", id]);
    assert!(archive.status.success());
    let archive_json: serde_json::Value = serde_json::from_slice(&archive.stdout).expect("archive");
    let archive_identity = archive_json["outcomeDelivery"]["archiveIdentity"]
        .as_str()
        .expect("archive identity")
        .to_owned();

    let delivery = run(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--delivery", "--json"],
    );
    assert!(
        delivery.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&delivery.stderr)
    );
    let delivery_json: serde_json::Value =
        serde_json::from_slice(&delivery.stdout).expect("delivery JSON");
    assert_eq!(delivery_json["view"], "full");
    assert_eq!(delivery_json["deliveryState"], "returned_to_consumer");
    assert_eq!(
        delivery_json["body"],
        archive_json["outcomeDelivery"]["body"]
    );
    assert_eq!(delivery_json["archiveIdentity"], archive_identity);
    assert_eq!(delivery_json["hostDeliveryMode"], "full_handoff_only");
    assert_eq!(delivery_json["hostDisplayConfirmation"], "unknown");
    assert_eq!(
        delivery_json["assistantMessageEvents"]
            .as_array()
            .unwrap()
            .len(),
        delivery_json["segments"].as_array().unwrap().len()
    );

    let human = run(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--delivery"],
    );
    assert!(human.status.success());
    assert_eq!(
        String::from_utf8(human.stdout).expect("human delivery"),
        archive_json["outcomeDelivery"]["body"]
            .as_str()
            .expect("body")
            .to_owned()
            + "\n"
    );
    let after = run(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--delivery", "--json"],
    );
    let after_json: serde_json::Value = serde_json::from_slice(&after.stdout).expect("after JSON");
    assert_eq!(after_json["archiveIdentity"], archive_identity);
}

#[test]
fn archived_outcome_delivery_rejects_an_outcome_that_no_longer_matches_its_manifest() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-ARCHIVE-DELIVERY-MANIFEST-BINDING";
    let repo = checkpointed(binary, id, true);
    assert!(
        run(binary, repo.path(), &["finish", "--id", id])
            .status
            .success()
    );
    assert!(
        run(binary, repo.path(), &["archive", "--id", id])
            .status
            .success()
    );

    let outcome_path = repo
        .path()
        .join(".ai/work-items/archive")
        .join(format!("{id}.outcome.json"));
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&outcome_path).expect("archived outcome"))
            .expect("archived Outcome JSON");
    outcome["summary"] = serde_json::Value::String("tampered after archive".into());
    std::fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&outcome).expect("tampered Outcome JSON"),
    )
    .expect("tamper archived outcome");

    let delivery = run(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--delivery", "--json"],
    );
    assert!(!delivery.status.success());
    assert!(
        String::from_utf8_lossy(&delivery.stderr)
            .contains("archived outcome digest does not match manifest"),
        "stderr={}",
        String::from_utf8_lossy(&delivery.stderr)
    );
}

#[test]
fn archived_outcome_delivery_does_not_mix_in_a_later_close_decision() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-ARCHIVE-DELIVERY-IMMUTABLE-FACTS";
    let repo = checkpointed(binary, id, true);
    assert!(
        run(binary, repo.path(), &["finish", "--id", id])
            .status
            .success()
    );
    let archive = run(binary, repo.path(), &["archive", "--id", id]);
    assert!(archive.status.success());
    let archive_json: serde_json::Value = serde_json::from_slice(&archive.stdout).expect("archive");
    let archived_body = archive_json["outcomeDelivery"]["body"]
        .as_str()
        .unwrap_or_else(|| panic!("archive body missing: {archive_json}"))
        .to_owned();

    common::record_deleted(binary, repo.path(), id);
    let close = run(
        binary,
        repo.path(),
        &[
            "close",
            "--id",
            id,
            "--human-decision",
            "approved",
            "--actor",
            "human:owner",
            "--authority-source",
            "reviewed-evidence",
            "--reason",
            "the evidence was reviewed",
            "--evidence-ref",
            ".ai/evidence/verification.json",
            "--policy-ref",
            "repository-policy",
            "--decided-at",
            "2026-08-24T00:00:00Z",
            "--resume-condition",
            "none",
        ],
    );
    assert!(
        close.status.success(),
        "close stderr={}",
        String::from_utf8_lossy(&close.stderr)
    );

    let closed: serde_json::Value = serde_json::from_slice(&close.stdout).unwrap();
    assert!(closed.get("conversationHandoff").is_none());
    assert_eq!(closed["state"], "closed");
    assert_eq!(
        archive_json["conversationHandoff"]["inlineSummary"]["lifecycle"],
        "archived"
    );
    assert_eq!(
        archive_json["conversationHandoff"]["archiveIdentity"],
        archive_json["outcomeDelivery"]["archiveIdentity"]
    );

    let delivery = run(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--delivery", "--json"],
    );
    assert!(
        delivery.status.success(),
        "delivery stderr={}",
        String::from_utf8_lossy(&delivery.stderr)
    );
    let delivery_json: serde_json::Value =
        serde_json::from_slice(&delivery.stdout).expect("delivery JSON");
    assert_eq!(delivery_json["body"], archived_body);
}

#[test]
fn fresh_archive_instructs_the_agent_to_share_one_official_outcome_summary() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-OUTCOME-CURRENT-CONVERSATION";
    let repo = checkpointed(binary, id, true);
    let guidance = run(binary, repo.path(), &["agent", "first-start"]);
    assert!(guidance.status.success());
    let finished = run_json(binary, repo.path(), &["finish", "--id", id, "--json"]);
    assert!(finished.get("conversationHandoff").is_none());

    let archive = Command::new(binary)
        .args(["archive", "--id", id, "--json", "--repo"])
        .arg(repo.path())
        .current_dir(repo.path())
        .env("AI_COCKPIT_LANGUAGE", "en")
        .output()
        .unwrap();
    assert!(archive.status.success(), "{archive:?}");
    let archive: serde_json::Value = serde_json::from_slice(&archive.stdout).unwrap();
    let archive_digest = archive["outcomeDelivery"]["archiveIdentity"].clone();
    let handoff = archive
        .get("conversationHandoff")
        .expect("one new archive action");
    assert_eq!(handoff["action"], "present_outcome_summary_now");
    assert_eq!(handoff["audience"], "current_conversation");
    assert_eq!(handoff["replyLanguage"]["mode"], "current_conversation");
    assert!(handoff["replyLanguage"]["explicitLanguage"].is_null());
    assert_eq!(archive["outcomeDelivery"]["language"], "en");
    assert_eq!(handoff["archiveIdentity"], archive_digest);
    let inline = handoff
        .get("inlineSummary")
        .expect("captured archive summary");
    let facts = archive
        .pointer(inline["factsRef"].as_str().unwrap())
        .unwrap();
    assert_eq!(facts, &archive["outcomeDelivery"]["outcome"]);
    assert_eq!(inline["source"], "frozen_archive_outcome");
    assert_eq!(inline["lifecycle"], "archived");
    assert_eq!(inline["decisionState"], facts["decisionState"]);
    assert_eq!(inline["reason"], facts["summary"]);
    assert_eq!(
        handoff["summaryReadIfAbsent"]["unboundResultUsage"],
        "current_status_only"
    );

    assert_eq!(handoff["workItemId"], id);
    assert_eq!(handoff["summaryReadIfAbsent"]["maximumReads"], 1);
    assert_eq!(archive["hostDeliveryMode"], "full_handoff_only");
    assert_eq!(archive["hostDisplayConfirmation"], "unknown");
    let guidance = String::from_utf8(guidance.stdout).unwrap();
    assert!(guidance.contains("present_outcome_summary_now"));
    assert!(guidance.contains("without waiting for the user"));
    assert!(guidance.contains("native 🟢/🟡/🔴 signal and its actual reason"));

    let args: Vec<_> = handoff["summaryReadIfAbsent"]["cli"]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let summary = Command::new(binary).args(args).output().unwrap();
    assert!(summary.status.success(), "{summary:?}");
    let summary = String::from_utf8(summary.stdout).unwrap();
    assert!(summary.contains("Result"));
    assert!(summary.contains("🟢") || summary.contains("🟡") || summary.contains("🔴"));
    assert!(!summary.contains("present_outcome_summary_now"));
    assert_eq!(
        handoff["summaryReadIfAbsent"]["mcp"]["tool"],
        "work_item_outcome"
    );
    assert_eq!(
        handoff["summaryReadIfAbsent"]["mcp"]["arguments"]["workItemId"],
        id
    );
    assert_eq!(
        handoff["summaryReadIfAbsent"]["mcp"]["arguments"]["view"],
        "summary"
    );

    let replay = run_json(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--delivery", "--json"],
    );
    assert_eq!(replay["archiveIdentity"], archive_digest);
    assert!(replay.get("conversationHandoff").is_none());
    let duplicate = run(binary, repo.path(), &["archive", "--id", id, "--json"]);
    assert!(!duplicate.status.success());
    assert!(duplicate.stdout.is_empty());
}

#[test]
fn outcome_host_registrations_name_actual_nonignored_native_tests() {
    let binary = std::env::current_exe().expect("current native test binary");
    let list = |flags: &[&str]| {
        let output = Command::new(&binary)
            .arg("--list")
            .args(flags)
            .output()
            .expect("list exact compiled Outcome fixtures");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .expect("native fixture inventory")
            .lines()
            .filter_map(|line| line.strip_suffix(": test"))
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let available = list(&[]);
    let ignored = list(&["--ignored"]);
    let manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .expect("committed native Gate manifest");
    for id in [
        "ci_hci_outcome_host_entry",
        "ci_hci_outcome_dispatch_origin",
    ] {
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .expect("registered Outcome host Gate");
        let argv = gate["command"].as_array().unwrap();
        let (_, harness) = argv.split_at(argv.iter().position(|arg| arg == "--").unwrap() + 1);
        assert!(harness.iter().any(|arg| arg == "--exact"), "{id}");
        let mut names = std::collections::BTreeSet::new();
        for name in harness
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .filter(|arg| !arg.starts_with('-'))
        {
            assert!(
                names.insert(name) && available.contains(name) && !ignored.contains(name),
                "{id}: {name} is absent, ignored, or duplicated in the compiled native inventory"
            );
        }
        assert!(!names.is_empty(), "{id}: no native selectors");
    }
}

#[test]
fn archive_uses_configured_host_command_and_reports_actual_display_receipts() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-ARCHIVE-EXTERNAL-HOST";
    let repo = checkpointed(binary, id, true);
    let finish = run(binary, repo.path(), &["finish", "--id", id]);
    assert!(finish.status.success());
    let host_directory = tempfile::tempdir().expect("host tempdir");
    let host = compile_host_fixture(host_directory.path());
    let events = host_directory.path().join("assistant-events.jsonl");
    let archive = Command::new(binary)
        .args(["archive", "--id", id])
        .arg("--repo")
        .arg(repo.path())
        .env("AI_COCKPIT_OUTCOME_HOST_PROGRAM", &host)
        .env("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG", &events)
        .output()
        .expect("archive with host command");
    assert!(
        archive.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&archive.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&archive.stdout).expect("archive JSON");
    assert_eq!(json["hostDeliveryMode"], "external_command");
    assert_eq!(json["hostDisplayConfirmation"], "display_confirmed");
    assert_eq!(
        json["outcomeDelivery"]["deliveryState"],
        "display_confirmed"
    );
    assert_eq!(json["deliveryReport"]["deliveryState"], "display_confirmed");
    assert_eq!(
        String::from_utf8(archive.stderr)
            .expect("handoff")
            .trim_end(),
        json["outcomeDelivery"]["body"].as_str().expect("body")
    );
    let event_log = std::fs::read_to_string(events).expect("assistant events");
    assert!(event_log.contains("\"event\":\"assistant_message\""));
    assert!(event_log.contains(id));
}

#[test]
fn interrupted_host_effect_remains_pending_without_resend_or_rearchive() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-ARCHIVE-EXTERNAL-RETRY";
    let repo = checkpointed(binary, id, true);
    let finish = run(binary, repo.path(), &["finish", "--id", id]);
    assert!(finish.status.success());
    let host_directory = tempfile::tempdir().expect("host tempdir");
    let host = compile_host_fixture(host_directory.path());
    let events = host_directory.path().join("assistant-events.jsonl");
    let first = Command::new(binary)
        .args(["archive", "--id", id])
        .arg("--repo")
        .arg(repo.path())
        .env("AI_COCKPIT_OUTCOME_HOST_PROGRAM", &host)
        .env("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG", &events)
        .env("AI_COCKPIT_OUTCOME_HOST_FAIL_PART", "1")
        .output()
        .expect("interrupted archive");
    assert!(first.status.success());
    let first_json: serde_json::Value = serde_json::from_slice(&first.stdout).expect("first JSON");
    assert_eq!(
        first_json["outcomeDelivery"]["deliveryState"],
        "delivery_pending"
    );
    assert_eq!(first_json["deliveryReport"]["sentParts"], 0);
    let directory = repo.path().join(".git/cockpit-outcome-dispatch-v1");
    let state = std::fs::read_dir(&directory)
        .expect("durable dispatch state")
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .expect("exact dispatch journal");
    let pending = std::fs::read(&state).expect("pending journal bytes");
    assert!(
        first_json["humanHandoff"]
            .as_str()
            .unwrap()
            .contains("Do not resend")
    );
    assert_eq!(
        std::fs::read_to_string(&events)
            .unwrap_or_default()
            .lines()
            .count(),
        1
    );
    let archive_identity = first_json["outcomeDelivery"]["archiveIdentity"].clone();

    let retry = Command::new(binary)
        .args(["work-item", "outcome", "--id", id, "--delivery", "--json"])
        .arg("--repo")
        .arg(repo.path())
        .env("AI_COCKPIT_OUTCOME_HOST_PROGRAM", &host)
        .env("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG", &events)
        .output()
        .expect("retry delivery");
    assert!(retry.status.success());
    let retry_json: serde_json::Value = serde_json::from_slice(&retry.stdout).expect("retry JSON");
    assert_eq!(
        retry_json["deliveryState"],
        "delivery_pending",
        "retry={retry_json:#} stderr={}",
        String::from_utf8_lossy(&retry.stderr)
    );
    assert_eq!(retry_json["archiveIdentity"], archive_identity);
    assert_eq!(
        std::fs::read_to_string(&events)
            .expect("events")
            .lines()
            .count(),
        1
    );
    assert_eq!(retry_json["hostDisplayConfirmation"], "unknown");
    assert_eq!(retry_json["body"], first_json["outcomeDelivery"]["body"]);
    assert!(
        retry_json["nextAction"]
            .as_str()
            .unwrap()
            .contains("Do not resend")
    );
    assert_eq!(std::fs::read(state).unwrap(), pending);
}

#[test]
fn configured_host_is_called_only_by_explicit_outcome_delivery_in_cli_and_mcp() {
    use std::{io::Write, process::Stdio};

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let host_directory = tempfile::tempdir().expect("host fixture directory");
    let host = compile_host_fixture(host_directory.path());
    for (surface, id) in [
        ("cli", "WI-EXPLICIT-CLI-HOST"),
        ("mcp", "WI-EXPLICIT-MCP-HOST"),
    ] {
        let repo = checkpointed(binary, id, true);
        run_json(binary, repo.path(), &["finish", "--id", id, "--json"]);
        let archive = Command::new(binary)
            .args([
                "archive",
                "--id",
                id,
                "--json",
                "--language",
                "en",
                "--repo",
            ])
            .arg(repo.path())
            .env_remove("AI_COCKPIT_OUTCOME_HOST_PROGRAM")
            .output()
            .expect("archive with configured host disabled");
        assert!(archive.status.success(), "{archive:?}");
        let archived: serde_json::Value = serde_json::from_slice(&archive.stdout).unwrap();
        assert_eq!(archived["hostDeliveryMode"], "full_handoff_only");
        assert!(
            !repo
                .path()
                .join(".git/cockpit-outcome-dispatch-v1")
                .exists()
        );
        let events = host_directory.path().join(format!("{surface}.jsonl"));

        let outcome = |delivery: bool| {
            let mut command = Command::new(binary);
            command
                .env("AI_COCKPIT_OUTCOME_HOST_PROGRAM", &host)
                .env("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG", &events)
                .env_remove("AI_COCKPIT_OUTCOME_HOST_FAIL_PART")
                .current_dir(repo.path());
            if surface == "cli" {
                command.args([
                    "work-item",
                    "outcome",
                    "--id",
                    id,
                    "--json",
                    "--language",
                    "en",
                ]);
                if delivery {
                    command.arg("--delivery");
                }
                let output = command.arg("--repo").arg(repo.path()).output().unwrap();
                assert!(output.status.success(), "{output:?}");
                serde_json::from_slice(&output.stdout).unwrap()
            } else {
                let mut child = command
                    .args(["mcp", "--repo"])
                    .arg(repo.path())
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .expect("start actual MCP stdio server");
                let mut arguments = serde_json::json!({"workItemId": id, "language": "en"});
                if delivery {
                    arguments["delivery"] = true.into();
                }
                writeln!(
                    child.stdin.take().expect("MCP input"),
                    "{}",
                    serde_json::json!({
                        "jsonrpc":"2.0", "id":1, "method":"tools/call",
                        "params":{"name":"work_item_outcome", "arguments":arguments}
                    })
                )
                .expect("send Outcome request and close input");
                let output = child.wait_with_output().expect("read MCP reply");
                assert!(output.status.success(), "{output:?}");
                let rpc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(rpc["result"]["isError"], false, "{rpc:#}");
                rpc["result"]["structuredContent"].clone()
            }
        };

        let displayed = outcome(false);
        assert!(!displayed.is_null(), "{surface} default view");
        assert!(!events.exists(), "{surface} default view delivered to host");

        let delivered = outcome(true);
        let delivery = if surface == "mcp" {
            &delivered["outcomeDelivery"]
        } else {
            &delivered
        };
        assert_eq!(delivery["deliveryState"], "display_confirmed", "{surface}");
        assert_eq!(
            delivery["archiveIdentity"],
            archived["outcomeDelivery"]["archiveIdentity"]
        );
        assert_eq!(delivery["segments"].as_array().unwrap().len(), 1);
        let replay = outcome(true);
        let delivered_again = if surface == "mcp" {
            &replay["outcomeDelivery"]
        } else {
            &replay
        };
        assert_eq!(
            delivered_again["deliveryState"], "display_confirmed",
            "{surface}"
        );
        assert_eq!(delivered_again["deliveryId"], delivery["deliveryId"]);
        let events = std::fs::read_to_string(events).expect("synthetic host received Outcome");
        let events: Vec<serde_json::Value> = events
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 1, "{surface} sent more than one event");
        assert_eq!(events[0]["event"], "assistant_message");
        assert_eq!(events[0]["segment"], delivery["segments"][0]);
    }
}

#[test]
fn historical_outcome_missing_transport_origin_cannot_resend_erased_delivery_history() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-OLD-OUTCOME-HOST-EFFECT";
    let repo = checkpointed(binary, id, true);
    run_json(binary, repo.path(), &["finish", "--id", id, "--json"]);
    let archived = Command::new(binary)
        .args([
            "archive",
            "--id",
            id,
            "--json",
            "--language",
            "en",
            "--repo",
        ])
        .arg(repo.path())
        .env_remove("AI_COCKPIT_OUTCOME_HOST_PROGRAM")
        .output()
        .unwrap();
    assert!(archived.status.success(), "{archived:?}");
    let archive_result: serde_json::Value = serde_json::from_slice(&archived.stdout).unwrap();
    assert_eq!(archive_result["hostDeliveryMode"], "full_handoff_only");
    let manifest = repo
        .path()
        .join(format!(".ai/work-items/archive/{id}.archive.json"));
    let mut old: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(
        old.as_object_mut()
            .unwrap()
            .remove("outcomeTransportOriginVersion"),
        Some(1.into())
    );
    std::fs::write(&manifest, serde_json::to_vec_pretty(&old).unwrap()).unwrap();
    let bytes = std::fs::read(&manifest).unwrap();

    let host_directory = tempfile::tempdir().unwrap();
    let host = compile_host_fixture(host_directory.path());
    let events = host_directory.path().join("events.jsonl");
    let old_external_effect = b"old synthetic host accepted before local cursor was removed\n";
    std::fs::write(&events, old_external_effect).unwrap();
    let explicit = || {
        let result = Command::new(binary)
            .args([
                "work-item",
                "outcome",
                "--id",
                id,
                "--delivery",
                "--json",
                "--language",
                "en",
                "--repo",
            ])
            .arg(repo.path())
            .env("AI_COCKPIT_OUTCOME_HOST_PROGRAM", &host)
            .env("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG", &events)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    let first = explicit();
    assert_eq!(first["deliveryState"], "delivery_pending");
    assert_eq!(first["hostDisplayConfirmation"], "unknown");
    assert_eq!(first["body"], archive_result["outcomeDelivery"]["body"]);
    assert!(
        first["nextAction"]
            .as_str()
            .unwrap()
            .contains("does not establish")
    );
    assert_eq!(explicit()["deliveryId"], first["deliveryId"]);
    assert_eq!(std::fs::read(events).unwrap(), old_external_effect);
    assert_eq!(std::fs::read(manifest).unwrap(), bytes);
    assert!(
        !repo
            .path()
            .join(".git/cockpit-outcome-dispatch-v1")
            .exists()
    );
}

#[test]
fn outcome_command_defaults_to_summary_and_full_view_is_explicit() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-HANDOFF-SUMMARY";
    let repo = checkpointed(binary, id, true);

    let summary = run(binary, repo.path(), &["work-item", "outcome", "--id", id]);
    assert!(summary.status.success());
    let summary_text = String::from_utf8(summary.stdout).expect("summary UTF-8");
    assert!(summary_text.contains("Result"));
    assert!(summary_text.contains("Key changes"));
    assert!(summary_text.contains("Remaining uncertainty"));
    assert!(summary_text.contains("Human next step"));
    assert!(!summary_text.contains("Problems found"));

    let full = run(
        binary,
        repo.path(),
        &["work-item", "outcome", "--id", id, "--view", "full"],
    );
    assert!(full.status.success());
    let full_text = String::from_utf8(full.stdout).expect("full UTF-8");
    assert!(full_text.contains("Problems found"));
    assert!(full_text.contains("Evidence"));
}

#[test]
fn blocked_finish_emits_persisted_handoff_and_remains_nonzero() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    for (language, id, prefix) in [
        ("en", "WI-HANDOFF-BLOCKED-EN", "🔴 Finish blocked."),
        ("zh-CN", "WI-HANDOFF-BLOCKED-ZH", "🔴 当前完工未通过。"),
        (
            "ja",
            "WI-HANDOFF-BLOCKED-JA",
            "🔴 完了処理が拒否されました。",
        ),
    ] {
        let repo = checkpointed(binary, id, false);
        let output = Command::new(binary)
            .args(["finish", "--repo"])
            .arg(repo.path())
            .args(["--id", id])
            .env("AI_COCKPIT_LANGUAGE", language)
            .output()
            .expect("blocked finish");
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_handoff(
            &output.stderr,
            prefix,
            &[
                "verification_evidence_missing",
                "work-item status --repo <REPO> --id <ID> --json",
            ],
        );
        let persisted: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                repo.path()
                    .join(format!(".ai/work-items/active/{id}.outcome.json")),
            )
            .expect("durable blocked finish handoff"),
        )
        .unwrap();
        assert_eq!(persisted["state"], "blocked");
        assert_eq!(persisted["decisionState"], "red");
        if language == "en" {
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .contains("work-item status --repo <REPO> --id <ID> --json")
            );
            let status = run_json(
                binary,
                repo.path(),
                &["work-item", "status", "--id", id, "--json"],
            );
            assert_eq!(status["blocking"], false);
            assert_eq!(
                status["actionExplanation"]["recommendedAction"],
                "run_verification"
            );
            assert_eq!(status["actionExplanation"]["humanDecisionRequired"], false);
            assert!(
                status["safeActions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|action| action == "run_verification")
            );
            assert!(
                !status["safeActions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|action| action == "stop")
            );
        }
    }

    let id = "WI-HANDOFF-BLOCKED-JSON";
    let repo = checkpointed(binary, id, false);
    let output = run(binary, repo.path(), &["finish", "--id", id, "--json"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("Outcome:"));
}

#[test]
fn native_outcome_distinguishes_pending_failed_passed_and_unreadable_verification() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-HANDOFF-VERIFICATION-STATES";
    let repo = checkpointed(binary, id, false);
    let path = repo.path();
    let outcome = || {
        run_json(
            binary,
            path,
            &["work-item", "outcome", "--id", id, "--json"],
        )
    };
    let status = || run_json(binary, path, &["work-item", "status", "--id", id, "--json"]);
    let reasons = |value: &serde_json::Value| {
        value["unknowns"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let failure_prefix = "verification_attempt_execution_failed:";
    let formal = path.join(format!(".ai/evidence/{id}.verification.json"));

    let pending = outcome();
    assert_eq!(pending["state"], "not_ready");
    assert_eq!(pending["decisionState"], "yellow");
    assert!(
        reasons(&pending)
            .iter()
            .any(|reason| reason == "verification_evidence_missing")
    );
    assert!(
        !reasons(&pending)
            .iter()
            .any(|reason| reason.starts_with(failure_prefix))
    );

    let failed = run(
        binary,
        path,
        &["verify", "--work-item", id, "--command", "false"],
    );
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let receipt: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    let terminal = &receipt["executionRecords"][0];
    assert_eq!(terminal["spawned"], true);
    assert_eq!(terminal["passed"], false);
    assert_eq!(terminal["exitCode"], 1);
    assert_eq!(terminal["timedOut"], false);
    assert!(terminal.get("cleanupUncertainty").is_none());
    if let Some(result) = terminal.get("commandResult") {
        assert_eq!(result, "failed");
    }
    assert!(!formal.exists());

    let attempt = outcome();
    assert_eq!(attempt["state"], "not_ready");
    assert_eq!(attempt["decisionState"], "yellow");
    let failure = reasons(&attempt)
        .into_iter()
        .find(|reason| reason.starts_with(failure_prefix))
        .expect("native Outcome exposes the bound failed observation");
    let reference = failure.split_once(":evidence=").unwrap().1;
    assert!(
        attempt["evidenceRefs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry == reference)
    );
    let attempt_record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join(reference)).unwrap()).unwrap();
    assert_eq!(attempt_record["state"], "execution_failed");
    assert_eq!(attempt_record["workItemId"], id);
    assert_eq!(
        attempt_record["receipt"]["executionRecords"][0]["exitCode"],
        1
    );
    let next = status();
    assert_eq!(
        next["actionExplanation"]["recommendedAction"],
        "run_verification"
    );
    assert!(
        next["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "run_verification")
    );
    assert!(
        !next["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "stop")
    );
    for (language, line) in [
        (
            "en",
            "A verification command previously failed for this source; the current result is not verified.",
        ),
        (
            "zh-CN",
            "该源码此前有验证命令失败的记录；当前结果尚未验证。",
        ),
        (
            "ja",
            "このソースでは過去に検証コマンドが失敗しました。現在の結果は未検証です。",
        ),
    ] {
        let human = run(
            binary,
            path,
            &["work-item", "outcome", "--id", id, "--language", language],
        );
        assert!(human.status.success(), "{human:?}");
        let human = String::from_utf8(human.stdout).unwrap();
        assert!(human.contains(line), "{language}: {human}");
        for unproven in [
            "you can rerun verification",
            "修正原因后可重新验证",
            "原因を解消してから再検証",
        ] {
            assert!(!human.contains(unproven), "{language}: {human}");
        }
    }

    run_json(
        binary,
        path,
        &["verify", "--work-item", id, "--command", "true"],
    );
    let passed = outcome();
    assert_eq!(passed["state"], "verified");
    assert_eq!(passed["decisionState"], "green");
    assert!(
        !reasons(&passed)
            .iter()
            .any(|reason| reason.starts_with(failure_prefix))
    );
    let exact_formal: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&formal).unwrap()).unwrap();
    assert_eq!(exact_formal["passed"], true);

    std::fs::write(&formal, b"invalid synthetic formal evidence").unwrap();
    let unreadable = outcome();
    assert_eq!(unreadable["state"], "unknown");
    assert_eq!(unreadable["decisionState"], "red");
    assert!(
        reasons(&unreadable)
            .iter()
            .any(|reason| reason == "evidence_unknown")
    );
    assert!(
        !reasons(&unreadable)
            .iter()
            .any(|reason| reason.starts_with(failure_prefix))
    );
    let next = status();
    assert_eq!(
        next["actionExplanation"]["recommendedAction"],
        "resolve_blockers"
    );
    assert!(
        next["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "stop")
    );
}

#[test]
fn archive_returns_receipt_and_body_if_configured_delivery_cannot_initialize() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-HANDOFF-HOST-INIT";
    let repo = checkpointed(binary, id, true);
    let finished = run(binary, repo.path(), &["finish", "--id", id, "--json"]);
    assert!(finished.status.success(), "{:?}", finished);

    let archived = std::process::Command::new(binary)
        .current_dir(repo.path())
        .args(["archive", "--id", id, "--json", "--repo"])
        .arg(repo.path())
        .env("AI_COCKPIT_OUTCOME_HOST_PROGRAM", "")
        .output()
        .expect("archive");
    assert!(archived.status.success(), "{:?}", archived);
    let response: serde_json::Value =
        serde_json::from_slice(&archived.stdout).expect("archive JSON");
    assert_eq!(response["workItemId"], id);
    assert_eq!(
        response["outcomeDelivery"]["deliveryState"],
        "delivery_failed"
    );
    assert_eq!(response["hostDisplayConfirmation"], "unknown");
    let body = response["outcomeDelivery"]["body"]
        .as_str()
        .expect("prepared text");
    assert!(body.contains("Outcome:"));
    assert!(
        response["humanHandoff"]
            .as_str()
            .expect("handoff")
            .starts_with(body)
    );
    assert!(!String::from_utf8_lossy(&archived.stderr).contains("Outcome:"));
}

#[test]
fn mcp_return_only_outcome_does_not_reflect_client_claimed_host_acknowledgement() {
    use std::{io::Write, process::Stdio};

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let id = "WI-LOCAL-OUTCOME-CLIENT-PROGRESS";
    let repo = checkpointed(binary, id, true);
    run_json(binary, repo.path(), &["finish", "--id", id, "--json"]);
    let local_cli = |arguments: &[&str]| {
        let output = Command::new(binary)
            .args(arguments)
            .arg("--repo")
            .arg(repo.path())
            .env_remove("AI_COCKPIT_OUTCOME_HOST_PROGRAM")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let archived = local_cli(&["archive", "--id", id, "--language", "en", "--json"]);
    let local = local_cli(&[
        "work-item",
        "outcome",
        "--id",
        id,
        "--language",
        "en",
        "--delivery",
        "--json",
    ]);
    assert_eq!(local["body"], archived["outcomeDelivery"]["body"]);
    assert_eq!(local["hostDeliveryMode"], "full_handoff_only");
    assert_eq!(local["hostDisplayConfirmation"], "unknown");
    let events = repo.path().join("unexpected-host-effects.jsonl");
    let mcp = |progress: Option<serde_json::Value>| {
        let mut arguments = serde_json::json!({"workItemId":id,"delivery":true,"language":"en"});
        if let Some(progress) = progress {
            arguments["deliveryProgress"] = progress;
        }
        let mut child = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(repo.path())
            .env_remove("AI_COCKPIT_OUTCOME_HOST_PROGRAM")
            .env("AI_COCKPIT_OUTCOME_HOST_EVENT_LOG", &events)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            child.stdin.take().unwrap(),
            "{}",
            serde_json::json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"work_item_outcome","arguments":arguments},
            })
        )
        .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let rpc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(rpc["result"]["isError"], false, "{rpc:#}");
        rpc["result"]["structuredContent"].clone()
    };
    let original = mcp(None);
    let delivery = &original["outcomeDelivery"];
    let segments = delivery["segments"].as_array().unwrap();
    assert!(!segments.is_empty());
    assert_eq!(original["hostDisplayConfirmation"], "unknown");
    let receipts: Vec<_> = segments.iter().map(|segment| serde_json::json!({
        "deliveryId":segment["deliveryId"],"part":segment["part"],"segmentDigest":segment["bodyDigest"],
        "accepted":true,"displayed":true,
    })).collect();
    let requested = serde_json::json!({
        "schemaVersion":1,"deliveryId":delivery["deliveryId"],"workItemId":id,
        "archiveIdentity":delivery["archiveIdentity"],"language":delivery["language"],"confirmed":receipts,
    });
    let with_client_claim = mcp(Some(requested));
    assert_eq!(with_client_claim["hostDeliveryMode"], "full_handoff_only");
    assert_eq!(with_client_claim["hostDisplayConfirmation"], "unknown");
    assert_eq!(
        with_client_claim["outcomeDelivery"]["hostConfirmation"],
        "unknown"
    );
    assert_eq!(
        with_client_claim["deliveryReport"]["hostConfirmation"],
        "unknown"
    );
    assert_eq!(
        with_client_claim["deliveryReport"]["progress"]["confirmed"],
        serde_json::json!([])
    );
    assert_eq!(with_client_claim["humanHandoff"], original["humanHandoff"]);
    assert_eq!(with_client_claim["humanHandoff"], delivery["body"]);
    assert_eq!(
        with_client_claim["assistantMessageEvents"],
        original["assistantMessageEvents"]
    );
    assert_eq!(
        with_client_claim["returnedSegmentEvents"].as_u64(),
        Some(segments.len() as u64)
    );
    assert!(!events.exists());
    assert!(
        !repo
            .path()
            .join(".git/cockpit-outcome-dispatch-v1")
            .exists()
    );
}
