use cockpit_core::Digest;
use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext};
use cockpit_repository::{record_work_item_governance_controls_with_runtime, repository_id};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
};

pub(super) const WORK_ITEM_ID: &str = "WI-CLI-AMEND-PARITY";

pub(super) fn git(root: &Path, args: &[&str]) {
    let output = git_output(root, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) fn git_output(root: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "maintenance.autoDetach=false",
            "-c",
            "gc.autoDetach=false",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .expect("git command")
}

pub(super) fn candidate_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ai-cockpit"))
}

pub(super) fn assert_success(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) fn candidate_runtime() -> RuntimeContext {
    static RUNTIME: OnceLock<RuntimeContext> = OnceLock::new();
    RUNTIME
        .get_or_init(|| RuntimeContext {
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: PROTOCOL_VERSION,
            runtime_digest: Digest::sha256_bytes(
                &fs::read(candidate_binary()).expect("read candidate executable"),
            ),
        })
        .clone()
}

pub(super) fn confirm_current_fixture_preflight(root: &Path) {
    let active = root.join(".ai/work-items/active");
    let contract: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{WORK_ITEM_ID}.contract.json"))).expect("Contract"),
    )
    .expect("Contract JSON");
    let summary: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{WORK_ITEM_ID}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    record_work_item_governance_controls_with_runtime(
        root,
        WORK_ITEM_ID,
        &json!({"decisionEvidence": {
            "schemaVersion": 1,
            "decisionId": "contract-preflight-review",
            "decision": "confirm_review",
            "workItemId": WORK_ITEM_ID,
            "repositoryId": repository_id(root),
            "contractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": "2026-10-19T00:00:00Z",
            "recordedBy": "human:isolated-test-fixture",
            "reason": "synthetic adapter test review for the exact current Contract"
        }}),
        &candidate_runtime(),
    )
    .expect("record exact synthetic Contract review");
}

pub(super) fn retained_cli(root: &Path, args: &[&str]) -> Output {
    retained_command(root, args)
        .output()
        .expect("retained-history fixture CLI")
}

pub(super) fn retained_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(candidate_binary());
    command
        .args(args)
        .arg("--repo")
        .arg(root)
        .current_dir(root)
        .env("CARGO_TARGET_DIR", root.join(".ai/fixture-target"))
        .env("CARGO_BUILD_JOBS", "1")
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_NET_OFFLINE", "true");
    command
}

pub(super) fn retained_document(root: &Path, suffix: &str) -> Value {
    serde_json::from_slice(
        &fs::read(root.join(format!(
            ".ai/work-items/active/{WORK_ITEM_ID}.{suffix}.json"
        )))
        .expect("native fixture document"),
    )
    .expect("native fixture JSON")
}

pub(super) fn mcp_call(
    root: &Path,
    runtime: &RuntimeContext,
    name: &str,
    arguments: Value,
) -> Value {
    cockpit_mcp::handle_request_for_repo(
        &json!({
            "jsonrpc":"2.0",
            "id":1,
            "method":"tools/call",
            "params":{"name":name,"arguments":arguments}
        }),
        root,
        runtime,
    )
}
