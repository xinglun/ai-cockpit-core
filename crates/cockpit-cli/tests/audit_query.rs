use cockpit_core::Digest;
use cockpit_protocol::{RuntimeContext, UsageRecordRequest, UsageSourceKind, UsageUnit};
use sha2::{Digest as _, Sha256};
use std::{fs, process::Command};

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("repository");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root.path())
            .status()
            .expect("git init")
            .success()
    );
    cockpit_repository::attach(root.path()).expect("attach");
    cockpit_repository::start_work_item_with_options(
        root.path(),
        "WI-AUDIT-CLI",
        "audit",
        "query",
        &[".ai/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    root
}

fn runtime(binary: &str) -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: format!(
            "sha256:{}",
            hex::encode(Sha256::digest(fs::read(binary).expect("binary")))
        )
        .parse()
        .expect("digest"),
    }
}

#[test]
fn cli_and_mcp_audit_query_share_filtered_page_and_discovery() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = fixture();
    let cli = Command::new(binary)
        .args([
            "audit",
            "query",
            "--repo",
            root.path().to_str().expect("repo"),
            "--work-item-id",
            "WI-AUDIT-CLI",
            "--event-type",
            "work_item_started",
            "--limit",
            "1",
            "--display-timezone",
            "Asia/Tokyo",
        ])
        .output()
        .expect("CLI query");
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_page: serde_json::Value = serde_json::from_slice(&cli.stdout).expect("CLI JSON");
    assert_eq!(cli_page["returnedCount"], 1);
    assert_eq!(cli_page["items"][0]["eventType"], "work_item_started");
    let mcp = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"audit_query","arguments":{
                    "workItemId":"WI-AUDIT-CLI", "eventType":"work_item_started",
                    "limit":1,"displayTimezone":"Asia/Tokyo"
                }
            }
        }),
        root.path(),
        &runtime(binary),
    );
    assert!(mcp.get("error").is_none(), "{mcp}");
    let content = mcp["result"]["content"][0]["text"]
        .as_str()
        .expect("MCP text");
    let mcp_page: serde_json::Value = serde_json::from_str(content).expect("MCP page");
    assert_eq!(mcp_page["items"], cli_page["items"]);
    assert_eq!(mcp_page["filters"], cli_page["filters"]);
    let list = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        root.path(),
        &runtime(binary),
    );
    let tools = list["result"]["tools"].as_array().expect("tools");
    let tool = tools
        .iter()
        .find(|tool| tool["name"] == "audit_query")
        .expect("audit query discovery");
    assert!(tool["inputSchema"]["properties"]["displayTimezone"].is_object());
    let invalid = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"audit_query","arguments":{"limit":0}
        }}),
        root.path(),
        &runtime(binary),
    );
    assert_eq!(invalid["result"]["isError"], true);
    let interface = Command::new(binary)
        .args([
            "capability",
            "show",
            "--repo",
            root.path().to_str().expect("repo"),
            "--surface",
            "audit-query",
        ])
        .output()
        .expect("interface description");
    assert!(
        interface.status.success(),
        "{}",
        String::from_utf8_lossy(&interface.stderr)
    );
    let description: serde_json::Value =
        serde_json::from_slice(&interface.stdout).expect("description JSON");
    assert_eq!(description["name"], "audit-query");
}

