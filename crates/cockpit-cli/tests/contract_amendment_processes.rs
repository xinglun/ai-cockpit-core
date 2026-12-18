use cockpit_core::Digest;
use cockpit_protocol::{
    CONTRACT_AMENDMENT_SCHEMA_VERSION, ContractAmendmentChange, ContractAmendmentOperation,
    ContractAmendmentRequest, PROTOCOL_VERSION, RuntimeContext,
};
use cockpit_repository::{
    WorkItemStartOptions, attach, record_recovery_decision,
    record_work_item_governance_controls_with_runtime, repository_id, start_work_item_with_options,
};
use serde_json::{Value, json};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "contract_amendment_processes/process_fixtures.rs"]
mod process_fixtures;
use process_fixtures::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FixturePermissions {
    #[cfg(not(unix))]
    readonly: bool,
    #[cfg(unix)]
    mode: u32,
}

impl FixturePermissions {
    fn read(path: &Path) -> Self {
        let permissions = fs::metadata(path).expect("fixture metadata").permissions();
        Self {
            #[cfg(not(unix))]
            readonly: permissions.readonly(),
            #[cfg(unix)]
            mode: permissions.mode(),
        }
    }

    fn apply(&self, path: &Path) {
        #[cfg(unix)]
        let permissions = fs::Permissions::from_mode(self.mode);
        #[cfg(not(unix))]
        let permissions = {
            let mut permissions = fs::metadata(path)
                .expect("fixture metadata before permission restore")
                .permissions();
            permissions.set_readonly(self.readonly);
            permissions
        };
        fs::set_permissions(path, permissions).expect("restore fixture permissions");
    }

