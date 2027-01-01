#[allow(dead_code)]
#[path = "../../cockpit-repository/tests/support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
use cockpit_repository as repository;
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/case_step_trace.rs"]
mod case_step_trace;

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

const WORK_ITEM_ID: &str = "WI-CLI-AMEND-PARITY";

fn git(root: &Path, args: &[&str]) {
    let output = git_output(root, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_output(root: &Path, args: &[&str]) -> Output {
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

fn candidate_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("WI1102_LEGACY_FIXTURE_CLI") {
        assert!(std::env::var_os("WI1102_LEGACY_FIXTURE_ROOT").is_some());
        return PathBuf::from(path);
    }
    PathBuf::from(crate::stable_fixture_cli::path())
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(candidate_binary())
        .args(args)
        .output()
        .expect("candidate CLI process")
}

fn assert_success(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn candidate_runtime() -> RuntimeContext {
    thread_local! {
        static RUNTIME: RuntimeContext = RuntimeContext {
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: PROTOCOL_VERSION,
            runtime_digest: Digest::sha256_bytes(
                &fs::read(candidate_binary()).expect("read candidate executable"),
            ),
        };
    }
    let runtime = RUNTIME.with(Clone::clone);
    if let Ok(expected) = std::env::var("WI1102_LEGACY_FIXTURE_CLI_DIGEST") {
        assert_eq!(runtime.runtime_digest.to_string(), expected);
    }
    runtime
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

fn confirm_current_fixture_preflight(root: &Path) {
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

const RETAINED_FIXTURE_CHECKS: [&str; 4] = [
    "cargo test --locked --offline --test material",
    "cargo fmt --all -- --check",
    "cargo test --locked --offline",
    "cargo clippy --locked --offline --all-targets -- -D warnings",
];

fn retained_cli(root: &Path, args: &[&str]) -> Output {
    retained_command(root, args)
        .output()
        .expect("retained-history fixture CLI")
}

fn retained_command(root: &Path, args: &[&str]) -> Command {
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

fn retained_document(root: &Path, suffix: &str) -> Value {
    serde_json::from_slice(
        &fs::read(root.join(format!(
            ".ai/work-items/active/{WORK_ITEM_ID}.{suffix}.json"
        )))
        .expect("native fixture document"),
    )
    .expect("native fixture JSON")
}

fn retained_amend(root: &Path, change_id: &str, changes: Value) {
    let contract = retained_document(root, "contract");
    let result = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_amend",
        json!({"workItemId": WORK_ITEM_ID, "request": {
            "schemaVersion": 1, "changeId": change_id,
            "expectedContractDigest": cockpit_protocol::digest_json(&contract).expect("digest"),
            "reason": "Isolated equivalent historical fixture; no real consumer authority.",
            "changes": changes
        }}),
    );
    assert_eq!(
        result.pointer("/result/isError"),
        Some(&json!(false)),
        "{result}"
    );
}

fn retained_material_input(root: &Path) -> Value {
    let output = retained_cli(
        root,
        &["work-item", "material-review", "plan", "--id", WORK_ITEM_ID],
    );
    assert_success(&output, "retained-history material plan");
    let request: Value = serde_json::from_slice(&output.stdout).expect("material request");
    assert_eq!(request["findingCodes"], json!([]), "{request}");
    assert_eq!(request["reviewEnabled"], true);
    json!({
        "schemaVersion": 1, "decision": "accept_permitted_unknowns",
        "requestDigest": request["requestDigest"],
        "reviewerActor": "agent:fixture-reviewer",
        "authoritySource": "test-fixture:bounded-review", "assurance": "self_declared",
        "evidenceRefs": [{"path": "tests/material.rs", "digest":
            Digest::sha256_bytes(&fs::read(root.join("tests/material.rs")).expect("fixture source"))}],
        "rationale": "Read the exact isolated fixture source and bounded syntax Unknown.",
        "residualRisk": "The bounded scanner is incomplete; synthetic fixture scope only."
    })
}

fn retained_record_material(root: &Path, input: &Value) -> Output {
    let file = tempfile::NamedTempFile::new().expect("material decision input");
    fs::write(file.path(), serde_json::to_vec(input).expect("input JSON")).expect("material input");
    retained_cli(
        root,
        &[
            "work-item",
            "material-review",
            "record",
            "--id",
            WORK_ITEM_ID,
            "--input",
            file.path().to_str().expect("input path"),
        ],
    )
}

struct RetainedCanonicalFixture {
    directory: tempfile::TempDir,
    old_evidence: Vec<u8>,
    old_outcome: Vec<u8>,
}

fn retained_canonical_amendment_fixture() -> RetainedCanonicalFixture {
    retained_canonical_amendment_fixture_with_source_change(false)
}

fn retained_canonical_amendment_fixture_with_source_change(
    change_source: bool,
) -> RetainedCanonicalFixture {
    retained_canonical_fixture_with_checks(change_source, RETAINED_FIXTURE_CHECKS)
}

fn retained_canonical_fixture_with_checks(
    change_source: bool,
    checks: [&str; 4],
) -> RetainedCanonicalFixture {
    retained_canonical_fixture_with_producer(change_source, checks, false)
}

fn retained_canonical_fixture_with_producer(
    change_source: bool,
    checks: [&str; 4],
    legacy_descriptor_model: bool,
) -> RetainedCanonicalFixture {
    retained_canonical_fixture_with_fault_budget(
        change_source,
        checks,
        legacy_descriptor_model,
        false,
    )
}

fn retained_canonical_fixture_with_fault_budget(
    change_source: bool,
    checks: [&str; 4],
    legacy_descriptor_model: bool,
    fault_budget: bool,
) -> RetainedCanonicalFixture {
    retained_canonical_fixture_with_profile_reuse(
        change_source,
        checks,
        legacy_descriptor_model,
        fault_budget,
        false,
    )
}

fn retained_canonical_fixture_with_profile_reuse(
    change_source: bool,
    checks: [&str; 4],
    legacy_descriptor_model: bool,
    fault_budget: bool,
    authorize_profile_reuse: bool,
) -> RetainedCanonicalFixture {
    let directory = tempfile::tempdir().expect("retained fixture");
    let root: &::std::path::Path = directory.path();
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.name", "Retained Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    fs::write(
        root.join("README.md"),
        "Equivalent lifecycle fixture, not Sentinel.\n",
    )
    .expect("README");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"retained_fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .expect("fixture manifest");
    fs::create_dir(root.join("src")).expect("source directory");
    fs::write(
        root.join("src/lib.rs"),
        "pub fn expected_date() -> &'static str {\n    \"2026-10-14\"\n}\n",
    )
    .expect("fixture library");
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root)
        .output()
        .expect("fixture lockfile");
    assert_success(
        &lock,
        "generate actual fixture Cargo.lock before source inventory",
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture source baseline"]);
    assert_success(&retained_cli(root, &["attach"]), "attach retained fixture");
    if fault_budget {
        fs::write(
            root.join(".ai/policy.json"),
            serde_json::to_vec_pretty(&::serde_json::json!({
                "schemaVersion": 1,
                "project": {
                    "policyId": "isolated-fault-budget", "layer": "project",
                    "rules": [{
                        "operation": "modify_source",
                        "approvalMode": "no_human_approval_for_low_risk",
                        "requiredEvidence": [],
                        "verificationRequirement": {
                            "schemaVersion": 1, "requiredTier": "T0",
                            "requiredAssurance": "self_declared",
                            "policyRefs": ["isolated-fault-budget"],
                            "stageRefs": ["task"], "gateRefs": [],
                            "reason": "Bound one isolated negative command", "maxTimeoutSeconds": 1
                        }
                    }]
                }
            }))
            .expect("isolated policy JSON"),
        )
        .expect("isolated finite budget before all fixture bindings");
    }
    if legacy_descriptor_model || authorize_profile_reuse {
        for command in checks {
            let mut words = command.split_whitespace();
            let program = words.next().expect("profile program");
            let args = words.map(str::to_owned).collect::<Vec<_>>();
            let profile = cockpit_repository::confirm_profile_update(root, program, &args)
                .expect("confirm only the isolated fixture command profile");
            assert_eq!(profile.state, "calibrated");
        }
    }
    let mut start = Vec::from([
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        WORK_ITEM_ID,
        "--intent",
        "Exercise preserved canonical verification recovery",
        "--goal",
        "Run all four checks through isolated fixture finish and archive",
        "--risk",
        "normal",
        "--authority",
        "authorized",
        "--out-of-scope",
        "No real consumer or human authorization",
        "--acceptance",
        "All four checks execute and history remains intact",
        "--required-evidence",
        "verification_receipt",
    ]);
    for path in [
        "README.md",
        "Cargo.toml",
        "Cargo.lock",
        "src/lib.rs",
        "tests/material.rs",
    ] {
        start.extend(["--scope", path]);
    }
    for command in checks {
        start.extend(["--verification", command]);
    }
    assert_success(&retained_cli(root, &start), "start retained fixture");
    let mut scenario = ::serde_json::json!({
        "scenario": "old fixture four-check cycle", "required": true,
        "status": "unverified", "evidence": [],
        "expected": "The old cycle executes every declared fixture check.",
        "verificationPlan": "Native verification of all four declared fixture commands."
    });
    retained_amend(
        root,
        "retained-profile-before-checkpoint",
        json!([
            {"path": "/governanceProfile", "operation": "set", "value": {"materialInspectionReview": {
                "schemaVersion": 1, "permittedUnknown": "repository_material_inspection_unavailable",
                "permittedCause": "readable_committed_rust_syntax_unknown", "assurance": "self_declared",
                "reviewerActor": "agent:fixture-reviewer", "authoritySource": "test-fixture:bounded-review",
                "acceptResidualRisk": true
            }}},
            {"path": "/scenarioCoverage", "operation": "add", "value": scenario}
        ]),
    );
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    assert_success(
        &retained_cli(root, &["preflight", "--contract", &relative]),
        "initial preflight",
    );
    confirm_current_fixture_preflight(root);
    record_work_item_governance_controls_with_runtime(
        root,
        WORK_ITEM_ID,
        &json!({"scenarioCoverage": [scenario]}),
        &candidate_runtime(),
    )
    .expect("planned fixture scenario");
    assert_success(
        &retained_cli(root, &["checkpoint", "--id", WORK_ITEM_ID]),
        "fixture checkpoint",
    );
    fs::create_dir(root.join("tests")).expect("tests directory");
    fs::write(root.join("tests/material.rs"), "fn material() -> String {\n    let mut label = String::from(\"token\");\n    label.push_str(\"ization\");\n    label\n}\n\n#[test]\nfn composed_label_matches() {\n    assert!(\n        std::env::var_os(\"RETAINED_FIXTURE_FAIL\").is_none(),\n        \"requested isolated fixture failure\"\n    );\n    assert_eq!(material(), \"tokenization\");\n    assert_eq!(retained_fixture::expected_date(), \"2026-10-14\");\n}\n")
        .expect("reviewable committed test source");
    git(root, &["add", "-A"]);
    git(
        root,
        &["commit", "-qm", "commit reviewable fixture material"],
    );
    assert_success(
        &retained_cli(root, &["preflight", "--contract", &relative]),
        "old-cycle preflight",
    );
    confirm_current_fixture_preflight(root);
    assert_success(
        &retained_record_material(root, &retained_material_input(root)),
        "old-cycle material receipt",
    );
    if legacy_descriptor_model {
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "legacy_descriptor_fixture_child",
                "--test-threads=1",
            ])
            .env("WI1102_LEGACY_FIXTURE_ROOT", root)
            .env("WI1102_LEGACY_FIXTURE_CLI", candidate_binary())
            .env(
                "WI1102_LEGACY_FIXTURE_CLI_DIGEST",
                candidate_runtime().runtime_digest.to_string(),
            )
            .env("CARGO_TARGET_DIR", root.join(".ai/fixture-target"))
            .env("CARGO_BUILD_JOBS", "1")
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .expect("isolated synthetic producer child");
        assert!(
            output.status.success(),
            "four actual synthetic legacy-producer checks failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    } else {
        assert_success(
            &retained_cli(
                root,
                &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
            ),
            "old four real fixture checks",
        );
    }
    let old_evidence =
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical exists before blocked Outcome");
    let envelope: Value = serde_json::from_slice(&old_evidence).expect("typed old envelope");
    assert_eq!(envelope["passed"], true);
    assert_eq!(envelope["receipt"]["nodesExecuted"], 4);
    assert_eq!(envelope["receipt"]["nodesReused"], 0);
    assert_eq!(envelope["receipt"]["processesSpawned"], 4);
    let finish = retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"]);
    assert!(
        !finish.status.success(),
        "unverified scenario must create a real failed finish"
    );
    let old_outcome =
        fs::read(root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.outcome.json")))
            .expect("native blocked Outcome");
    assert_eq!(
        serde_json::from_slice::<Value>(&old_outcome).expect("Outcome")["state"],
        "blocked"
    );
    fs::write(
        root.join(".ai/evidence/fixture-preserved-old-cycle.json"),
        &old_evidence,
    )
    .expect("retain actual old receipt bytes outside current pointer");
    fs::write(
        root.join(".ai/evidence/fixture-preserved-blocked-outcome.json"),
        &old_outcome,
    )
    .expect("retain actual blocked Outcome bytes");
    scenario["status"] = json!("verified");
    scenario["evidence"] = json!([".ai/evidence/fixture-preserved-old-cycle.json"]);
    record_work_item_governance_controls_with_runtime(
        root,
        WORK_ITEM_ID,
        &json!({"scenarioCoverage": [scenario]}),
        &candidate_runtime(),
    )
    .expect("record actual old-cycle scenario evidence");
    if change_source {
        fs::write(
            root.join("README.md"),
            "A committed source change requires fresh verification.\n",
        )
        .expect("source change before the current amendment/review");
        git(root, &["add", "README.md"]);
        git(
            root,
            &["commit", "-qm", "current source after the old verification"],
        );
    }
    retained_amend(
        root,
        "sensitive-after-retained-success-and-failed-finish",
        json!([
            {"path": "/acceptanceCriteria", "operation": "add", "value": "Reverify the amended plan before fixture finish and archive"}
        ]),
    );
    assert_success(
        &retained_cli(root, &["preflight", "--contract", &relative]),
        "amended preflight",
    );
    confirm_current_fixture_preflight(root);
    RetainedCanonicalFixture {
        directory,
        old_evidence,
        old_outcome,
    }
}

#[cfg(not(target_os = "macos"))]
const MATERIAL_ARGS: [&str; 4] = [
    "--exact",
    "legacy_descriptor_fixture_child",
    "--test-threads=1",
    "--show-output",
];

#[cfg(not(target_os = "macos"))]
fn material_declaration() -> String {
    let executable = std::env::current_exe().expect("test executable");
    let program = executable.to_str().unwrap().replace('\\', "/");
    assert!(Path::new(&program).is_absolute());
    assert_eq!(
        fs::canonicalize(&program).unwrap(),
        fs::canonicalize(&executable).unwrap()
    );
    let text = format!("{program} {}", MATERIAL_ARGS.join(" "));
    let (parsed, args) = cockpit_protocol::parse_verification_argv(&text).unwrap();
    assert_eq!(parsed, program);
    assert_eq!(args, MATERIAL_ARGS);
    text
}

#[cfg(not(target_os = "macos"))]
#[test]
fn legacy_descriptor_fixture_child() {
    use cockpit_repository::{
        RepositoryVerificationPolicy, RepositoryVerificationRequest, persist_verification_attempt,
        record_verification_with_runtime, resolve_verification_route,
    };
    use cockpit_verification::{
        VerificationCommand, VerificationPlanReceipt, VerificationReusePolicy,
    };
    if std::env::args().skip(1).eq(MATERIAL_ARGS) {
        let root = std::env::current_dir().unwrap();
        let declaration =
            repository::resolve_declared_verification_commands(&root, WORK_ITEM_ID, false).unwrap();
        assert_eq!(declaration.commands.len(), 4);
        assert_eq!(declaration.commands[0].args, MATERIAL_ARGS);
        assert_eq!(
            Digest::sha256_bytes(&fs::read(&declaration.commands[0].program).unwrap()),
            Digest::sha256_bytes(&fs::read(std::env::current_exe().unwrap()).unwrap())
        );
        if let Ok(mode) = std::env::var("WI1102_FAULT_MODE") {
            let marker = std::env::var_os("WI1102_FAULT_MARKER").expect("owned fixture marker");
            fs::write(marker, b"controlled fault command actually started\n")
                .expect("started marker");
            match mode.as_str() {
                "timeout" => std::thread::sleep(std::time::Duration::from_secs(5)),
                #[cfg(unix)]
                "signal" => {
                    Command::new("kill")
                        .args(["-TERM", &std::process::id().to_string()])
                        .status()
                        .expect("terminate only this controlled verification child");
                }
                _ => panic!("unsupported controlled fault mode"),
            }
            panic!("controlled negative command must never report success");
        }
        let check = Command::new("cargo")
            .args(["test", "--locked", "--offline", "--test", "material"])
            .current_dir(&root)
            .output()
            .expect("run original material test");
        assert!(check.status.success(), "material failed: {check:?}");
        let stdout = String::from_utf8_lossy(&check.stdout);
        assert!(
            stdout.contains("test composed_label_matches ... ok") && stdout.contains("1 passed"),
            "{stdout}"
        );
        println!("{stdout}");
        return;
    }
    let Some(root) = std::env::var_os("WI1102_LEGACY_FIXTURE_ROOT") else {
        let fixture =
            retained_canonical_fixture_with_producer(false, RETAINED_FIXTURE_CHECKS, true);
        let envelope: Value = serde_json::from_slice(&fixture.old_evidence).expect("old model");
        assert_eq!(envelope["runtimeVersion"], "1.0.1-rc.2");
        assert_eq!(envelope["passed"], true);
        assert_eq!(envelope["receipt"]["nodesExecuted"], 4);
        assert_eq!(envelope["receipt"]["nodesReused"], 0);
        assert_eq!(envelope["receipt"]["processesSpawned"], 4);
        let directory = ::std::path::Path::join(fixture.directory.path(), ".ai/evidence");
        let prefix = format!("{WORK_ITEM_ID}.verification-attempt.");
        let attempts = fs::read_dir(directory)
            .expect("native attempts")
            .filter_map(|entry| {
                let path = entry.expect("entry").path();
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".json"))
                    .then(|| {
                        serde_json::from_slice::<Value>(&fs::read(path).expect("attempt bytes"))
                            .expect("native JSON")
                    })
            })
            .filter(|v| v["state"] == "execution_completed")
            .collect::<Vec<_>>();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0]["receipt"], envelope["receipt"]);
        for command in attempts[0]["commands"].as_array().expect("commands") {
            let record = envelope["receipt"]["executionRecords"]
                .as_array()
                .expect("records")
                .iter()
                .find(|r| r["nodeId"] == command["nodeId"])
                .expect("same node");
            assert_ne!(command["commandDigest"], record["commandDigest"]);
            assert_eq!(command["timeoutSeconds"], record["timeoutSeconds"]);
        }
        return;
    };
    let root: ::std::path::PathBuf = PathBuf::from(root);
    let old = RuntimeContext {
        protocol_version: PROTOCOL_VERSION,
        runtime_version: "1.0.1-rc.2".into(),
        runtime_digest: "sha256:3342f01ceb50cc08109737d6b8d481ec354a2495cc4590bd2907a125149a5d4f"
            .parse()
            .expect("synthetic old identity"),
    };
    let snapshot = cockpit_git::GitRepository::discover(&root)
        .expect("fixture Git")
        .snapshot()
        .expect("fixture snapshot");
    let stage = cockpit_protocol::VerificationStage::Task;
    let route = resolve_verification_route(&root, WORK_ITEM_ID, stage, "local", &snapshot)
        .expect("actual policy route");
    let declared = repository::resolve_declared_verification_commands(&root, WORK_ITEM_ID, false)
        .expect("actual legacy fixture declarations");
    let mut checks = RETAINED_FIXTURE_CHECKS;
    let material;
    if declared.commands[0].program != "cargo" {
        material = material_declaration();
        checks[0] = &material;
    }
    assert_eq!(declared.commands.len(), checks.len());
    let requests = checks
        .iter()
        .enumerate()
        .map(|(i, command)| {
            let (program, args) = cockpit_protocol::parse_verification_argv(command).unwrap();
            assert_eq!(program, declared.commands[i].program);
            assert_eq!(args, declared.commands[i].args);
            RepositoryVerificationRequest {
                node_id: format!("project-command-{i}"),
                program,
                args,
                scope: vec!["**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: old.runtime_digest.to_string(),
                base_commit: route.base_revision.clone(),
                workers: 1,
                work_item_id: Some(WORK_ITEM_ID.into()),
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::ProfileAuthorized,
            }
        })
        .collect::<Vec<_>>();
    let frozen_plan =
        crate::declared_verification_fixture::freeze_declared_plan(&root, &requests, &old, None)
            .expect("freeze the complete old-context inventory");
    let execute = |request: &RepositoryVerificationRequest| {
        crate::declared_verification_fixture::run_in_declared_plan(
            &root,
            &frozen_plan,
            request,
            &old,
            None,
            |_, _, _| Ok(()),
        )
    };
    let mut receipts = requests
        .iter()
        .map(|request| {
            let run = execute(request).expect("real old-context fixture execution");
            assert!(run.receipt.passed);
            assert_eq!(run.receipt.processes_spawned, 1);
            assert_eq!(run.receipt.nodes_reused, 0);
            assert_eq!(run.receipt.receipt_candidates.len(), 1);
            assert!(root.join(".ai/evidence/reuse/index.json").is_file());
            let input = cockpit_repository::VerificationContextInput {
                program: request.program.clone(),
                args: request.args.clone(),
                command_digest: run.receipt.execution_records[0].command_digest.clone(),
                scope: request.scope.clone(),
                stage: request.stage.clone(),
                runner: request.runner.clone(),
                runtime_digest: request.runtime_digest.clone(),
                base_commit: request.base_commit.clone(),
            };
            let context = |input: &cockpit_repository::VerificationContextInput| {
                match cockpit_repository::assess_verification_reuse(&root, &snapshot, input)
                    .expect("actual profile-context assessment")
                {
                    cockpit_repository::VerificationReuseAssessment::Authorized(authorization) => {
                        authorization.context
                    }
                    cockpit_repository::VerificationReuseAssessment::Denied { reason } => {
                        panic!("fixture profile must be authorized: {reason}")
                    }
                }
            };
            let old_context = context(&input);
            let mut current_input = input;
            current_input.runtime_digest = candidate_runtime().runtime_digest.to_string();
            let mut current_context = context(&current_input);
            assert_ne!(
                old_context.environment_digest,
                current_context.environment_digest
            );
            current_context.environment_digest = old_context.environment_digest.clone();
            assert_eq!(
                old_context, current_context,
                "only producer Runtime changed"
            );
            serde_json::to_value(run.receipt).expect("actual receipt JSON")
        })
        .collect::<Vec<_>>();
    let mut receipt = receipts.remove(0);
    for other in receipts {
        for key in ["results", "executionRecords", "receiptCandidates"] {
            receipt[key].as_array_mut().expect("receipt array").extend(
                other[key]
                    .as_array()
                    .expect("actual records")
                    .iter()
                    .cloned(),
            );
        }
        for key in [
            "nodesPlanned",
            "nodesExecuted",
            "nodesReused",
            "rerunStale",
            "rerunUnknown",
            "protectedNodesExecuted",
            "protectedNodesSkipped",
            "processesSpawned",
            "processSpawnFailures",
            "gitCalls",
            "filesRead",
            "filesHashed",
            "elapsedMs",
        ] {
            receipt[key] = json!(
                receipt[key].as_u64().expect("actual counter")
                    + other[key].as_u64().expect("actual counter")
            );
        }
    }
    let mut plan = VerificationPlanReceipt::new(
        stage,
        route.actual_tier,
        route.actual_tier,
        route.actual_assurance,
        vec!["synthetic old-context actual execution".into()],
        Vec::new(),
    )
    .expect("plan");
    plan.work_item_id = Some(WORK_ITEM_ID.into());
    plan.repository_id = Some(repository_id(&root).to_string());
    plan.repository_snapshot_digest = Some(
        cockpit_repository::snapshot_digest(&snapshot)
            .expect("snapshot digest")
            .to_string(),
    );
    plan.base_revision = route.base_revision;
    plan.affected_paths = route.affected_paths;
    plan.dependency_confidence = Some(route.dependency_confidence);
    if let Some(policy) = route.policy_plan {
        plan.required_tier = Some(policy.requirement.required_tier);
        plan.required_assurance = Some(policy.requirement.required_assurance);
        plan.policy_refs = policy.requirement.policy_refs;
    }
    plan.executed_nodes = requests.iter().map(|r| r.node_id.clone()).collect();
    plan.timeout_seconds = Some(cockpit_verification::DEFAULT_EXECUTION_SECONDS);
    receipt["planReceipt"] = json!(plan);
    assert_eq!(receipt["nodesExecuted"], 4);
    assert_eq!(receipt["nodesReused"], 0);
    let recorded = persist_verification_attempt(
        &root,
        WORK_ITEM_ID,
        &requests,
        &snapshot,
        &old,
        "execution_completed",
        None,
        Some(&receipt),
    )
    .expect("actual native attempt writer");
    let mut attempt: Value = serde_json::from_slice(
        &fs::read(root.join(recorded["path"].as_str().expect("native attempt path")))
            .expect("actual native attempt bytes"),
    )
    .expect("actual native attempt JSON");
    assert_eq!(attempt["localNodeLinkState"], "available");
    let links = attempt["nodeExecutionFacts"]
        .as_array()
        .expect("completed parent execution links");
    assert_eq!(links.len(), 4);
    for request in &requests {
        let mut matches = links
            .iter()
            .filter(|link| link["nodeId"] == request.node_id);
        let link = matches.next().expect("matching first execution");
        assert!(matches.next().is_none());
        for key in ["factId", "executionId"] {
            assert!(link[key].as_str().is_some_and(|id| !id.is_empty()));
        }
    }
    for request in &requests {
        let cached =
            execute(request).expect("same old-context profile cache must actually be reusable");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("fixture clock")
            .as_secs() as i64;
        let old_plan =
            cockpit_repository::plan_repository_verification_action(&root, request, &snapshot, now)
                .expect("actual old-runtime cache lookup");
        let cached_wire = serde_json::to_value(&cached.receipt).expect("actual cached receipt");
        assert!(
            cached.receipt.passed,
            "receipt={cached_wire}; plan={old_plan}"
        );
        assert_eq!(
            cached.receipt.processes_spawned, 0,
            "receipt={cached_wire}; plan={old_plan}"
        );
        assert_eq!(
            cached.receipt.nodes_reused, 1,
            "receipt={cached_wire}; plan={old_plan}"
        );
        assert_eq!(old_plan["action"], "reuse");
        let mut current_request = request.clone();
        current_request.runtime_digest = candidate_runtime().runtime_digest.to_string();
        let current_plan = cockpit_repository::plan_repository_verification_action(
            &root,
            &current_request,
            &snapshot,
            now,
        )
        .expect("actual current-runtime cache lookup");
        assert_eq!(current_plan["action"], "execute");
        assert_eq!(
            current_plan["bindingMismatches"],
            json!(["environmentDigest"])
        );
    }
    record_verification_with_runtime(&root, WORK_ITEM_ID, &receipt, &old, &snapshot)
        .expect("actual typed fixture writer");
    let original_id = attempt["attemptId"]
        .as_str()
        .expect("attempt id")
        .strip_prefix("sha256:")
        .expect("hex")
        .to_owned();
    let original_path = root.join(format!(
        ".ai/evidence/{WORK_ITEM_ID}.verification-attempt.{original_id}.json"
    ));
    fs::create_dir_all(root.join(".ai/fixture-preserved")).expect("preserved synthetic inputs");
    fs::rename(
        original_path,
        root.join(".ai/fixture-preserved/current-writer-before-legacy-model.json"),
    )
    .expect("preserve fixture writer bytes");
    for (i, request) in requests.iter().enumerate() {
        let descriptor = VerificationCommand::new(
            &request.node_id,
            &request.program,
            request.args.clone(),
            VerificationReusePolicy::NeverReuse,
        )
        .with_current_dir(fs::canonicalize(&root).expect("fixture cwd"))
        .with_timeout_seconds(cockpit_verification::DEFAULT_EXECUTION_SECONDS)
        .command_digest();
        assert_ne!(attempt["commands"][i]["commandDigest"], descriptor);
        attempt["commands"][i]["commandDigest"] = json!(descriptor);
    }
    attempt
        .as_object_mut()
        .expect("attempt object")
        .remove("attemptId");
    let id = cockpit_protocol::digest_json(&attempt).expect("synthetic legacy attempt digest");
    attempt["attemptId"] = json!(id);
    fs::write(
        root.join(format!(
            ".ai/evidence/{WORK_ITEM_ID}.verification-attempt.{}.json",
            id.as_str().strip_prefix("sha256:").expect("hex")
        )),
        serde_json::to_vec_pretty(&attempt).expect("synthetic attempt JSON"),
    )
    .expect("isolated legacy-shape fixture only");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn legacy_descriptor_gap_cli_mcp_share_material_admission_and_replay_rejection() {
    let fixture = retained_canonical_fixture_with_producer(false, RETAINED_FIXTURE_CHECKS, true);
    let root = fixture.directory.path();
    let cli = retained_cli(
        root,
        &["work-item", "status", "--id", WORK_ITEM_ID, "--json"],
    );
    assert_success(&cli, "CLI legacy admission");
    let cli: Value = serde_json::from_slice(&cli.stdout).expect("CLI status");
    let mcp = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_status",
        json!({"workItemId": WORK_ITEM_ID}),
    );
    assert_eq!(mcp.pointer("/result/isError"), Some(&json!(false)), "{mcp}");
    assert_eq!(
        cli["safeActions"],
        mcp["result"]["structuredContent"]["safeActions"]
    );
    assert_eq!(
        cli["diagnostics"],
        mcp["result"]["structuredContent"]["diagnostics"]
    );
    let decision = retained_material_input(root);
    let recorded = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_material_review_record",
        json!({"workItemId": WORK_ITEM_ID, "decision": decision}),
    );
    assert_eq!(
        recorded.pointer("/result/isError"),
        Some(&json!(false)),
        "{recorded}"
    );
    let summary = retained_document(root, "summary");
    let replay = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_material_review_record",
        json!({"workItemId": WORK_ITEM_ID, "decision": decision}),
    );
    assert_eq!(
        replay.pointer("/result/isError"),
        Some(&json!(true)),
        "{replay}"
    );
    assert_eq!(retained_document(root, "summary"), summary);
    let plan = retained_cli(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--plan-only",
        ],
    );
    assert_success(&plan, "CLI actual service after MCP review");
    let plan: Value = serde_json::from_slice(&plan.stdout).expect("plan JSON");
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(plan["nodesToExecute"], 4);
    assert_eq!(plan["nodesReused"], 0);
    assert_eq!(
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical"),
        fixture.old_evidence
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn legacy_descriptor_gap_preserves_original_integrity_and_current_guard_rejections() {
    let fixture = retained_canonical_fixture_with_producer(false, RETAINED_FIXTURE_CHECKS, true);
    for case in [
        "foreign_repository",
        "foreign_work_item",
        "non_predecessor",
        "receipt_digest",
        "nested_failure",
        "missing_execution_records",
        "failed_execution_exit",
        "plan_result_mismatch",
        "missing_bound_plan",
        "missing_original_attempt",
        "foreign_command_argv_rehashed_attempt",
        "duplicate_attempt_keys",
        "producer_runtime_identity",
        "unsupported_schema",
        "unsupported_protocol",
        "legacy_untyped",
        "digest_only",
        "bad_marker",
        "bad_transition",
        "missing_current_review",
        "bad_journal",
        "dirty_source",
        "finding",
        "stale_request",
        "invalid_retry",
        "malformed_json",
        "duplicate_keys",
        "wrong_command_without_manifest",
    ] {
        assert_retained_history_rejection(&fixture, case);
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn legacy_descriptor_gap_requires_four_fresh_checks_without_promoting_old_proof() {
    let fixture = retained_canonical_fixture_with_producer(false, RETAINED_FIXTURE_CHECKS, true);
    let root = fixture.directory.path();
    let status = retained_cli(
        root,
        &["work-item", "status", "--id", WORK_ITEM_ID, "--json"],
    );
    assert_success(&status, "legacy identity status");
    let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert_ne!(status["verification"], "verified");
    assert!(
        status["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .any(|v| v
                .as_str()
                .is_some_and(|s| s.contains("historical_execution_identity_unverifiable"))),
        "{status}"
    );
    assert_success(
        &retained_record_material(root, &retained_material_input(root)),
        "fresh-only exact material review",
    );
    let plan = retained_cli(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--plan-only",
        ],
    );
    assert_success(&plan, "plan all four current checks");
    let plan: Value = serde_json::from_slice(&plan.stdout).expect("plan JSON");
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(plan["nodesPlanned"], 4);
    assert_eq!(plan["nodesToExecute"], 4);
    assert_eq!(plan["nodesReused"], 0);
    assert_eq!(
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical"),
        fixture.old_evidence
    );
    assert_success(
        &retained_cli(
            root,
            &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
        ),
        "four actual current checks",
    );
    let current: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("new canonical"),
    )
    .expect("envelope");
    assert_eq!(
        current["runtimeDigest"],
        json!(candidate_runtime().runtime_digest)
    );
    assert_eq!(current["receipt"]["nodesExecuted"], 4);
    assert_eq!(current["receipt"]["nodesReused"], 0);
    assert_eq!(current["receipt"]["processesSpawned"], 4);
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json"))
            .expect("retained original"),
        fixture.old_evidence
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn source_change_after_material_review_refreshes_preflight_and_executes_four_checks() {
    let fixture = retained_canonical_fixture_with_producer(false, RETAINED_FIXTURE_CHECKS, true);
    let root = fixture.directory.path();
    let decision = retained_material_input(root);
    assert_success(
        &retained_record_material(root, &decision),
        "current material review before source change",
    );
    let before = retained_document(root, "summary");
    let contract = retained_document(root, "contract");
    let receipt_path = root.join(
        before["materialReviewReceipt"]["path"]
            .as_str()
            .expect("material receipt path"),
    );
    let old_material = fs::read(&receipt_path).expect("old material receipt");
    let material_path = root.join("tests/material.rs");
    let mut material = fs::read_to_string(&material_path).expect("current test source");
    material.push_str("\n// Source changed after the current material review.\n");
    fs::write(&material_path, material).expect("in-scope source change");
    git(root, &["add", "tests/material.rs"]);
    git(
        root,
        &["commit", "-qm", "source after current material review"],
    );

    let cli = retained_cli(
        root,
        &["work-item", "status", "--id", WORK_ITEM_ID, "--json"],
    );
    assert_success(&cli, "stale material status");
    let status: Value = serde_json::from_slice(&cli.stdout).expect("status JSON");
    assert_eq!(status["humanDecisionRequired"], false);
    let actions = status["safeActions"].as_array().expect("safe actions");
    for denied in [
        "run_verification",
        "record_material_review_decision",
        "finish",
    ] {
        assert!(!actions.contains(&json!(denied)), "{status}");
    }
    let mcp = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_status",
        json!({"workItemId": WORK_ITEM_ID}),
    );
    assert_eq!(mcp.pointer("/result/isError"), Some(&json!(false)), "{mcp}");
    assert_eq!(
        status["safeActions"],
        mcp["result"]["structuredContent"]["safeActions"]
    );
    assert_eq!(retained_document(root, "contract"), contract);
    assert_eq!(
        fs::read(&receipt_path).expect("preserved material"),
        old_material
    );
    assert_eq!(retained_document(root, "summary")["checkpointCount"], 1);
    assert_eq!(
        retained_document(root, "summary")["decisionEvidence"],
        before["decisionEvidence"]
    );
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    assert_success(
        &retained_cli(root, &["preflight", "--contract", &relative]),
        "bounded source-refresh preflight",
    );
    assert!(
        !retained_record_material(root, &decision).status.success(),
        "old typed request remains stale"
    );
    assert_eq!(
        fs::read(&receipt_path).expect("original material receipt"),
        old_material
    );
    assert_eq!(retained_document(root, "outcome")["state"], "blocked");
    assert!(
        !retained_cli(
            root,
            &["verify", "--work-item", WORK_ITEM_ID, "--plan-only"]
        )
        .status
        .success()
    );
    assert_success(
        &retained_record_material(root, &retained_material_input(root)),
        "new exact current material review",
    );
    let plan = retained_cli(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--plan-only",
        ],
    );
    assert_success(&plan, "plan four current checks");
    let plan: Value = serde_json::from_slice(&plan.stdout).expect("plan JSON");
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(plan["nodesToExecute"], 4);
    assert_eq!(plan["nodesReused"], 0);
    assert_eq!(
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical"),
        fixture.old_evidence
    );
    assert_success(
        &retained_cli(
            root,
            &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
        ),
        "four actual fresh checks after refresh and review",
    );
    let evidence: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("new canonical"),
    )
    .expect("evidence JSON");
    assert_eq!(evidence["passed"], true);
    assert_eq!(
        evidence["runtimeDigest"],
        json!(candidate_runtime().runtime_digest)
    );
    assert_eq!(evidence["receipt"]["nodesExecuted"], 4);
    assert_eq!(evidence["receipt"]["nodesReused"], 0);
    assert_eq!(evidence["receipt"]["processesSpawned"], 4);
    assert!(
        evidence["receipt"]["executionRecords"]
            .as_array()
            .expect("records")
            .iter()
            .all(|r| r["passed"] == true && r["spawned"] == true && r["exitCode"] == 0)
    );
    assert_eq!(
        retained_document(root, "summary")["decisionEvidence"],
        before["decisionEvidence"]
    );
    assert_eq!(retained_document(root, "contract"), contract);
    assert_eq!(
        fs::read(&receipt_path).expect("old immutable receipt"),
        old_material
    );
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json"))
            .expect("preserved history"),
        fixture.old_evidence
    );
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-blocked-outcome.json"))
            .expect("preserved Outcome"),
        fixture.old_outcome
    );
    assert_success(
        &retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"]),
        "finish after fresh proof",
    );
    assert_success(
        &retained_cli(root, &["archive", "--id", WORK_ITEM_ID, "--json"]),
        "archive after finish",
    );
}