#[test]
fn cli_and_mcp_share_combined_filters_and_bound_cursor_pages() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = fixture();
    let source = root.path().join(".ai/evidence/audit-source.json");
    fs::write(&source, b"{}\n").expect("usage source");
    let mut request = UsageRecordRequest {
        schema_version: 1,
        repository_id: cockpit_repository::repository_id(root.path()).to_string(),
        work_item_id: "WI-AUDIT-CLI".into(),
        source_event_id: "turn-1".into(),
        source_kind: UsageSourceKind::AgentDeclared,
        actor: Some("agent:test".into()),
        configured_model: Some("configured-model".into()),
        reported_model: Some("reported-model".into()),
        role: "implementer".into(),
        phase: "implementation".into(),
        unit: UsageUnit::Turn,
        input_tokens: Some(4),
        output_tokens: None,
        cached_input_tokens: None,
        reasoning_tokens: None,
        source_observed_at: None,
        evidence_ref: ".ai/evidence/audit-source.json".into(),
        evidence_digest: Digest::sha256_bytes(b"{}\n"),
    };
    let first = cockpit_repository::record_work_item_usage(root.path(), &request, &runtime(binary))
        .expect("first usage");
    request.source_event_id = "turn-2".into();
    request.input_tokens = Some(5);
    cockpit_repository::record_work_item_usage(root.path(), &request, &runtime(binary))
        .expect("second usage");
    let from = first.received_at;
    let query = |cursor: Option<&str>| {
        let mut args = vec![
            "--repo",
            root.path().to_str().expect("repo"),
            "--work-item-id",
            "WI-AUDIT-CLI",
            "--event-type",
            "usage_recorded",
            "--reported-model",
            "reported-model",
            "--actor",
            "agent:test",
            "--from",
            from.as_str(),
            "--to",
            "2999-01-01T00:00:00Z",
            "--limit",
            "1",
        ];
        if let Some(cursor) = cursor {
            args.extend(["--cursor", cursor]);
        }
        let cli = Command::new(binary)
            .args(["audit", "query"])
            .args(&args)
            .output()
            .expect("CLI query");
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        let cli: serde_json::Value = serde_json::from_slice(&cli.stdout).expect("CLI page");
        let mut arguments = serde_json::json!({
            "workItemId":"WI-AUDIT-CLI", "eventType":"usage_recorded",
            "reportedModel":"reported-model", "actor":"agent:test",
            "from":from, "to":"2999-01-01T00:00:00Z", "limit":1
        });
        if let Some(cursor) = cursor {
            arguments["cursor"] = cursor.into();
        }
        let mcp = cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"audit_query","arguments":arguments
            }}),
            root.path(),
            &runtime(binary),
        );
        assert!(mcp.get("error").is_none(), "{mcp}");
        let mcp: serde_json::Value = serde_json::from_str(
            mcp["result"]["content"][0]["text"]
                .as_str()
                .expect("MCP text"),
        )
        .expect("MCP page");
        assert_eq!(mcp["items"], cli["items"]);
        assert_eq!(mcp["filters"], cli["filters"]);
        assert_eq!(mcp["coverage"], cli["coverage"]);
        assert_eq!(mcp["sourceSnapshotDigest"], cli["sourceSnapshotDigest"]);
        assert_eq!(mcp["pageUsageSubtotals"], cli["pageUsageSubtotals"]);

        let export = Command::new(binary)
            .args(["audit", "export"])
            .args(&args)
            .output()
            .expect("stdout-only filtered audit export");
        assert!(
            export.status.success(),
            "{}",
            String::from_utf8_lossy(&export.stderr)
        );
        let export: serde_json::Value =
            serde_json::from_slice(&export.stdout).expect("filtered export page");
        assert_eq!(export["items"], cli["items"]);
        assert_eq!(export["sourceSnapshotDigest"], cli["sourceSnapshotDigest"]);
        assert_eq!(export["pageUsageSubtotals"], cli["pageUsageSubtotals"]);
        (cli, mcp)
    };
    let assert_subtotal = |page: &serde_json::Value, tokens: u64| {
        let subtotals = page["pageUsageSubtotals"]
            .as_array()
            .expect("subtotal array");
        assert_eq!(subtotals.len(), 1);
        let subtotal = &subtotals[0];
        assert_eq!(subtotal["reportedModel"], "reported-model");
        assert_eq!(
            subtotal["configuredModels"],
            serde_json::json!(["configured-model"])
        );
        assert_eq!(subtotal["recordCount"], 1);
        assert_eq!(subtotal["counts"]["inputTokens"], tokens);
    };
    let (first_cli, _) = query(None);
    assert_eq!(first_cli["returnedCount"], 1);
    assert_eq!(first_cli["truncated"], true);
    assert_eq!(first_cli["pageUsageTotals"]["inputTokens"], 4);
    assert_subtotal(&first_cli, 4);
    let cursor = first_cli["nextCursor"].as_str().expect("next cursor");
    let (second_cli, _) = query(Some(cursor));
    assert_eq!(second_cli["returnedCount"], 1);
    assert_eq!(second_cli["truncated"], false);
    assert_eq!(second_cli["pageUsageTotals"]["inputTokens"], 5);
    assert_subtotal(&second_cli, 5);
}