    fn make_writable(path: &Path, _is_directory: bool) {
        let mut permissions = fs::metadata(path)
            .expect("fixture metadata before removal")
            .permissions();
        #[cfg(unix)]
        {
            let minimum = if _is_directory { 0o700 } else { 0o600 };
            permissions.set_mode(permissions.mode() | minimum);
        }
        #[cfg(not(unix))]
        {
            #[cfg_attr(
                windows,
                expect(
                    clippy::permissions_set_readonly_false,
                    reason = "On Windows this clears FILE_ATTRIBUTE_READONLY; Unix uses owner-only mode bits above."
                )
            )]
            permissions.set_readonly(false);
        }
        fs::set_permissions(path, permissions).expect("make fixture entry removable");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FixtureNode {
    Directory,
    File(Vec<u8>),
    Symlink { target: PathBuf, directory: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FixtureEntry {
    relative_path: PathBuf,
    node: FixtureNode,
    permissions: Option<FixturePermissions>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FixtureTreeSnapshot {
    root_permissions: FixturePermissions,
    entries: Vec<FixtureEntry>,
}

impl FixtureTreeSnapshot {
    fn capture(root: &Path) -> Self {
        fn walk(root: &Path, current: &Path, entries: &mut Vec<FixtureEntry>) {
            let mut children: Vec<_> = fs::read_dir(current)
                .expect("read fixture directory")
                .map(|entry| entry.expect("fixture directory entry").path())
                .collect();
            children.sort();
            for path in children {
                let relative_path = path
                    .strip_prefix(root)
                    .expect("fixture child stays beneath root")
                    .to_path_buf();
                let metadata = fs::symlink_metadata(&path).expect("fixture entry metadata");
                let (node, permissions) = if metadata.file_type().is_symlink() {
                    let directory = fs::metadata(&path)
                        .map(|target| target.is_dir())
                        .unwrap_or(false);
                    (
                        FixtureNode::Symlink {
                            target: fs::read_link(&path).expect("fixture symlink target"),
                            directory,
                        },
                        None,
                    )
                } else if metadata.is_dir() {
                    let permissions = FixturePermissions::read(&path);
                    walk(root, &path, entries);
                    (FixtureNode::Directory, Some(permissions))
                } else if metadata.is_file() {
                    (
                        FixtureNode::File(fs::read(&path).expect("fixture file bytes")),
                        Some(FixturePermissions::read(&path)),
                    )
                } else {
                    panic!("unsupported fixture entry type: {}", path.display());
                };
                entries.push(FixtureEntry {
                    relative_path,
                    node,
                    permissions,
                });
            }
        }

        let mut entries = Vec::new();
        walk(root, root, &mut entries);
        entries.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
        Self {
            root_permissions: FixturePermissions::read(root),
            entries,
        }
    }

    fn restore(&self, root: &Path) {
        fn clear(path: &Path) {
            let children: Vec<_> = fs::read_dir(path)
                .expect("read fixture directory before restore")
                .map(|entry| entry.expect("fixture directory entry").path())
                .collect();
            for child in children {
                let metadata = fs::symlink_metadata(&child).expect("fixture entry metadata");
                if metadata.file_type().is_symlink() {
                    #[cfg(windows)]
                    {
                        if fs::metadata(&child)
                            .map(|target| target.is_dir())
                            .unwrap_or(false)
                        {
                            fs::remove_dir(&child).expect("remove fixture directory symlink");
                        } else {
                            fs::remove_file(&child).expect("remove fixture file symlink");
                        }
                    }
                    #[cfg(not(windows))]
                    fs::remove_file(&child).expect("remove fixture symlink");
                } else if metadata.is_dir() {
                    FixturePermissions::make_writable(&child, true);
                    clear(&child);
                    fs::remove_dir(&child).expect("remove fixture directory");
                } else {
                    FixturePermissions::make_writable(&child, false);
                    fs::remove_file(&child).expect("remove fixture file");
                }
            }
        }

        FixturePermissions::make_writable(root, true);
        clear(root);

        let mut directories: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.node == FixtureNode::Directory)
            .collect();
        directories.sort_by_key(|entry| entry.relative_path.components().count());
        for entry in &directories {
            fs::create_dir(root.join(&entry.relative_path)).expect("restore fixture directory");
        }

        for entry in &self.entries {
            let path = root.join(&entry.relative_path);
            match &entry.node {
                FixtureNode::Directory => {}
                FixtureNode::File(bytes) => {
                    fs::write(&path, bytes).expect("restore fixture file bytes");
                    entry
                        .permissions
                        .as_ref()
                        .expect("file permissions")
                        .apply(&path);
                }
                FixtureNode::Symlink { target, directory } => {
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(target, &path).expect("restore fixture symlink");
                    #[cfg(windows)]
                    if *directory {
                        std::os::windows::fs::symlink_dir(target, &path)
                            .expect("restore fixture directory symlink");
                    } else {
                        std::os::windows::fs::symlink_file(target, &path)
                            .expect("restore fixture file symlink");
                    }
                    #[cfg(not(any(unix, windows)))]
                    panic!(
                        "symlink restoration is unsupported on this platform: {}",
                        path.display()
                    );
                    let _ = directory;
                }
            }
        }

        directories
            .sort_by_key(|entry| std::cmp::Reverse(entry.relative_path.components().count()));
        for entry in directories {
            entry
                .permissions
                .as_ref()
                .expect("directory permissions")
                .apply(&root.join(&entry.relative_path));
        }
        self.root_permissions.apply(root);
        assert_eq!(
            Self::capture(root),
            *self,
            "fixture restoration must reproduce all file bytes and permissions"
        );
    }
}

#[test]
fn fixture_tree_snapshot_restores_bytes_and_permissions() {
    let directory = tempfile::tempdir().expect("fixture snapshot test directory");
    let root = directory.path();
    fs::create_dir_all(root.join("nested")).expect("nested directory");
    fs::write(root.join("nested/file"), b"original bytes").expect("fixture file");
    #[cfg(unix)]
    fs::set_permissions(root.join("nested/file"), fs::Permissions::from_mode(0o640))
        .expect("set fixture mode");
    let baseline = FixtureTreeSnapshot::capture(root);
    fs::write(root.join("nested/file"), b"mutated bytes").expect("mutate fixture file");
    fs::write(root.join("new-file"), b"remove me").expect("new fixture file");
    baseline.restore(root);
    assert_eq!(FixtureTreeSnapshot::capture(root), baseline);
}

#[cfg(windows)]
#[test]
fn fixture_tree_snapshot_restores_windows_readonly_file() {
    let directory = tempfile::tempdir().expect("fixture snapshot test directory");
    let root = directory.path();
    let file = root.join("readonly-file");
    fs::write(&file, b"original bytes").expect("fixture file");
    let mut permissions = fs::metadata(&file).expect("fixture metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).expect("make fixture file readonly");

    let baseline = FixtureTreeSnapshot::capture(root);
    fs::write(root.join("extra-file"), b"remove me").expect("extra fixture file");
    baseline.restore(root);

    assert_eq!(
        fs::read(&file).expect("restored fixture bytes"),
        b"original bytes"
    );
    assert!(
        fs::metadata(&file)
            .expect("restored fixture metadata")
            .permissions()
            .readonly()
    );
    assert_eq!(FixtureTreeSnapshot::capture(root), baseline);
}

fn repository() -> tempfile::TempDir {
    repository_with_source(None)
}

fn repository_with_source(source: Option<(&str, &str)>) -> tempfile::TempDir {
    repository_with_source_and_checks(source, Vec::new())
}

fn repository_with_source_and_checks(
    source: Option<(&str, &str)>,
    verification_commands: Vec<String>,
) -> tempfile::TempDir {
    let root = initialized_repository(source);
    start_fixture_work_item(root.path(), verification_commands);
    root
}

fn initialized_repository(source: Option<(&str, &str)>) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temporary repository");
    git(root.path(), &["init", "-q", "--initial-branch=main"]);
    git(root.path(), &["config", "core.autocrlf", "false"]);
    git(
        root.path(),
        &["config", "user.email", "acceptance@example.invalid"],
    );
    git(root.path(), &["config", "user.name", "Acceptance"]);
    fs::write(root.path().join("README.md"), "amendment acceptance\n").expect("README");
    if let Some((name, content)) = source {
        fs::write(root.path().join(name), content).expect("project source");
    }
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "initial"]);
    attach(root.path()).expect("attach repository");
    root
}

