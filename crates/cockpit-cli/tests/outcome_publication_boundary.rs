#![cfg(unix)]

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

const WI: &str = "WI-OUTCOME-PUBLICATION";
const DISJOINT: &str = "WI-OUTCOME-DISJOINT";

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn collect(path: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                collect(&entry.path(), out);
            } else if entry.file_type().unwrap().is_file() {
                out.insert(entry.path(), fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    collect(root, &mut out);
    out
}

fn outcome(root: &Path, id: &str, mcp: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    if !mcp {
        return command
            .args(["work-item", "outcome", "--id", id, "--json", "--repo"])
            .arg(root)
            .output()
            .unwrap();
    }
    let mut child = command
        .args(["mcp", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = serde_json::json!({
        "jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"work_item_outcome","arguments":{"workItemId":id}
        }
    });
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    child.wait_with_output().unwrap()
}

fn assert_refusal(output: &Output, mcp: bool, marker: &str) {
    if mcp {
        assert!(output.status.success(), "{output:?}");
        let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        assert!(
            reply["result"].get("structuredContent").is_none(),
            "{reply}"
        );
        assert!(reply.to_string().contains(marker), "{reply}");
    } else {
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(marker),
            "{output:?}"
        );
    }
}

fn install_committed_interruption(root: &Path, fence: &Path, lock: &Path) {
    let ai = root.join(".ai");
    let evidence = ai.join("evidence");
    let active = ai.join("work-items/active");
    fs::create_dir_all(&evidence).unwrap();
    let identity = |path: &Path| {
        let m = fs::metadata(path).unwrap();
        [m.dev(), m.ino()]
    };
    let binding = |path: &Path| {
        fs::read(path).ok().map(|bytes| {
            serde_json::json!({
                "bytes":bytes.len(),
                "digest":cockpit_core::Digest::sha256_bytes(&bytes)
            })
        })
    };
    let selected = evidence.join(format!(".{WI}.verification-selected"));
    fs::write(&selected, b"verification-record-v1").unwrap();
    fs::hard_link(&selected, fence).unwrap();
    let generation = serde_json::json!({
        "schema_version":1,"repository":cockpit_repository::repository_id(root).to_string(),
        "work_item":WI,"lock":identity(lock),"directories":[identity(&active),identity(&evidence)],
        "token":identity(fence),"contract":binding(&active.join(format!("{WI}.contract.json"))),
        "events":binding(&active.join(format!("{WI}.events.jsonl"))),
        "files":[
            binding(&evidence.join(format!("{WI}.verification.json"))),
            binding(&active.join(format!("{WI}.summary.json"))),
            binding(&active.join(format!("{WI}.outcome.json"))),
            binding(&active.join(format!("{WI}.task-report.json"))),
            binding(&active.join(format!("{WI}.task-report.md")))
        ]
    });
    assert!(!generation["contract"].is_null());
    let bytes = serde_json::to_vec(&generation).unwrap();
    for directory in [active, evidence] {
        fs::write(directory.join(format!(".{WI}.verification-result")), &bytes).unwrap();
    }
}

fn setup() -> (tempfile::TempDir, PathBuf, fs::File, PathBuf, PathBuf) {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "Outcome observation baseline",
    ]);
    cockpit_repository::attach(&root).unwrap();
    for (id, scope) in [(WI, "README.md"), (DISJOINT, "other.md")] {
        cockpit_repository::start_work_item_with_options(
            &root,
            id,
            "Observe Outcome",
            "Never recover verification from a plain lookup",
            &[scope.into()],
            &cockpit_repository::WorkItemStartOptions {
                authority: "authorized".into(),
                verification_commands: vec!["git diff --check".into()],
                ..Default::default()
            },
        )
        .unwrap();
    }
    let locks = root.join(".ai/locks");
    let lock = locks.join(format!("{WI}.lifecycle.lock"));
    let fence = locks.join(format!("{WI}.verification-pending"));
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock)
        .unwrap();
    (repo, root, writer, fence, lock)
}

#[test]
fn plain_outcome_cli_and_mcp_do_not_wait_for_a_live_writer() {
    let (_repo, root, writer, _, _) = setup();
    let ai = root.join(".ai");
    let before = files(&ai);
    let mut observed = Vec::new();
    for mcp in [false, true] {
        writer.lock().unwrap();
        observed.push(std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let (other_tx, other_rx) = std::sync::mpsc::channel();
            let root = &root;
            let child = scope.spawn(move || {
                let _ = tx.send(outcome(root, WI, mcp));
            });
            let sibling = scope.spawn(move || {
                let _ = other_tx.send(outcome(root, DISJOINT, mcp));
            });
            let observed = rx.recv_timeout(Duration::from_secs(5));
            let other = other_rx.recv_timeout(Duration::from_secs(5));
            let still_held = fs::File::open(ai.join("locks").join(format!("{WI}.lifecycle.lock")))
                .is_ok_and(|file| {
                    matches!(
                        file.try_lock_shared(),
                        Err(std::fs::TryLockError::WouldBlock)
                    )
                });
            writer.unlock().unwrap();
            child.join().unwrap();
            sibling.join().unwrap();
            assert!(
                still_held,
                "observation must not displace the original writer"
            );
            assert_observed(
                &other.expect("disjoint Outcome must still return"),
                DISJOINT,
                mcp,
            );
            observed
        }));
    }
    assert!(
        files(&ai) == before,
        "plain Outcome rewrote repository records"
    );
    for (mcp, result) in [false, true].into_iter().zip(observed) {
        let result = result.expect("plain Outcome must respond before the writer releases");
        assert_refusal(&result, mcp, "verification_publication_busy");
        assert_refusal(&result, mcp, "do not resend");
    }
}

#[test]
fn plain_outcome_cli_and_mcp_do_not_recover_a_retained_generation() {
    let (_repo, root, _writer, fence, lock) = setup();
    let ai = root.join(".ai");
    let clean = files(&ai);
    for mcp in [false, true] {
        let output = outcome(&root, WI, mcp);
        assert_observed(&output, WI, mcp);
        assert!(
            files(&ai) == clean,
            "committed Outcome query changed records"
        );
    }
    install_committed_interruption(&root, &fence, &lock);
    let pending = files(&ai);
    let preview = outcome(&root, WI, false);
    assert!(
        files(&ai) == pending,
        "plain CLI Outcome rewrote pending evidence"
    );
    assert_refusal(&preview, false, "verification_publication_pending");
    assert_refusal(&preview, false, "retained receipt");
    let preview = outcome(&root, WI, true);
    assert!(
        files(&ai) == pending,
        "plain MCP Outcome rewrote pending evidence"
    );
    assert_refusal(&preview, true, "verification_publication_pending");
    assert_refusal(&preview, true, "retained receipt");
}

fn assert_observed(output: &Output, id: &str, mcp: bool) {
    assert!(output.status.success(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    if mcp {
        assert_eq!(json["result"]["isError"], false, "{json}");
        assert_eq!(json["result"]["structuredContent"]["workItemId"], id);
    } else {
        assert_eq!(json["workItemId"], id);
    }
}

#[test]
fn plain_legacy_outcome_does_not_create_a_missing_lifecycle_lock() {
    let (_repo, root, writer, _, lock) = setup();
    drop(writer);
    fs::remove_file(&lock).unwrap();
    let ai = root.join(".ai");
    let before = files(&ai);
    for mcp in [false, true] {
        assert_observed(&outcome(&root, WI, mcp), WI, mcp);
        assert!(
            files(&ai) == before,
            "plain Outcome rewrote repository records"
        );
    }
    assert!(!lock.exists());
}
