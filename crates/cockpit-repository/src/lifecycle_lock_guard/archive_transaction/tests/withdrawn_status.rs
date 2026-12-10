use super::*;

#[test]
fn status_preserves_originals_and_reports_committed_archive_after_withdrawal() {
    let binary =
        std::env::var_os("COCKPIT_TEST_WITHDRAWN_ARCHIVE_STATUS_BINARY").map(PathBuf::from);
    let runtime = binary
        .as_deref()
        .map(adapter_runtime)
        .unwrap_or_else(runtime);
    let (directory, grant) = protected_archive_fixture_with_runtime(runtime.clone());
    let root = directory.path();
    child_with_runtime(root, "manifest", "protected-archive", Some(&runtime));
    let caller = protected_caller();
    crate::record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &serde_json::json!({"taskAuthorizationTermination": {
            "schemaVersion": 1,
            "grantId": grant,
            "decision": "withdrawn",
            "caller": caller,
            "reason": "Withdraw exact synthetic authority after the archive manifest was committed."
        }}),
        &runtime,
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let decisions = root.join(".ai/decisions");
    let evidence = root.join(".ai/evidence");
    let transaction = root.join(".ai/locks/.cockpit-transactions");
    let before =
        [&active, &archive, &decisions, &evidence, &transaction].map(|path| bytes_by_name(path));
    assert!(active.join(format!("{WI}.contract.json")).is_file());
    assert!(archive.join(format!("{WI}.archive.json")).is_file());
    let plan = transaction.join(format!(".{WI}.archive-publication.json"));
    let journal = fs::read(&plan).unwrap();
    for _ in 0..2 {
        let status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
        let wire = serde_json::to_value(&status).unwrap();
        assert_eq!(wire["taskAuthorization"]["state"], "withdrawn");
        assert_eq!(status.lifecycle_phase, "archived");
        assert_eq!(status.completion_domains["resourceCleanup"], "held");
        assert!(
            status
                .diagnostics
                .iter()
                .any(|d| d.contains("archive_committed_cleanup_authority_withdrawn"))
        );
        assert!(status.progress_facts["archiveCleanupDuplicatesRetained"] > 0);
        assert_eq!(status.safe_actions, ["refresh_status", "stop"]);
        assert_eq!(fs::read(&plan).unwrap(), journal);
        assert_eq!(
            [&active, &archive, &decisions, &evidence, &transaction]
                .map(|path| bytes_by_name(path)),
            before
        );
    }
    if let Some(binary) = binary {
        let whole = namespace_bytes(root);
        for payload in adapter_responses(&binary, root) {
            assert_eq!(payload["lifecyclePhase"], "archived", "{payload}");
            assert_eq!(
                payload["taskAuthorization"]["state"], "withdrawn",
                "{payload}"
            );
            assert_eq!(
                payload["completionDomains"]["resourceCleanup"], "held",
                "{payload}"
            );
            assert_eq!(
                payload["safeActions"],
                serde_json::json!(["refresh_status", "stop"]),
                "{payload}"
            );
            assert!(
                payload["diagnostics"]
                    .to_string()
                    .contains("archive_committed_cleanup_authority_withdrawn"),
                "{payload}"
            );
        }
        assert_eq!(namespace_bytes(root), whole);
    }
    let archived_summary = archive.join(format!("{WI}.summary.json"));
    let summary = fs::read(&archived_summary).unwrap();
    let mut changed = summary.clone();
    changed.push(b' ');
    fs::write(&archived_summary, &changed).unwrap();
    let error = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime)
        .expect_err("unbound archive cannot be projected as committed");
    assert!(
        error.to_string().contains("archive_cleanup_unconfirmed"),
        "{error}"
    );
    assert_eq!(fs::read(&archived_summary).unwrap(), changed);
    assert_eq!(fs::read(&plan).unwrap(), journal);
    assert_eq!(bytes_by_name(&active), before[0]);
    assert_eq!(bytes_by_name(&decisions), before[2]);
    assert_eq!(bytes_by_name(&evidence), before[3]);
}

pub(super) fn adapter_runtime(binary: &Path) -> RuntimeContext {
    let probe = archive_fixture_repository();
    let output = Command::new(binary)
        .args(["inspect", "--repo"])
        .arg(probe.path())
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

pub(super) fn namespace_bytes(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn collect(directory: &Path, out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                collect(&path, out);
            } else if entry.file_type().unwrap().is_file() {
                out.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    let mut bytes = std::collections::BTreeMap::new();
    collect(root, &mut bytes);
    bytes
}

pub(super) fn adapter_responses(binary: &Path, root: &Path) -> [serde_json::Value; 2] {
    use std::{io::Write, process::Stdio};

    let cli = Command::new(binary)
        .args(["work-item", "status", "--id", WI, "--json", "--repo"])
        .arg(root)
        .output()
        .unwrap();
    assert!(cli.status.success(), "{cli:?}");
    let mut mcp = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "work_item_status", "arguments": {"workItemId": WI}}
    });
    writeln!(mcp.stdin.take().unwrap(), "{request}").unwrap();
    let mcp = mcp.wait_with_output().unwrap();
    assert!(mcp.status.success(), "{mcp:?}");
    let response: serde_json::Value = serde_json::from_slice(&mcp.stdout).unwrap();
    assert_ne!(response["result"]["isError"], true, "{response}");
    [
        serde_json::from_slice(&cli.stdout).unwrap(),
        response["result"]["structuredContent"].clone(),
    ]
}