#[test]
fn audit_export_observation_preserves_filtered_and_legacy_wire() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = fixture();
    let repo = root.path().to_str().expect("repo");
    let filtered = Command::new(binary)
        .args([
            "audit",
            "export",
            "--repo",
            repo,
            "--event-type",
            "work_item_started",
            "--limit",
            "1",
        ])
        .output()
        .expect("filtered export");
    assert!(
        filtered.status.success(),
        "{}",
        String::from_utf8_lossy(&filtered.stderr)
    );
    let page: serde_json::Value = serde_json::from_slice(&filtered.stdout).expect("filtered JSON");
    assert_eq!(page["returnedCount"], 1);
    let legacy = Command::new(binary)
        .args(["audit", "export", "--repo", repo])
        .output()
        .expect("legacy export");
    assert!(
        legacy.status.success(),
        "{}",
        String::from_utf8_lossy(&legacy.stderr)
    );
    let old: serde_json::Value = serde_json::from_slice(&legacy.stdout).expect("legacy JSON");
    assert_eq!(old["schemaVersion"], 1);
    assert!(old.get("exportDigest").is_some());
    assert!(old.get("sourceSnapshotDigest").is_none());
}

#[test]
fn audit_file_export_without_destination_authority_denies_before_reads_and_writes() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = fixture();
    let sink = tempfile::tempdir().expect("synthetic destination");
    let existing = sink.path().join("existing.json");
    let absent = sink.path().join("not-created/audit.json");
    fs::write(&existing, b"inert-existing-export").unwrap();
    let invalid_source = root
        .path()
        .join(".ai/evidence/WI-INVALID.verification.json");
    fs::write(&invalid_source, b"inert-malformed-audit-evidence").unwrap();
    for (output, with_caller) in [(&existing, true), (&absent, false)] {
        let mut command = Command::new(binary);
        if with_caller {
            command
                .arg("--task-caller")
                .arg(root.path().join("unread-task-caller.json"));
        }
        let denied = command
            .args(["audit", "export", "--repo"])
            .arg(root.path())
            .arg("--output")
            .arg(output)
            .output()
            .unwrap();
        assert!(!denied.status.success(), "{denied:?}");
        assert!(
            denied.stdout.is_empty(),
            "a denied file request must not fall back to stdout"
        );
        assert!(
            String::from_utf8_lossy(&denied.stderr).contains("enforcement_unavailable"),
            "{denied:?}"
        );
    }
    assert_eq!(fs::read(&existing).unwrap(), b"inert-existing-export");
    assert!(!absent.parent().unwrap().exists());
    assert_eq!(
        fs::read(&invalid_source).unwrap(),
        b"inert-malformed-audit-evidence"
    );
}

#[test]
fn audit_help_and_mcp_initialize_expose_only_public_query_surface() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    for args in [
        vec!["--help"],
        vec!["audit", "--help"],
        vec!["audit", "query", "--help"],
        vec!["audit", "export", "--help"],
    ] {
        let output = Command::new(binary).args(&args).output().expect("help");
        assert!(output.status.success(), "{args:?}");
        let text = String::from_utf8(output.stdout).expect("help text");
        assert!(!text.contains("__composition-supervisor"), "{args:?}");
        if args.len() == 3 {
            for flag in [
                "--from",
                "--to",
                "--reported-model",
                "--cursor",
                "--display-timezone",
            ] {
                assert!(text.contains(flag), "{args:?}: {flag}");
            }
        }
    }
    let root = fixture();
    let init = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":3,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"audit-test","version":"1"}}}),
        root.path(),
        &runtime(binary),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "ai-cockpit");
}