#[test]
fn retained_canonical_after_amendment_runs_four_checks_and_finishes_then_archives() {
    let fixture = retained_canonical_amendment_fixture_with_source_change(true);
    let root = fixture.directory.path();
    let material = retained_record_material(root, &retained_material_input(root));
    assert_success(
        &material,
        "retained canonical must admit exact current material recovery",
    );
    let plan = retained_cli(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--plan-only",
        ],
    );
    assert_success(&plan, "plan four fresh checks");
    let plan: Value = serde_json::from_slice(&plan.stdout).expect("plan JSON");
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(plan["nodesPlanned"], 4);
    assert_eq!(plan["nodesToExecute"], 4);
    assert_eq!(plan["nodesReused"], 0);
    assert_eq!(
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical"),
        fixture.old_evidence
    );
    assert_success(
        &retained_cli(
            root,
            &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
        ),
        "all four fresh checks",
    );
    let evidence: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("fresh canonical"),
    )
    .expect("fresh envelope");
    assert_eq!(evidence["passed"], true);
    assert_eq!(evidence["receipt"]["nodesExecuted"], 4);
    assert_eq!(evidence["receipt"]["nodesReused"], 0);
    assert_eq!(evidence["receipt"]["processesSpawned"], 4);
    assert_eq!(evidence["receipt"]["maxConcurrentProcesses"], 1);
    assert_eq!(
        evidence["receipt"]["executionRecords"]
            .as_array()
            .expect("execution records")
            .len(),
        4
    );
    assert!(
        evidence["receipt"]["executionRecords"]
            .as_array()
            .expect("records")
            .iter()
            .all(|r| r["spawned"] == true && r["passed"] == true && r["exitCode"] == 0)
    );
    let summary = retained_document(root, "summary");
    assert_eq!(
        summary["preflightState"], "green",
        "fresh verification records current green preflight"
    );
    assert_eq!(
        summary["preflightContractDigest"],
        evidence["contractDigest"]
    );
    assert_eq!(
        summary["preflightRepositorySnapshotDigest"],
        evidence["repositorySnapshotDigest"]
    );
    assert_success(
        &retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"]),
        "actual fixture finish",
    );
    assert_success(
        &retained_cli(root, &["archive", "--id", WORK_ITEM_ID, "--json"]),
        "actual fixture archive",
    );
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json"))
            .expect("retained original receipt"),
        fixture.old_evidence
    );
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-blocked-outcome.json"))
            .expect("retained original Outcome"),
        fixture.old_outcome
    );
    assert!(
        root.join(format!(
            ".ai/work-items/archive/{WORK_ITEM_ID}.archive.json"
        ))
        .is_file()
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn retained_history_with_unchanged_execution_bindings_preserves_valid_reuse() {
    let fixture = retained_canonical_fixture_with_profile_reuse(
        false,
        RETAINED_FIXTURE_CHECKS,
        false,
        false,
        true,
    );
    let root = fixture.directory.path();
    let old: Value = serde_json::from_slice(&fixture.old_evidence).expect("old envelope");
    let recorded = mcp_call(
        root,
        &candidate_runtime(),
        "work_item_material_review_record",
        json!({"workItemId": WORK_ITEM_ID, "decision": retained_material_input(root)}),
    );
    assert_eq!(
        recorded.pointer("/result/isError"),
        Some(&json!(false)),
        "{recorded}"
    );
    let plan = retained_cli(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--plan-only",
        ],
    );
    assert_success(&plan, "valid existing attempt reuse");
    let plan: Value = serde_json::from_slice(&plan.stdout).expect("plan JSON");
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(plan["nodesPlanned"], 4);
    assert_eq!(plan["nodesToExecute"], 0, "full actual plan: {plan}");
    assert_eq!(plan["nodesReused"], 4, "full actual plan: {plan}");
    assert_eq!(
        old["repositorySnapshotDigest"],
        retained_document(root, "summary")["preflightRepositorySnapshotDigest"]
    );
    assert_eq!(
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical is still historical"),
        fixture.old_evidence
    );
}

