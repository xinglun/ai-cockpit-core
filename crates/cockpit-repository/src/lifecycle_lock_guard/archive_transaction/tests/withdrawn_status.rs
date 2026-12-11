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
    let canonical_root = fs::canonicalize(directory.path()).unwrap();
    let root = canonical_root.as_path();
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
        assert_eq!(status.completion_domains["closure"], "open");
        assert_eq!(status.completion_domains["archiveJournalCleanup"], "held");
        assert!(status.blocking);
        assert_eq!(status.safe_actions, ["read_outcome", "refresh_status"]);
        assert_eq!(
            status
                .action_explanation
                .as_ref()
                .and_then(|explanation| explanation.recommended_action.as_deref()),
            Some("read_outcome")
        );
        assert_eq!(fs::read(&plan).unwrap(), journal);
        assert_eq!(
            [&active, &archive, &decisions, &evidence, &transaction]
                .map(|path| bytes_by_name(path)),
            before
        );
    }
    if let Some(binary) = binary.as_deref() {
        let whole = namespace_bytes(root);
        for payload in adapter_responses(binary, root) {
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
                serde_json::json!(["read_outcome", "refresh_status"]),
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
    let close_path = decisions.join(format!("{WI}.close.json"));
    let final_report = read_json(&archive.join(format!("{WI}.task-report.json"))).unwrap();
    let close = serde_json::json!({
        "schemaVersion":1,"workItemId":WI,"repositoryId":crate::repository_id(root),
        "state":"closed","decisionState":"confirmed","humanDecision":"approved",
        "finalReportDigest":cockpit_protocol::digest_json(&final_report).unwrap(),
        "usageCutoff":final_report["usage"]["cutoff"],
        "finalReport":final_report,
        "structuredDecision":{
            "decision":"approved","actor":"human:fixture","authoritySource":"fixture:approved-existing-close",
            "reason":"An independently confirmed synthetic historical close.","decidedAt":"2026-12-11T00:00:00Z",
            "evidenceRefs":[],"policyRefs":[],"resumeCondition":null
        }
    });
    let mut foreign_close = close.clone();
    foreign_close["workItemId"] = serde_json::json!("WI-FOREIGN-CLOSE");
    fs::write(&close_path, serde_json::to_vec(&foreign_close).unwrap()).unwrap();
    let foreign_status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
    assert_eq!(foreign_status.lifecycle_phase, "archived");
    assert_eq!(foreign_status.completion_domains["closure"], "open");
    assert!(foreign_status.blocking);
    let mut corrupt_close = close.clone();
    corrupt_close["finalReportDigest"] = serde_json::json!(Digest::sha256_bytes(b"wrong report"));
    fs::write(&close_path, serde_json::to_vec(&corrupt_close).unwrap()).unwrap();
    let corrupt_status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
    assert_eq!(corrupt_status.lifecycle_phase, "archived");
    assert_eq!(corrupt_status.completion_domains["closure"], "open");
    assert!(corrupt_status.blocking);
    fs::write(&close_path, serde_json::to_vec(&close).unwrap()).unwrap();
    assert!(crate::usage::validate_existing_frozen_usage_and_report(root, WI).is_ok());
    assert!(
        crate::historical_compatibility::close_decision_is_valid_for_status(
            root,
            WI,
            &crate::repository_id(root).to_string(),
        )
    );
    let closed_before = namespace_bytes(root);
    let closed_status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
    assert_eq!(closed_status.lifecycle_phase, "closed");
    assert_eq!(closed_status.completion_domains["closure"], "closed");
    assert_eq!(
        closed_status.completion_domains["archiveJournalCleanup"],
        "held"
    );
    assert!(!closed_status.blocking);
    assert_eq!(
        closed_status.safe_actions,
        ["read_outcome", "refresh_status"]
    );
    if let Some(binary) = binary.as_deref() {
        for payload in adapter_responses(binary, root) {
            assert_eq!(payload["lifecyclePhase"], "closed", "{payload}");
            assert_eq!(
                payload["completionDomains"]["closure"], "closed",
                "{payload}"
            );
            assert_eq!(
                payload["completionDomains"]["archiveJournalCleanup"], "held",
                "{payload}"
            );
            assert_eq!(payload["blocking"], false, "{payload}");
            assert_eq!(
                payload["safeActions"],
                serde_json::json!(["read_outcome", "refresh_status"]),
                "{payload}"
            );
        }
    }
    if let Some(binary) = binary.as_deref() {
        for outcome in adapter_read_responses(binary, root, "outcome", "work_item_outcome") {
            assert!(outcome.is_object(), "{outcome}");
        }
    }
    assert_eq!(namespace_bytes(root), closed_before);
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
    let mut expected_closed_decisions = before[2].clone();
    expected_closed_decisions.insert(
        format!("{WI}.close.json").into(),
        serde_json::to_vec(&close).unwrap(),
    );
    assert_eq!(bytes_by_name(&decisions), expected_closed_decisions);
    assert_eq!(bytes_by_name(&evidence), before[3]);
    fs::write(&archived_summary, summary).unwrap();
    let independent = "WI-INDEPENDENT-ARCHIVE-CLEANUP";
    start_work_item_with_options(
        root,
        independent,
        "Observe an independent synthetic Work Item",
        "Leave the withdrawn cleanup isolated",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["original archive remains untouched".into()],
            verification_commands: vec!["git diff --check".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .unwrap();
    let status =
        crate::work_item_status_snapshot_with_runtime(root, independent, &runtime).unwrap();
    assert_ne!(status.lifecycle_phase, "closed");
    assert!(
        !status
            .blockers
            .iter()
            .any(|blocker| blocker == "archive_committed_cleanup_authority_withdrawn")
    );
    assert_eq!(fs::read(&plan).unwrap(), journal);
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
    adapter_read_responses(binary, root, "status", "work_item_status")
}

fn adapter_read_responses(
    binary: &Path,
    root: &Path,
    cli_operation: &str,
    mcp_name: &str,
) -> [serde_json::Value; 2] {
    use std::{io::Write, process::Stdio};

    let cli = Command::new(binary)
        .args(["work-item", cli_operation, "--id", WI, "--json", "--repo"])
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
        "params": {"name": mcp_name, "arguments": {"workItemId": WI}}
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