fn start_fixture_work_item(root: &Path, verification_commands: Vec<String>) {
    start_work_item_with_options(
        root,
        WORK_ITEM_ID,
        "exercise typed Contract amendment adapters",
        "record a plan change identically through CLI and MCP",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            verification_commands,
            acceptance_criteria: vec!["both adapters return one immutable receipt".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(candidate_binary())
        .args(args)
        .output()
        .expect("candidate CLI process")
}

#[test]
fn complete_initial_scenarios_are_saved_before_preflight() {
    let root = repository();
    let scenarios = json!([{
        "scenario": "initial-input", "required": true, "status": "unverified",
        "evidence": [], "expected": "the declared input is saved before preflight",
        "verificationPlan": "git diff --check", "reason": null, "expectedResult": null,
        "expectedOutcome": null, "description": null
    }]);
    let input = tempfile::NamedTempFile::new().expect("input file");
    fs::write(input.path(), serde_json::to_vec(&scenarios).expect("JSON")).expect("input");
    let output = run_cli(&[
        "start",
        "--deliverable",
        "repository_work",
        "--repo",
        root.path().to_str().expect("path"),
        "--id",
        "WI-CLI-COMPLETE-PLAN",
        "--intent",
        "complete initial plan",
        "--goal",
        "avoid a follow-up scenario amendment",
        "--scope",
        "**",
        "--authority",
        "authorized",
        "--acceptance",
        "initial plan is intact",
        "--verification",
        "git diff --check",
        "--scenario-coverage",
        input.path().to_str().expect("input path"),
        "--prepare",
    ]);
    assert_success(&output, "typed complete start");
    let active = root.path().join(".ai/work-items/active");
    let contract: Value = serde_json::from_slice(
        &fs::read(active.join("WI-CLI-COMPLETE-PLAN.contract.json")).expect("Contract"),
    )
    .expect("Contract JSON");
    assert_eq!(contract["scenarioCoverage"], scenarios);
    let summary: Value = serde_json::from_slice(
        &fs::read(active.join("WI-CLI-COMPLETE-PLAN.summary.json")).expect("Summary"),
    )
    .expect("Summary JSON");
    assert_eq!(summary["scenarioCoverage"], scenarios);
    assert!(summary["preflightContractDigest"].is_string());
    assert!(
        !root
            .path()
            .join(".ai/evidence/WI-CLI-COMPLETE-PLAN.contract-amendments")
            .exists()
    );

    let result = mcp_call(
        root.path(),
        &candidate_runtime(),
        "work_item_start",
        json!({"deliverable":"repository_work",
            "workItemId": "WI-MCP-COMPLETE-PLAN", "intent": "complete initial plan",
            "goal": "avoid a follow-up scenario amendment", "scope": ["**"],
            "authority": "authorized", "acceptanceCriteria": ["initial plan is intact"],
            "verification": ["git diff --check"], "scenarioCoverage": scenarios
        }),
    );
    assert_eq!(
        result.pointer("/result/isError"),
        Some(&json!(false)),
        "{result}"
    );
    let mcp_contract: Value = serde_json::from_slice(
        &fs::read(active.join("WI-MCP-COMPLETE-PLAN.contract.json")).expect("MCP Contract"),
    )
    .expect("MCP Contract JSON");
    assert_eq!(
        mcp_contract["scenarioCoverage"],
        contract["scenarioCoverage"]
    );
}

fn typed_request(root: &Path) -> ContractAmendmentRequest {
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{WORK_ITEM_ID}.contract.json"));
    let contract: Value =
        serde_json::from_slice(&fs::read(contract_path).expect("Contract")).expect("Contract JSON");
    ContractAmendmentRequest {
        development_review: None,
        schema_version: CONTRACT_AMENDMENT_SCHEMA_VERSION,
        change_id: "plan-change-001".into(),
        expected_contract_digest: cockpit_protocol::digest_json(&contract)
            .expect("Contract digest"),
        reason: "The implementation surfaced a more accurate acceptance plan.".into(),
        changes: vec![ContractAmendmentChange {
            path: "/goal".into(),
            operation: ContractAmendmentOperation::Set,
            value: Some(json!(
                "record and verify the implementation-plan adjustment"
            )),
        }],
    }
}

fn assert_blocked_material_recovery_adapters(record_via_mcp: bool) {
    let directory = repository();
    let root: &::std::path::Path = directory.path();
    let repo = root.to_str().expect("repository path");
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let contract_path = root.join(&relative);
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    let opt_in = json!({
        "schemaVersion": 1,
        "changeId": "adapter-material-opt-in",
        "expectedContractDigest": cockpit_protocol::digest_json(&contract).expect("digest"),
        "reason": "synthetic material opt-in before checkpoint",
        "changes": [{"path": "/governanceProfile", "operation": "set", "value": {
            "materialInspectionReview": {
                "schemaVersion": 1,
                "permittedUnknown": "repository_material_inspection_unavailable",
                "permittedCause": "readable_committed_rust_syntax_unknown",
                "assurance": "self_declared",
                "reviewerActor": "agent:fixture-reviewer",
                "authoritySource": "test-fixture:bounded-review",
                "acceptResidualRisk": true
            }
        }}]
    });
    let amended = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_amend",
        json!({"workItemId": WORK_ITEM_ID, "request": opt_in}),
    );
    assert_eq!(
        amended.pointer("/result/isError"),
        Some(&json!(false)),
        "{amended}"
    );
    assert_success(
        &run_cli(&["preflight", "--repo", repo, "--contract", &relative]),
        "initial fixture preflight",
    );
    confirm_current_fixture_preflight(root);
    assert_success(
        &run_cli(&["checkpoint", "--repo", repo, "--id", WORK_ITEM_ID]),
        "fixture checkpoint",
    );
    let failed = run_cli(&["finish", "--repo", repo, "--id", WORK_ITEM_ID]);
    assert!(
        !failed.status.success(),
        "fixture must persist a failed Outcome"
    );
    let blocked_path = root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.outcome.json"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&blocked_path).expect("Outcome"))
            .expect("Outcome JSON")["state"],
        "blocked"
    );

    fs::create_dir_all(root.join("src")).expect("source directory");
    fs::write(root.join("src/material.rs"),
        "fn material() -> String { let mut s = String::from(\"token\"); s.push_str(\"ization\"); s }\n")
        .expect("reviewable source");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "commit reviewable material"]);
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    let scope_change = json!({
        "schemaVersion": 1,
        "changeId": "adapter-sensitive-scope",
        "expectedContractDigest": cockpit_protocol::digest_json(&contract).expect("digest"),
        "reason": "review the committed Rust source in the amended scope",
        "changes": [{"path": "/scope", "operation": "replace",
            "value": ["README.md", "src/material.rs"]}]
    });
    let amended = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_amend",
        json!({"workItemId": WORK_ITEM_ID, "request": scope_change}),
    );
    assert_eq!(
        amended.pointer("/result/isError"),
        Some(&json!(false)),
        "{amended}"
    );
    assert_success(
        &run_cli(&["preflight", "--repo", repo, "--contract", &relative]),
        "current amended preflight",
    );
    let before = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
        "--json",
    ]);
    assert_success(&before, "status before current human review");
    let before: Value = serde_json::from_slice(&before.stdout).expect("status JSON");
    assert!(
        !before["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("record_material_review_decision"))
    );
    confirm_current_fixture_preflight(root);
    let status = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
        "--json",
    ]);
    assert_success(&status, "CLI status after exact human review");
    let status: Value = serde_json::from_slice(&status.stdout).expect("CLI status JSON");
    assert_eq!(status["governanceState"], "red");
    assert!(
        status["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("record_material_review_decision")),
        "{status}"
    );
    assert!(
        !status["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("run_verification"))
    );
    let mcp_status = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_status",
        json!({"workItemId": WORK_ITEM_ID}),
    );
    assert_eq!(
        mcp_status.pointer("/result/isError"),
        Some(&json!(false)),
        "{mcp_status}"
    );
    assert_eq!(
        mcp_status["result"]["structuredContent"]["safeActions"],
        status["safeActions"]
    );

    let cli_plan = run_cli(&[
        "work-item",
        "material-review",
        "plan",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
    ]);
    assert_success(&cli_plan, "CLI material plan");
    let cli_plan: Value = serde_json::from_slice(&cli_plan.stdout).expect("CLI plan JSON");
    let mcp_plan = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_material_review_plan",
        json!({"workItemId": WORK_ITEM_ID}),
    );
    assert_eq!(
        mcp_plan.pointer("/result/isError"),
        Some(&json!(false)),
        "{mcp_plan}"
    );
    assert_eq!(
        mcp_plan["result"]["structuredContent"]["requestDigest"],
        cli_plan["requestDigest"]
    );
    let input = json!({
        "schemaVersion": 1,
        "decision": "accept_permitted_unknowns",
        "requestDigest": cli_plan["requestDigest"],
        "reviewerActor": "agent:fixture-reviewer",
        "authoritySource": "test-fixture:bounded-review",
        "assurance": "self_declared",
        "evidenceRefs": [{"path": "src/material.rs", "digest": cli_plan["materialManifestDigest"]}],
        "rationale": "The committed fixture has the exact bounded Unknown.",
        "residualRisk": "The bounded syntax scanner is incomplete."
    });
    let mut stale_input = input.clone();
    stale_input["requestDigest"] = json!(Digest::sha256_bytes(b"foreign material request"));
    let summary_path = root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    let summary_before_stale = fs::read(&summary_path).expect("Summary before stale input");
    let stale_file = tempfile::NamedTempFile::new().expect("stale input file");
    fs::write(
        stale_file.path(),
        serde_json::to_vec(&stale_input).expect("stale input JSON"),
    )
    .expect("stale input bytes");
    let stale_cli = run_cli(&[
        "work-item",
        "material-review",
        "record",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
        "--input",
        stale_file.path().to_str().expect("stale input path"),
    ]);
    assert!(
        !stale_cli.status.success(),
        "foreign material request must fail"
    );
    let stale_mcp = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_material_review_record",
        json!({"workItemId": WORK_ITEM_ID, "decision": stale_input}),
    );
    assert_eq!(
        stale_mcp.pointer("/result/isError"),
        Some(&json!(true)),
        "{stale_mcp}"
    );
    assert_eq!(
        fs::read(&summary_path).expect("Summary after denied stale inputs"),
        summary_before_stale
    );
    let input_file = tempfile::NamedTempFile::new().expect("material input file");
    fs::write(
        input_file.path(),
        serde_json::to_vec(&input).expect("material input JSON"),
    )
    .expect("material input bytes");
    if record_via_mcp {
        let recorded = mcp_call(
            root,
            &candidate_runtime(),
            "work_item_material_review_record",
            json!({"workItemId": WORK_ITEM_ID, "decision": input.clone()}),
        );
        assert_eq!(
            recorded.pointer("/result/isError"),
            Some(&json!(false)),
            "{recorded}"
        );
    } else {
        let recorded = run_cli(&[
            "work-item",
            "material-review",
            "record",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--input",
            input_file.path().to_str().expect("input path"),
        ]);
        assert_success(&recorded, "CLI typed material receipt");
    }
    let after = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_status",
        json!({"workItemId": WORK_ITEM_ID}),
    );
    assert_eq!(
        after.pointer("/result/isError"),
        Some(&json!(false)),
        "{after}"
    );
    let after = &after["result"]["structuredContent"];
    assert_eq!(after["governanceState"], "red");
    assert!(
        after["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("run_verification")),
        "{after}"
    );
    assert!(
        !after["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("finish"))
    );
    let cli_after = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
        "--json",
    ]);
    assert_success(&cli_after, "CLI status after typed material receipt");
    let cli_after: Value = serde_json::from_slice(&cli_after.stdout).expect("CLI status JSON");
    assert_eq!(cli_after["safeActions"], after["safeActions"]);
    let summary_before_replay = fs::read(&summary_path).expect("Summary after material receipt");
    let replay = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_material_review_record",
        json!({"workItemId": WORK_ITEM_ID, "decision": input}),
    );
    assert_eq!(
        replay.pointer("/result/isError"),
        Some(&json!(true)),
        "{replay}"
    );
    assert_eq!(
        fs::read(&summary_path).expect("Summary after denied replay"),
        summary_before_replay
    );
}

#[test]
fn blocked_material_recovery_cli_and_mcp_share_exact_admission_and_receipt() {
    assert_blocked_material_recovery_adapters(false);
}

#[test]
fn blocked_material_recovery_mcp_record_matches_cli_and_rejects_replay() {
    assert_blocked_material_recovery_adapters(true);
}

fn amendment_history_bytes(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let directory = root
        .join(".ai/evidence")
        .join(format!("{WORK_ITEM_ID}.contract-amendments"));
    if !directory.exists() {
        return Vec::new();
    }
    let mut records = fs::read_dir(directory)
        .expect("read amendment history")
        .map(|entry| {
            let path = entry.expect("history entry").path();
            let bytes = fs::read(&path).expect("history bytes");
            (path, bytes)
        })
        .collect::<Vec<_>>();
    records.sort_by(|left, right| left.0.cmp(&right.0));
    records
}

#[path = "contract_amendment_processes/adapter_and_governance_boundaries.rs"]
mod adapter_and_governance_boundaries;