#[test]
fn retained_history_integrity_is_separate_from_current_source_freshness() {
    let fixture = retained_canonical_amendment_fixture_with_source_change(true);
    let root = fixture.directory.path();
    let old: Value = serde_json::from_slice(&fixture.old_evidence).expect("old envelope");
    let current = retained_cli(
        root,
        &["work-item", "status", "--id", WORK_ITEM_ID, "--json"],
    );
    assert_success(&current, "current source status");
    let current: Value = serde_json::from_slice(&current.stdout).expect("status");
    assert_ne!(
        old["repositorySnapshotDigest"],
        current["sourceDigests"]["repositorySnapshot"]
    );
    assert_success(
        &retained_record_material(root, &retained_material_input(root)),
        "a separately reviewed current source does not corrupt an intact historical receipt",
    );
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json")).expect("original"),
        fixture.old_evidence
    );
}

#[test]
fn retained_history_real_check_failure_cannot_finish_and_exact_retry_runs_fresh() {
    let fixture = retained_canonical_amendment_fixture_with_source_change(true);
    assert_retained_real_failure_and_retry(fixture);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn legacy_descriptor_gap_failure_keeps_old_bytes_and_exact_retry_executes_fresh() {
    let fixture = retained_canonical_fixture_with_producer(false, RETAINED_FIXTURE_CHECKS, true);
    assert_retained_real_failure_and_retry(fixture);
}

#[cfg(all(not(windows), not(target_os = "macos")))]
#[test]
fn legacy_descriptor_gap_actual_timeout_preserves_failed_attempt_and_exact_retry() {
    assert_retained_fault_attempt_and_retry("timeout");
}

#[cfg(windows)]
#[test]
fn legacy_descriptor_gap_actual_timeout_holds_unconfirmed_retry_and_preserves_failed_attempt() {
    assert_retained_fault_attempt_and_retry("timeout");
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn legacy_descriptor_gap_actual_signal_preserves_failed_attempt_and_exact_retry() {
    assert_retained_fault_attempt_and_retry("signal");
}

#[cfg(not(target_os = "macos"))]
fn assert_fault_coverage_boundaries() {
    let prepare = |checks: Vec<String>| {
        let temp = repository_with_source_and_checks(None, checks);
        let root = temp.path();
        assert_success(
            &retained_cli(
                root,
                &[
                    "preflight",
                    "--contract",
                    &format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json"),
                ],
            ),
            "coverage preflight",
        );
        confirm_current_fixture_preflight(root);
        assert_success(
            &retained_cli(root, &["checkpoint", "--id", WORK_ITEM_ID]),
            "coverage checkpoint",
        );
        temp
    };
    let four = prepare(RETAINED_FIXTURE_CHECKS.map(String::from).to_vec());
    let root = four.path();
    let executable = std::env::current_exe().expect("owned test command");
    let marker = root.join(".ai/fixture-fault-started");
    let rejected = retained_command(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--command",
            executable.to_str().expect("owned command path"),
            "--args=--exact,legacy_descriptor_fixture_child,--test-threads=1",
            "--timeout-seconds",
            "1",
        ],
    )
    .output()
    .unwrap();
    let blocked: Value = serde_json::from_slice(&rejected.stdout).unwrap();
    assert!(!rejected.status.success() && !marker.exists());
    assert_eq!(
        blocked["attempt"]["state"], "precondition_rejected",
        "{blocked}"
    );
    assert_eq!(blocked["processesSpawned"], 0);
    assert_eq!(blocked["attempt"]["processesSpawned"], 0);
    assert!(
        blocked["diagnostic"]
            .as_str()
            .unwrap()
            .contains("verification_command_not_declared"),
        "{blocked}"
    );
    let one = prepare(vec!["cargo --version".into()]);
    let output = retained_cli(
        one.path(),
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--command",
            "cargo",
            "--args=--version",
        ],
    );
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["processesSpawned"], 1, "{receipt}");
    assert_eq!(
        receipt["declaredCoverage"],
        ::serde_json::json!({
            "complete": true,
            "declaredInventory": ["project-command-0"],
            "inventory": ["project-command-0"],
            "level": "canonical_execution_nodes",
            "omitted": [],
            "selected": ["project-command-0"]
        }),
        "coverage is exact for this independent declared singleton, not the four required checks"
    );
}

