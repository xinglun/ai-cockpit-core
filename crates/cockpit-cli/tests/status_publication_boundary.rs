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

const WI: &str = "WI-STATUS-PUBLICATION";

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

fn status(root: &Path, mcp: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    if !mcp {
        return command
            .args(["work-item", "status", "--id", WI, "--json", "--repo"])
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
            "name":"work_item_status","arguments":{"workItemId":WI}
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

#[test]
fn public_status_preserves_interrupted_verification_in_cli_and_mcp() {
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
        "status publication baseline",
    ]);
    cockpit_repository::attach(&root).unwrap();
    cockpit_repository::start_work_item_with_options(
        &root,
        WI,
        "Observe verification",
        "Preserve interrupted generation",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            verification_commands: vec!["git diff --check".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let ai = root.join(".ai");
    let locks = ai.join("locks");
    let lock = locks.join(format!("{WI}.lifecycle.lock"));
    let fence = locks.join(format!("{WI}.verification-pending"));
    fs::create_dir_all(&locks).unwrap();
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock)
        .unwrap();
    let committed = files(&ai);
    for mcp in [false, true] {
        let result = status(&root, mcp);
        assert!(result.status.success(), "{result:?}");
        let reply: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        if mcp {
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            assert_eq!(
                reply["result"]["structuredContent"]["workItemId"], WI,
                "{reply}"
            );
        } else {
            assert_eq!(reply["workItemId"], WI, "{reply}");
        }
        assert_eq!(files(&ai), committed);
    }
    install_committed_interruption(&root, &fence, &lock);
    let journal = files(&ai);
    for mcp in [false, true] {
        let result = status(&root, mcp);
        assert_eq!(
            files(&ai),
            journal,
            "public status changed the durable journal: {result:?}"
        );
        assert_refusal(&result, mcp, "verification_publication_pending");
        assert_refusal(&result, mcp, "resume the exact original");
    }
    writer.lock().unwrap();
    for mcp in [false, true] {
        let observed = std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let root = &root;
            let child = scope.spawn(move || tx.send(status(root, mcp)).unwrap());
            let observed = rx.recv_timeout(Duration::from_secs(5));
            writer.unlock().unwrap();
            child.join().unwrap();
            observed.expect("status must respond before the writer unlocks")
        });
        assert_refusal(&observed, mcp, "verification_publication_busy");
        assert_eq!(files(&ai), journal);
        writer.lock().unwrap();
    }
    writer.unlock().unwrap();
}
