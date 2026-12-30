//! Reopening evidence over stdio observes bytes only. No recovery is requested.
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;

use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Seek, Write},
    path::Path,
    process::Command,
    time::Duration,
};

const RELATIVE: &str = ".ai/evidence/reopen.json";
const PROTOCOL: &str = "2025-06-18";

fn assert_fixture(root: &Path, bytes: &[u8]) {
    for (parent, leaf) in [
        ("", ".ai"),
        (".ai", "evidence"),
        (".ai/evidence", "reopen.json"),
    ] {
        let mut entries = fs::read_dir(root.join(parent)).unwrap();
        let entry = entries.next().expect("fixture entry").unwrap();
        assert_eq!(entry.file_name(), std::ffi::OsStr::new(leaf));
        let kind = entry.file_type().unwrap();
        if leaf == "reopen.json" {
            assert!(kind.is_file());
        } else {
            assert!(kind.is_dir());
        }
        assert!(entries.next().is_none(), "unexpected entry under {parent}");
    }
    assert_eq!(fs::read(root.join(RELATIVE)).unwrap(), bytes);
}

fn requests(id: u64, address: Value) -> fs::File {
    // A finite input stream supplies EOF immediately after the single read.
    let mut input = tempfile::tempfile().unwrap();
    for message in [
        json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{
            "protocolVersion":PROTOCOL, "capabilities":{},
            "clientInfo":{"name":"evidence-reopen-fixture","version":"1"}
        }}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
            "params":{"name":"evidence_get","arguments":address}}),
    ] {
        writeln!(input, "{message}").unwrap();
    }
    input.rewind().unwrap();
    input
}

#[test]
fn fresh_mcp_processes_read_the_same_unknown_evidence_by_path_and_id() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    assert!(
        root.ancestors()
            .all(|p| !p.join(".git").try_exists().unwrap()),
        "temporary fixture must be outside a checkout"
    );
    let runtime = tempfile::tempdir().unwrap();
    let binary = pinned_fixture_cli::pin_fixture_cli(runtime.path());
    let binary_digest = Digest::sha256_bytes(&fs::read(&binary).unwrap()).to_string();
    let observation = json!({
        "marker":root.file_name().unwrap().to_str().unwrap(),
        "result":"unknown",
        "observations":[]
    });
    // Include formatting and a final newline in the raw file digest.
    let mut bytes = serde_json::to_vec_pretty(&observation).unwrap();
    bytes.push(b'\n');
    let expected = json!({
        "path":RELATIVE,
        "digest":Digest::sha256_bytes(&bytes).to_string(),
        "content":observation
    });
    fs::create_dir_all(root.join(".ai/evidence")).unwrap();
    fs::write(root.join(RELATIVE), &bytes).unwrap();

    for (id, address) in [
        (2_u64, json!({"path":RELATIVE})),
        (3, json!({"id":"reopen"})),
    ] {
        assert_fixture(&root, &bytes);
        let mut command = Command::new(&binary);
        command
            .arg("mcp")
            .arg("--repo")
            .arg(&root)
            .current_dir(runtime.path());
        let result = cockpit_agent::run_bounded_prepared_input(
            command,
            requests(id, address),
            Duration::from_secs(60),
            64 * 1024,
            16 * 1024,
        );
        assert_fixture(&root, &bytes);
        let output = result.expect("bounded MCP stdio session");
        assert!(
            output.status.success(),
            "session {id}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let frames: Vec<Value> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).expect("JSON-RPC frame"))
            .collect();
        assert_eq!(frames.len(), 2, "initialize and one evidence response");
        for (frame, request_id) in frames.iter().zip([1, id]) {
            assert_eq!(frame["jsonrpc"], "2.0");
            assert_eq!(frame["id"], request_id);
            assert!(frame.get("error").is_none(), "RPC error: {frame}");
        }
        let init = &frames[0]["result"];
        assert_eq!(init["protocolVersion"], PROTOCOL);
        assert_eq!(init["serverInfo"]["runtimeDigest"], binary_digest.as_str());
        let read = &frames[1]["result"];
        assert_eq!(read["isError"], false, "evidence response: {read}");
        assert_eq!(read["structuredContent"], expected);
        let text = read["content"][0]["text"].as_str().expect("evidence text");
        assert_eq!(serde_json::from_str::<Value>(text).unwrap(), expected);
        eprintln!("MCP read {id} exited successfully, runtime {binary_digest}");
    }
}