#[cfg(not(target_os = "macos"))]
fn assert_retained_fault_attempt_and_retry(mode: &str) {
    let _case = case_step_trace::Scope::new("retained_fault", mode);
    if mode == "timeout" {
        assert_fault_coverage_boundaries();
    }
    let material = material_declaration();
    let mut checks = RETAINED_FIXTURE_CHECKS;
    checks[0] = &material;
    let fixture = case_step_trace::step("retained_fault", "prepare_fixture", || {
        retained_canonical_fixture_with_fault_budget(false, checks, true, true)
    });
    let root: &::std::path::Path = fixture.directory.path();
    assert_success(
        &retained_record_material(root, &retained_material_input(root)),
        "current material review before the controlled fault",
    );
    let before =
        repository::resolve_declared_verification_commands(root, WORK_ITEM_ID, false).unwrap();
    for (node, text) in before.commands.iter().zip(checks) {
        assert_eq!(
            (node.program.clone(), node.args.clone()),
            cockpit_protocol::parse_verification_argv(text).unwrap()
        );
    }
    let program = &before.commands[0];
    let failed_material = Command::new(&program.program)
        .args(&program.args)
        .current_dir(root)
        .env("CARGO_TARGET_DIR", root.join(".ai/fixture-target"))
        .env("RETAINED_FIXTURE_FAIL", "1")
        .output()
        .unwrap();
    assert!(
        !failed_material.status.success()
            && String::from_utf8_lossy(&failed_material.stdout)
                .contains("requested isolated fixture failure"),
        "{failed_material:?}"
    );
    let fault_span = case_step_trace::Scope::new("retained_fault", "execute_fault");
    let marker = root.join(".ai/fixture-fault-started");
    let failed = retained_command(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--node",
            "project-command-0",
            "--fresh",
            "--timeout-seconds",
            "1",
        ],
    )
    .env("WI1102_FAULT_MODE", mode)
    .env("WI1102_FAULT_MARKER", &marker)
    .output()
    .expect("actual bounded fault verification");
    drop(fault_span);
    let receipt_span = case_step_trace::Scope::new("retained_fault", "validate_fault_receipt");
    assert!(
        !failed.status.success(),
        "controlled fault returned success: {failed:?}"
    );
    let receipt: Value = serde_json::from_slice(&failed.stdout)
        .unwrap_or_else(|error| panic!("actual failed output: {error}; {failed:?}"));
    let _ = std::io::Write::write_fmt(
        &mut std::io::stderr().lock(),
        format_args!(
            "COCKPIT_RETAINED_FAULT:status={}:spawned={}:marker={}:record={}\n",
            failed.status,
            receipt["processesSpawned"],
            marker.is_file(),
            serde_json::json!({"timedOut":receipt["executionRecords"][0]["timedOut"],"exitCode":receipt["executionRecords"][0]["exitCode"],"cleanupUncertainty":receipt["executionRecords"][0]["cleanupUncertainty"],"elapsedMs":receipt["executionRecords"][0]["elapsedMs"]})
        ),
    );
    assert_eq!(receipt["passed"], false, "{receipt}");
    assert_eq!(receipt["processesSpawned"], 1, "{receipt}");
    assert_eq!(receipt["nodesReused"], 0);
    assert_eq!(receipt["receiptCandidates"], ::serde_json::json!([]));
    assert!(
        marker.is_file(),
        "the fault command, not merely its plan, ran"
    );
    let record = &receipt["executionRecords"][0];
    assert_eq!(
        record["timeoutSeconds"], 1,
        "the controlled fault must execute with the explicit one-second override"
    );
    assert_eq!(record["timedOut"], mode == "timeout");
    if mode == "signal" {
        assert_eq!(record["terminationSignal"], 15);
    }
    assert_eq!(record["exitCode"], Value::Null);
    #[cfg(target_os = "linux")]
    if mode == "timeout" {
        assert!(
            record["terminationSignal"]
                .as_i64()
                .is_some_and(|signal| signal > 0),
            "Linux owned wait must identify the timed-out child termination: {record}"
        );
        assert_eq!(
            record["cleanupUncertainty"],
            Value::Null,
            "Linux supervisor must confirm owned cleanup before retry: {record}"
        );
    }
    #[cfg(windows)]
    {
        assert_eq!(mode, "timeout");
        assert_eq!(
            record["cleanupUncertainty"]["phase"], "fallback_descendant_cleanup_unconfirmed",
            "Windows fallback may not promote direct-child reaping to a full descendant observation: {record}"
        );
    }
    let expected_attempt_state = if cfg!(windows) {
        "cleanup_unknown"
    } else {
        "execution_failed"
    };
    drop(receipt_span);
    let history_span = case_step_trace::Scope::new("retained_fault", "verify_failure_history");
    let evidence = root.join(".ai/evidence");
    let prefix = format!("{WORK_ITEM_ID}.verification-attempt.");
    let failed_attempts = fs::read_dir(&evidence)
        .expect("native attempts")
        .filter_map(|entry| {
            let path = entry.expect("entry").path();
            if !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".json"))
            {
                return None;
            }
            let bytes = fs::read(&path).expect("attempt bytes");
            let value: Value = serde_json::from_slice(&bytes).expect("native attempt");
            (value["state"] == expected_attempt_state && value["receipt"]["passed"] == false)
                .then_some((path, bytes, value))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        failed_attempts.len(),
        1,
        "actual fault must preserve the exact native attempt state {expected_attempt_state}"
    );
    let ids = [0, 1, 2, 3].map(|n| format!("project-command-{n}"));
    assert_eq!(
        receipt["declaredCoverage"],
        json!({
            "level":"canonical_execution_nodes", "declaredInventory":ids, "inventory":ids,
            "selected": &ids[..1],"omitted":&ids[1..],"complete":false
        })
    );
    let mut strict_receipt = receipt.clone();
    for projection_field in ["plannedNodes", "diagnosticSummary", "declaredCoverage"] {
        strict_receipt
            .as_object_mut()
            .expect("receipt object")
            .remove(projection_field)
            .expect("documented CLI projection field");
    }
    strict_receipt["workItemId"] = ::serde_json::json!(WORK_ITEM_ID);
    assert_eq!(failed_attempts[0].2["receipt"], strict_receipt);
    assert_eq!(
        failed_attempts[0].2["runtimeDigest"],
        ::serde_json::json!(candidate_runtime().runtime_digest)
    );
    let canonical = root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json"));
    assert_eq!(
        fs::read(&canonical).expect("old canonical"),
        fixture.old_evidence
    );
    assert!(
        !retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"])
            .status
            .success()
    );
    drop(history_span);
    let recovery_span = case_step_trace::Scope::new("retained_fault", "record_recovery");
    let contract = retained_document(root, "contract");
    let summary = retained_document(root, "summary");
    let outcome = retained_document(root, "outcome");
    let events = fs::read(root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.events.jsonl")))
        .expect("actual failure history");
    let runtime = candidate_runtime();
    record_recovery_decision(root, WORK_ITEM_ID, &::serde_json::json!({
        "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "retry",
        "workItemId": WORK_ITEM_ID, "repositoryId": repository_id(root),
        "predecessorWorkItemId": WORK_ITEM_ID,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).expect("Summary digest"),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).expect("Outcome digest"),
        "predecessorEventsDigest": Digest::sha256_bytes(&events),
        "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime.runtime_digest,
        "actor": "human:isolated-fixture", "authoritySource": "test-fixture:actual-fault",
        "reason": "Retry after the actual controlled timeout or signal; no old proof promotion.",
        "decidedAt": "2026-10-19T00:00:00Z", "resumeCondition": "Run all four declared checks"
    }), &runtime).expect("supported exact retry against actual failure");
    drop(recovery_span);
    let retry_span = case_step_trace::Scope::new("retained_fault", "execute_retry");
    let retry = retained_cli(
        root,
        &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
    );
    drop(retry_span);
    let after =
        repository::resolve_declared_verification_commands(root, WORK_ITEM_ID, false).unwrap();
    assert_eq!(after.contract_digest, before.contract_digest);
    assert_eq!(after.commands, before.commands);
    let wire: Value = serde_json::from_slice(&retry.stdout).expect("retry verification receipt");
    assert_eq!(
        wire["declaredCoverage"],
        json!({"level":"canonical_execution_nodes","declaredInventory":ids,"inventory":ids,"selected":ids,"omitted":[],"complete":true}),
        "{wire}"
    );
    #[cfg(windows)]
    {
        let wire: Value = serde_json::from_slice(&retry.stdout).expect("held retry receipt");
        assert!(
            !retry.status.success(),
            "unconfirmed custody must hold the exact retry: {wire}"
        );
        assert_eq!(wire["passed"], false);
        assert_eq!(wire["processesSpawned"], 3);
        assert_eq!(wire["nodesReused"], 0);
        let records = wire["executionRecords"]
            .as_array()
            .expect("four exact retry records");
        assert_eq!(records.len(), RETAINED_FIXTURE_CHECKS.len());
        for (index, record) in records.iter().enumerate() {
            assert_eq!(record["nodeId"], format!("project-command-{index}"));
            assert_eq!(
                record["timeoutSeconds"],
                cockpit_protocol::DEFAULT_VERIFICATION_TIMEOUT_SECONDS
            );
            assert_eq!(record["timedOut"], false);
            assert_eq!(record["spawned"], index != 0);
            assert_eq!(record["passed"], index != 0);
            assert_eq!(
                record["exitCode"],
                if index == 0 { Value::Null } else { json!(0) }
            );
        }
        let custody = cockpit_repository::work_item_process_cleanup_report(root, WORK_ITEM_ID)
            .expect("actual original process cleanup evidence");
        let unknown = custody["entries"]
            .as_array()
            .expect("cleanup entries")
            .iter()
            .filter(|entry| {
                entry["nodeId"] == "project-command-0"
                    && entry["cleanupUncertainty"]["phase"]
                        == "fallback_descendant_cleanup_unconfirmed"
            })
            .collect::<Vec<_>>();
        assert_eq!(unknown.len(), 1, "{custody}");
        let execution_id = unknown[0]["executionId"]
            .as_str()
            .expect("original execution identity");
        assert!(execution_id.parse::<Digest>().is_ok());
        let expected = format!(
            "verification_restart_held:project-command-0: prior execution {execution_id} has unconfirmed owned custody"
        );
        assert!(
            wire["diagnosticSummary"]
                .as_array()
                .expect("held diagnostic")
                .iter()
                .any(|diagnostic| {
                    diagnostic["nodeIds"] == json!(["project-command-0"])
                        && diagnostic["message"].as_str().is_some_and(|message| {
                            message.contains(&expected)
                                && message.contains("do not repeat the node")
                        })
                }),
            "{wire}"
        );
        assert_eq!(
            fs::read(&canonical).expect("old canonical remains"),
            fixture.old_evidence
        );
        assert_eq!(
            fs::read(&failed_attempts[0].0).expect("original failed attempt remains"),
            failed_attempts[0].1
        );
        assert_eq!(
            fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json"))
                .expect("original history"),
            fixture.old_evidence
        );
        assert_eq!(
            fs::read(root.join(".ai/evidence/fixture-preserved-blocked-outcome.json"))
                .expect("original Outcome"),
            fixture.old_outcome
        );
        assert!(
            !retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"])
                .status
                .success()
        );
        assert!(
            !retained_cli(root, &["archive", "--id", WORK_ITEM_ID, "--json"])
                .status
                .success()
        );
    }
    #[cfg(not(windows))]
    {
        if !retry.status.success() {
            let wire: Value =
                serde_json::from_slice(&retry.stdout).expect("failed exact retry receipt");
            let failures = wire["executionRecords"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|record| record["passed"] == false)
                .map(|record| {
                    let streams = ["stdout", "stderr"].map(|field| {
                        let bytes = record[field]
                            .as_str()
                            .and_then(|hex| hex::decode(hex).ok())
                            .unwrap_or_default();
                        String::from_utf8_lossy(&bytes).into_owned()
                    });
                    (
                        record["nodeId"].clone(),
                        record["timeoutSeconds"].clone(),
                        record["elapsedMs"].clone(),
                        record["timedOut"].clone(),
                        record["exitCode"].clone(),
                        record["terminationSignal"].clone(),
                        streams,
                    )
                })
                .collect::<Vec<_>>();
            panic!(
                "actual four declared checks after {mode} failed: status={} diagnostic={} failed_nodes={failures:?} stderr={}",
                retry.status,
                wire["diagnosticSummary"],
                String::from_utf8_lossy(&retry.stderr)
            );
        }
        let _final_span =
            case_step_trace::Scope::new("retained_fault", "verify_retry_finish_archive");
        let current: Value = serde_json::from_slice(&fs::read(&canonical).expect("new canonical"))
            .expect("new current envelope");
        assert_eq!(current["passed"], true);
        assert_eq!(
            current["runtimeDigest"],
            ::serde_json::json!(runtime.runtime_digest)
        );
        assert_eq!(current["receipt"]["nodesExecuted"], 4);
        assert_eq!(current["receipt"]["processesSpawned"], 4);
        assert_eq!(current["receipt"]["nodesReused"], 0);
        let retry_records = current["receipt"]["executionRecords"]
            .as_array()
            .expect("fresh retry records");
        assert_eq!(retry_records.len(), RETAINED_FIXTURE_CHECKS.len());
        for record in retry_records {
            assert_eq!(
                record["timeoutSeconds"],
                cockpit_protocol::DEFAULT_VERIFICATION_TIMEOUT_SECONDS,
                "the explicit fault timeout must not constrain the fresh checks: {record}"
            );
            assert_eq!(record["timedOut"], false, "{record}");
        }
        assert_eq!(
            fs::read(&failed_attempts[0].0).expect("preserved actual failure"),
            failed_attempts[0].1
        );
        assert_eq!(
            fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json"))
                .expect("original history"),
            fixture.old_evidence
        );
        assert_eq!(
            fs::read(root.join(".ai/evidence/fixture-preserved-blocked-outcome.json"))
                .expect("original Outcome"),
            fixture.old_outcome
        );
        assert_success(
            &retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"]),
            "finish only after four actual passes",
        );
        assert_success(
            &retained_cli(root, &["archive", "--id", WORK_ITEM_ID, "--json"]),
            "archive only after actual finish",
        );
    }
}

fn assert_retained_real_failure_and_retry(fixture: RetainedCanonicalFixture) {
    let root: &::std::path::Path = fixture.directory.path();
    assert_success(
        &retained_record_material(root, &retained_material_input(root)),
        "current material decision before any retry",
    );
    let failed = retained_command(
        root,
        &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
    )
    .env("RETAINED_FIXTURE_FAIL", "1")
    .output()
    .expect("actual failing fixture verification");
    assert!(
        !failed.status.success(),
        "a real required-check failure must remain failed"
    );
    let failed_result: Value =
        serde_json::from_slice(&failed.stdout).expect("failed execution result");
    assert!(
        failed_result["processesSpawned"].as_u64().unwrap_or(0) > 0,
        "{failed_result}"
    );
    assert_eq!(failed_result["passed"], false);
    assert_eq!(
        fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("old canonical survives failed execution"),
        fixture.old_evidence
    );
    assert!(
        !retained_cli(root, &["finish", "--id", WORK_ITEM_ID, "--json"])
            .status
            .success()
    );
    let contract = retained_document(root, "contract");
    let summary = retained_document(root, "summary");
    let outcome = retained_document(root, "outcome");
    let events = fs::read(root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.events.jsonl")))
        .expect("actual native failure events");
    let runtime = candidate_runtime();
    record_recovery_decision(root, WORK_ITEM_ID, &::serde_json::json!({
        "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "retry",
        "workItemId": WORK_ITEM_ID, "repositoryId": repository_id(root),
        "predecessorWorkItemId": WORK_ITEM_ID,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).expect("Summary digest"),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).expect("Outcome digest"),
        "predecessorEventsDigest": Digest::sha256_bytes(&events),
        "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime.runtime_digest,
        "actor": "human:isolated-fixture", "authoritySource": "test-fixture:actual-failed-check",
        "reason": "Retry the actual failed fixture execution after current material review; not a material bypass.",
        "decidedAt": "2026-10-19T00:00:00Z", "resumeCondition": "Run one fresh replacement fixture cycle"
    }), &runtime).expect("exact native retry after actual failure");
    assert_success(
        &retained_cli(
            root,
            &["verify", "--work-item", WORK_ITEM_ID, "--workers", "1"],
        ),
        "fresh exact retry without the fixture failure",
    );
    let current: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")))
            .expect("new canonical"),
    )
    .expect("new envelope");
    assert_eq!(current["receipt"]["nodesExecuted"], 4);
    assert_eq!(current["receipt"]["nodesReused"], 0);
    assert_eq!(current["passed"], true);
    assert_ne!(
        retained_document(root, "summary")["recoveryRetryPending"],
        true
    );
}

fn copy_retained_fixture(source: &RetainedCanonicalFixture) -> RetainedCanonicalFixture {
    fn copy_directory(source: &Path, target: &Path, relative: &Path) {
        for entry in fs::read_dir(source).expect("fixture directory") {
            let entry = entry.expect("fixture entry");
            let relative = relative.join(entry.file_name());
            if relative == Path::new(".ai/fixture-target") {
                continue;
            }
            let destination = target.join(entry.file_name());
            let kind = entry.file_type().expect("fixture entry type");
            if kind.is_dir() {
                fs::create_dir(&destination).expect("fixture copy directory");
                copy_directory(&entry.path(), &destination, &relative);
            } else {
                assert!(kind.is_file(), "fixture copies must not follow symlinks");
                fs::copy(entry.path(), destination).expect("exact fixture file copy");
            }
        }
    }
    let directory = tempfile::tempdir().expect("isolated negative copy");
    copy_directory(source.directory.path(), directory.path(), Path::new(""));
    RetainedCanonicalFixture {
        directory,
        old_evidence: source.old_evidence.clone(),
        old_outcome: source.old_outcome.clone(),
    }
}

fn assert_retained_history_rejection(baseline: &RetainedCanonicalFixture, case: &str) {
    let _case = case_step_trace::Scope::new("retained_rejection", case);
    let fixture = case_step_trace::step(case, "copy_fixture", || copy_retained_fixture(baseline));
    let root: &::std::path::Path = fixture.directory.path();
    let initial_span = case_step_trace::Scope::new(case, "initial_status");
    let initial = retained_cli(
        root,
        &["work-item", "status", "--id", WORK_ITEM_ID, "--json"],
    );
    assert_success(
        &initial,
        "read copied fixture admission before negative mutation",
    );
    let initial: Value = serde_json::from_slice(&initial.stdout).expect("initial copied status");
    assert!(
        initial["safeActions"]
            .as_array()
            .expect("actions")
            .contains(&json!("record_material_review_decision")),
        "copy must be eligible before its single negative mutation: {initial}"
    );
    drop(initial_span);
    let mut input = case_step_trace::step(case, "material_input", || retained_material_input(root));
    let mutation_span = case_step_trace::Scope::new(case, "mutate_fixture");
    let path = root.join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json"));
    let mut envelope: Value = serde_json::from_slice(&fixture.old_evidence).expect("old envelope");
    match case {
        "foreign_repository" => {
            envelope["repositoryId"] = json!(Digest::sha256_bytes(b"foreign repo"))
        }
        "foreign_work_item" => envelope["workItemId"] = json!("WI-FOREIGN"),
        "non_predecessor" => {
            envelope["contractDigest"] = json!(Digest::sha256_bytes(b"not an ancestor Contract"))
        }
        "receipt_digest" => {
            envelope["receiptDigest"] = json!(Digest::sha256_bytes(b"wrong receipt digest"))
        }
        "nested_failure" => {
            envelope["receipt"]["results"][0]["passed"] = json!(false);
            envelope["receiptDigest"] =
                json!(cockpit_protocol::digest_json(&envelope["receipt"]).expect("digest"));
        }
        "missing_coverage_manifest"
        | "wrong_command_without_manifest"
        | "wrong_command_then_remove_manifest" => {
            let manifest = envelope["receipt"]["planReceipt"].get("coverageManifest");
            if case != "wrong_command_without_manifest" {
                assert!(
                    manifest.is_some(),
                    "deletion must mutate a real native manifest"
                );
            }
            let node = manifest
                .and_then(|m| m["nodeIds"][0].as_str())
                .map(str::to_owned);
            if case != "missing_coverage_manifest" {
                let records = envelope["receipt"]["executionRecords"]
                    .as_array_mut()
                    .expect("records");
                let record = if let Some(node) = node {
                    records
                        .iter_mut()
                        .find(|r| r["nodeId"] == node)
                        .expect("manifest node record")
                } else {
                    &mut records[0]
                };
                record["commandDigest"] = json!(Digest::sha256_bytes(
                    b"different command with valid digest format"
                ));
            }
            if case != "wrong_command_without_manifest" {
                envelope["receipt"]["planReceipt"]
                    .as_object_mut()
                    .expect("plan")
                    .remove("coverageManifest");
            }
            envelope["receiptDigest"] =
                json!(cockpit_protocol::digest_json(&envelope["receipt"]).expect("digest"));
        }
        "missing_execution_records"
        | "failed_execution_exit"
        | "plan_result_mismatch"
        | "missing_bound_plan" => {
            match case {
                "missing_execution_records" => envelope["receipt"]["executionRecords"] = json!([]),
                "failed_execution_exit" => {
                    envelope["receipt"]["executionRecords"][0]["exitCode"] = json!(23)
                }
                "plan_result_mismatch" => {
                    envelope["receipt"]["planReceipt"]["executedNodes"][0] = json!("foreign-node")
                }
                "missing_bound_plan" => {
                    envelope["receipt"]
                        .as_object_mut()
                        .expect("receipt")
                        .remove("planReceipt");
                }
                _ => unreachable!(),
            }
            envelope["receiptDigest"] =
                json!(cockpit_protocol::digest_json(&envelope["receipt"]).expect("digest"));
        }
        "missing_original_attempt"
        | "tampered_original_attempt"
        | "foreign_command_argv_rehashed_attempt"
        | "duplicate_attempt_keys"
        | "symlink_original_attempt" => {
            let prefix = format!("{WORK_ITEM_ID}.verification-attempt.");
            let attempt_path = fs::read_dir(root.join(".ai/evidence"))
                .expect("evidence")
                .map(|entry| entry.expect("entry").path())
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".json"))
                        && serde_json::from_slice::<Value>(&fs::read(path).expect("attempt"))
                            .is_ok_and(|value| {
                                value["passed"] == true && value["receipt"] == envelope["receipt"]
                            })
                })
                .expect("original native matching execution attempt");
            let bytes = fs::read(&attempt_path).expect("attempt bytes");
            let preserved = attempt_path.with_extension("json.preserved");
            fs::rename(&attempt_path, &preserved).expect("preserve original in negative copy");
            if matches!(
                case,
                "tampered_original_attempt" | "foreign_command_argv_rehashed_attempt"
            ) {
                let mut attempt: Value = serde_json::from_slice(&bytes).expect("attempt JSON");
                if case == "tampered_original_attempt" {
                    attempt["commands"][0]["commandDigest"] =
                        json!(Digest::sha256_bytes(b"different native command"));
                } else {
                    attempt["commands"][0]["args"][0] = json!("metadata");
                }
                attempt.as_object_mut().expect("object").remove("attemptId");
                let digest = cockpit_protocol::digest_json(&attempt).expect("attempt digest");
                attempt["attemptId"] = json!(digest);
                let name = format!(
                    "{prefix}{}.json",
                    digest.as_str().strip_prefix("sha256:").expect("hex")
                );
                fs::write(
                    root.join(".ai/evidence").join(name),
                    serde_json::to_vec_pretty(&attempt).expect("JSON"),
                )
                .expect("rehash negative sidecar");
            } else if case == "duplicate_attempt_keys" {
                let text = String::from_utf8(bytes).expect("UTF8");
                fs::write(
                    attempt_path,
                    format!(
                        "{{\"passed\":true,{}",
                        text.trim_start().strip_prefix('{').expect("object")
                    ),
                )
                .expect("duplicate sidecar keys");
            } else if case == "symlink_original_attempt" {
                #[cfg(unix)]
                std::os::unix::fs::symlink(preserved, attempt_path)
                    .expect("negative sidecar symlink");
                #[cfg(not(unix))]
                panic!("symlink mutation is Unix-only");
            }
        }
        "producer_runtime_identity" => {
            envelope["runtimeDigest"] = json!(Digest::sha256_bytes(b"wrong producer"))
        }
        "unsupported_schema" => envelope["evidenceSchemaVersion"] = json!(99),
        "unsupported_protocol" => envelope["protocolVersion"] = json!(99),
        "legacy_untyped" => envelope["captureMode"] = json!("legacy_untyped"),
        "digest_only" => {
            envelope["captureMode"] = json!("digest_only");
            envelope
                .as_object_mut()
                .expect("envelope")
                .remove("receipt");
        }
        "bad_marker" | "bad_transition" | "missing_current_review" => {
            let summary_path =
                root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
            let mut summary = retained_document(root, "summary");
            if case == "bad_marker" {
                summary["verificationInvalidatedByContractAmendment"]["contractHash"] =
                    json!(Digest::sha256_bytes(b"wrong marker"));
            } else if case == "bad_transition" {
                summary["checkpointEvidence"]
                    .as_array_mut()
                    .expect("checkpoints")
                    .last_mut()
                    .expect("revalidation")["previousContractHash"] =
                    json!(Digest::sha256_bytes(b"wrong transition"));
            } else {
                summary
                    .as_object_mut()
                    .expect("Summary")
                    .remove("decisionEvidence");
            }
            fs::write(
                summary_path,
                serde_json::to_vec_pretty(&summary).expect("Summary JSON"),
            )
            .expect("negative fixture mutation");
        }
        "bad_journal" => {
            let directory = root.join(format!(".ai/evidence/{WORK_ITEM_ID}.contract-amendments"));
            let committed = directory.join("00000002.committed.json");
            let mut value: Value =
                serde_json::from_slice(&fs::read(&committed).expect("committed record"))
                    .expect("record JSON");
            value["receipt"]["journalDigest"] = json!(Digest::sha256_bytes(b"wrong journal"));
            fs::write(
                committed,
                serde_json::to_vec_pretty(&value).expect("record JSON"),
            )
            .expect("negative journal mutation");
        }
        "dirty_source" => {
            fs::write(root.join("tests/material.rs"), "fn changed() {}\n").expect("dirty source")
        }
        "finding" => {
            fs::write(root.join("tests/material.rs"), include_str!("../../../tests/conformance/fixtures/repository-prompt-injection/repository/material.txt"))
                .expect("isolated Finding fixture");
            git(root, &["add", "tests/material.rs"]);
            git(root, &["commit", "-qm", "isolated committed Finding"]);
        }
        "stale_request" => input["requestDigest"] = json!(Digest::sha256_bytes(b"stale request")),
        "invalid_retry" => fs::write(
            root.join(format!(".ai/decisions/{WORK_ITEM_ID}.recovery.json")),
            br#"{"decision":"retry","fixture":"invalid"}"#,
        )
        .expect("invalid retry fixture"),
        "malformed_json" | "duplicate_keys" => {}
        #[cfg(unix)]
        "symlink" => {
            fs::remove_file(&path).expect("isolated negative only");
            std::os::unix::fs::symlink(
                root.join(".ai/evidence/fixture-preserved-old-cycle.json"),
                &path,
            )
            .expect("negative symlink fixture");
        }
        _ => panic!("unknown rejection case {case}"),
    }
    if matches!(case, "malformed_json") {
        fs::write(&path, b"{").expect("malformed envelope");
    } else if case == "duplicate_keys" {
        let text = serde_json::to_string(&envelope).expect("envelope");
        fs::write(&path, format!("{{\"passed\":true,{}", &text[1..]))
            .expect("duplicate-key envelope");
    } else if case != "symlink" {
        fs::write(
            &path,
            serde_json::to_vec_pretty(&envelope).expect("envelope JSON"),
        )
        .expect("negative envelope fixture");
    }
    drop(mutation_span);
    let record_span = case_step_trace::Scope::new(case, "record_and_check_rejection");
    let summary_before =
        fs::read(root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json")))
            .expect("Summary before rejection");
    let record = retained_record_material(root, &input);
    assert!(
        !record.status.success(),
        "{case} unexpectedly admitted material: {}",
        String::from_utf8_lossy(&record.stdout)
    );
    assert_eq!(
        fs::read(root.join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json")))
            .expect("Summary after rejection"),
        summary_before,
        "{case}"
    );
    let request_hex = input["requestDigest"]
        .as_str()
        .expect("request digest")
        .strip_prefix("sha256:")
        .expect("digest prefix");
    assert!(
        !root
            .join(format!(
                ".ai/evidence/material-inspection-review/{WORK_ITEM_ID}/{request_hex}.json"
            ))
            .exists(),
        "{case} published a successful current material receipt"
    );
    drop(record_span);
    let plan_span = case_step_trace::Scope::new(case, "verify_plan_and_preserved_bytes");
    let plan = retained_cli(
        root,
        &[
            "verify",
            "--work-item",
            WORK_ITEM_ID,
            "--workers",
            "1",
            "--plan-only",
        ],
    );
    assert!(
        !plan.status.success(),
        "{case} unexpectedly admitted verification"
    );
    let output: Value = serde_json::from_slice(&plan.stdout).expect("precondition rejection JSON");
    let processes = output
        .pointer("/attempt/processesSpawned")
        .or_else(|| output.get("processesSpawned"));
    assert_eq!(processes, Some(&json!(0)), "{case}: {output}");
    assert_eq!(
        fs::read(root.join(".ai/evidence/fixture-preserved-old-cycle.json"))
            .expect("retained original"),
        fixture.old_evidence,
        "{case}"
    );
    drop(plan_span);
    case_step_trace::step(case, "cleanup_fixture", || drop(fixture));
}

#[test]
fn a_retained_history_recovery_rejects_corruption_foreign_bindings_and_unauthorized_inputs() {
    let _case = case_step_trace::Scope::new("retained_rejection", "full_matrix");
    let fixture = case_step_trace::step(
        "retained_rejection",
        "baseline_fixture",
        retained_canonical_amendment_fixture,
    );
    for case in [
        "foreign_repository",
        "foreign_work_item",
        "non_predecessor",
        "receipt_digest",
        "nested_failure",
        "missing_execution_records",
        "failed_execution_exit",
        "plan_result_mismatch",
        "missing_bound_plan",
        "missing_original_attempt",
        "tampered_original_attempt",
        "foreign_command_argv_rehashed_attempt",
        "duplicate_attempt_keys",
        "producer_runtime_identity",
        "unsupported_schema",
        "unsupported_protocol",
        "legacy_untyped",
        "digest_only",
        "bad_marker",
        "bad_transition",
        "bad_journal",
        "dirty_source",
        "finding",
        "missing_current_review",
        "stale_request",
        "invalid_retry",
        "malformed_json",
        "duplicate_keys",
    ] {
        assert_retained_history_rejection(&fixture, case);
    }
}

#[cfg(unix)]
#[test]
fn retained_history_recovery_rejects_symlinked_canonical_verification() {
    let fixture = retained_canonical_amendment_fixture();
    assert_retained_history_rejection(&fixture, "symlink");
    assert_retained_history_rejection(&fixture, "symlink_original_attempt");
}

#[test]
fn retained_history_rejects_removing_a_native_manifest_and_rehashing_the_receipt() {
    let mut checks = RETAINED_FIXTURE_CHECKS;
    checks[2] = "cargo test --workspace --locked --offline";
    let fixture = retained_canonical_fixture_with_checks(false, checks);
    let old: Value = serde_json::from_slice(&fixture.old_evidence).expect("old envelope");
    assert!(old["receipt"]["planReceipt"]["coverageManifest"].is_object());
    assert_retained_history_rejection(&fixture, "missing_coverage_manifest");
    assert_retained_history_rejection(&fixture, "wrong_command_then_remove_manifest");
}

#[test]
fn retained_history_rejects_unbound_command_digest_in_native_nonpartitioned_receipt() {
    let fixture = retained_canonical_amendment_fixture();
    let old: Value = serde_json::from_slice(&fixture.old_evidence).expect("old envelope");
    assert!(
        old["receipt"]["planReceipt"]
            .get("coverageManifest")
            .is_none()
    );
    assert_retained_history_rejection(&fixture, "wrong_command_without_manifest");
}

fn material_review_step<T>(phase: &str, run: impl FnOnce() -> T) -> T {
    case_step_trace::step("material_review", phase, run)
}

fn material_review_cli(phase: &str, args: &[&str]) -> Output {
    material_review_step(phase, || run_cli(args))
}

fn material_review_mcp(
    phase: &str,
    root: &Path,
    runtime: &RuntimeContext,
    name: &str,
    arguments: Value,
) -> Value {
    material_review_step(phase, || mcp_call(root, runtime, name, arguments))
}

fn material_review_git(phase: &str, root: &Path, args: &[&str]) {
    material_review_step(phase, || git(root, args));
}

fn assert_blocked_material_recovery_adapters(record_via_mcp: bool) {
    let label = if record_via_mcp {
        "mcp_case"
    } else {
        "cli_case"
    };
    let _case = case_step_trace::Scope::new("material_review", label);
    let directory = material_review_step("prepare_fixture", repository);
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
    let amended = material_review_mcp(
        "amend_initial_contract",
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
        &material_review_cli(
            "initial_preflight",
            &["preflight", "--repo", repo, "--contract", &relative],
        ),
        "initial fixture preflight",
    );
    confirm_current_fixture_preflight(root);
    assert_success(
        &material_review_cli(
            "initial_checkpoint",
            &["checkpoint", "--repo", repo, "--id", WORK_ITEM_ID],
        ),
        "fixture checkpoint",
    );
    let failed = material_review_cli(
        "confirm_blocked_finish",
        &["finish", "--repo", repo, "--id", WORK_ITEM_ID],
    );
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
    material_review_git("stage_material", root, &["add", "-A"]);
    material_review_git(
        "commit_material",
        root,
        &["commit", "-qm", "commit reviewable material"],
    );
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
    let amended = material_review_mcp(
        "amend_material_scope",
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
        &material_review_cli(
            "preflight_amended_scope",
            &["preflight", "--repo", repo, "--contract", &relative],
        ),
        "current amended preflight",
    );
    let before = material_review_cli(
        "read_status_before_review",
        &[
            "work-item",
            "status",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--json",
        ],
    );
    assert_success(&before, "status before current human review");
    let before: Value = serde_json::from_slice(&before.stdout).expect("status JSON");
    assert!(
        !before["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("record_material_review_decision"))
    );
    confirm_current_fixture_preflight(root);
    let status = material_review_cli(
        "read_cli_status_after_review",
        &[
            "work-item",
            "status",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--json",
        ],
    );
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
    let mcp_status = material_review_mcp(
        "read_mcp_status_after_review",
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

    let cli_plan = material_review_cli(
        "read_cli_review_plan",
        &[
            "work-item",
            "material-review",
            "plan",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
        ],
    );
    assert_success(&cli_plan, "CLI material plan");
    let cli_plan: Value = serde_json::from_slice(&cli_plan.stdout).expect("CLI plan JSON");
    let mcp_plan = material_review_mcp(
        "read_mcp_review_plan",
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
    let stale_cli = material_review_cli(
        "reject_stale_cli_input",
        &[
            "work-item",
            "material-review",
            "record",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--input",
            stale_file.path().to_str().expect("stale input path"),
        ],
    );
    assert!(
        !stale_cli.status.success(),
        "foreign material request must fail"
    );
    let stale_mcp = material_review_mcp(
        "reject_stale_mcp_input",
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
        let recorded = material_review_mcp(
            "record_current_review_mcp",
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
        let recorded = material_review_cli(
            "record_current_review_cli",
            &[
                "work-item",
                "material-review",
                "record",
                "--repo",
                repo,
                "--id",
                WORK_ITEM_ID,
                "--input",
                input_file.path().to_str().expect("input path"),
            ],
        );
        assert_success(&recorded, "CLI typed material receipt");
    }
    let after = material_review_mcp(
        "read_final_mcp_status",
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
    let cli_after = material_review_cli(
        "read_final_cli_status",
        &[
            "work-item",
            "status",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--json",
        ],
    );
    assert_success(&cli_after, "CLI status after typed material receipt");
    let cli_after: Value = serde_json::from_slice(&cli_after.stdout).expect("CLI status JSON");
    assert_eq!(cli_after["safeActions"], after["safeActions"]);
    let summary_before_replay = fs::read(&summary_path).expect("Summary after material receipt");
    let replay = material_review_mcp(
        "reject_mcp_replay",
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

fn mcp_call(root: &Path, runtime: &RuntimeContext, name: &str, arguments: Value) -> Value {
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
