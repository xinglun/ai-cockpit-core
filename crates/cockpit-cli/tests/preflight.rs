#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

fn commit_baseline(root: &std::path::Path) {
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(root)
                .status()
                .expect("git config")
                .success()
        );
    }
    fs::write(root.join("README.md"), "fixture baseline\n").expect("baseline README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(root)
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "fixture baseline"])
            .current_dir(root)
            .status()
            .expect("git commit baseline")
            .success()
    );
}

fn downgrade_to_schema_one(root: &std::path::Path) {
    for name in ["project.json", "agent-interface.json"] {
        let path = root.join(".ai").join(name);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("protocol JSON")).expect("JSON");
        value
            .as_object_mut()
            .expect("object")
            .remove("repositorySchemaVersion");
        fs::write(&path, serde_json::to_vec_pretty(&value).expect("JSON")).expect("write JSON");
    }
    let config = root.join(".ai/cockpit.toml");
    let text = fs::read_to_string(&config).expect("config");
    fs::write(
        config,
        text.lines()
            .filter(|line| !line.starts_with("repository_schema_version"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .expect("write config");
}

fn set_schema_version(root: &std::path::Path, version: u64) {
    for name in ["project.json", "agent-interface.json"] {
        let path = root.join(".ai").join(name);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("protocol JSON")).expect("JSON");
        value
            .as_object_mut()
            .expect("object")
            .insert("repositorySchemaVersion".into(), version.into());
        fs::write(&path, serde_json::to_vec_pretty(&value).expect("JSON")).expect("write JSON");
    }
    let config = root.join(".ai/cockpit.toml");
    let text = fs::read_to_string(&config).expect("config");
    fs::write(
        config,
        text.lines()
            .map(|line| {
                if line.starts_with("repository_schema_version") {
                    format!("repository_schema_version = {version}")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .expect("write config");
}

#[test]
fn preflight_reports_missing_evidence_without_permitting_an_unbound_contract() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-preflight-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let contract_path = directory.join("contract.json");
    fs::write(&contract_path, r#"{
      "protocolVersion": 1,
      "repositoryId": "fixture",
      "intent": "verify a bounded change",
      "goal": "exercise preflight",
      "scope": ["contract.json"],
      "outOfScope": [".git/**"],
      "risk": "normal",
      "authority": "authorized",
      "acceptanceCriteria": ["verification"],
      "requiredEvidenceClasses": ["verification"],
      "baseRevision": "0123456",
      "projectProfileDigest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "repositorySnapshotDigest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    }"#).expect("contract");
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract"])
        .arg(&contract_path)
        .output()
        .expect("run preflight");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["state"], "red");
    assert!(
        json["blockers"]
            .as_array()
            .expect("blockers")
            .iter()
            .any(|value| value == "scope_path_evidence_unavailable")
    );
    let unknowns = json["unknowns"].as_array().expect("unknowns");
    assert!(
        unknowns
            .iter()
            .any(|value| value == "material_review_projection_unavailable")
    );
    assert!(
        unknowns
            .iter()
            .any(|value| value == "required_evidence_missing")
    );
    let actions = json["safe_actions"].as_array().expect("safe actions");
    assert!(
        actions
            .iter()
            .any(|value| value == "collect_required_evidence")
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("repeat the same preflight invocation"),
        "{output:?}"
    );
    let recheck = Command::new(crate::stable_fixture_cli::path())
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract"])
        .arg(&contract_path)
        .output()
        .expect("rerun the same preflight");
    assert!(recheck.status.success(), "{recheck:?}");
    let recheck: serde_json::Value = serde_json::from_slice(&recheck.stdout).expect("recheck");
    assert_eq!(recheck["state"], "red");
    assert_eq!(recheck["changedPaths"], serde_json::json!([]));
    assert!(
        recheck["unknowns"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "required_evidence_missing")
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn repeated_preflight_is_idempotent_and_reports_written_paths() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-preflight-idempotent-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&directory)
            .status()
            .expect("git init")
            .success()
    );
    commit_baseline(&directory);
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(
        attach.status.success(),
        "{}",
        String::from_utf8_lossy(&attach.stderr)
    );
    let start = Command::new(binary)
        .args(["start", "--deliverable", "repository_work", "--repo"])
        .arg(&directory)
        .args([
            "--id",
            "WI-PREFLIGHT-IDEMPOTENT",
            "--intent",
            "verify preflight writes",
            "--goal",
            "repeat preflight without incidental writes",
            "--scope",
            "src/**",
            "--out-of-scope",
            "target/**",
            "--acceptance",
            "preflight is idempotent",
            "--authority",
            "authorized",
            "--required-evidence",
            "verification",
        ])
        .output()
        .expect("start");
    assert!(
        start.status.success(),
        "{}",
        String::from_utf8_lossy(&start.stderr)
    );

    let observer_cache = directory.join(".ai/decisions/observer-snapshot.json");
    let observer_cache_before = fs::read(&observer_cache).ok();
    let summary = directory.join(".ai/work-items/active/WI-PREFLIGHT-IDEMPOTENT.summary.json");
    let contract = ".ai/work-items/active/WI-PREFLIGHT-IDEMPOTENT.contract.json";
    let first = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract", contract])
        .output()
        .expect("first preflight");
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_json: serde_json::Value = serde_json::from_slice(&first.stdout).expect("first JSON");
    assert!(
        first_json["changedPaths"]
            .as_array()
            .expect("first changedPaths")
            .iter()
            .any(|path| path == ".ai/work-items/active/WI-PREFLIGHT-IDEMPOTENT.summary.json")
    );
    let summary_after_first = fs::read(&summary).expect("first summary");
    let observer_cache_after_first = fs::read(&observer_cache).ok();
    assert_eq!(observer_cache_after_first, observer_cache_before);

    std::thread::sleep(std::time::Duration::from_millis(5));
    let second = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract", contract])
        .output()
        .expect("second preflight");
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let second_json: serde_json::Value =
        serde_json::from_slice(&second.stdout).expect("second JSON");
    assert_eq!(second_json["changedPaths"], serde_json::json!([]));
    assert_eq!(
        fs::read(&summary).expect("second summary"),
        summary_after_first
    );
    assert_eq!(fs::read(&observer_cache).ok(), observer_cache_after_first);
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn preflight_and_status_share_versioned_action_admission() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-preflight-admission-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&directory)
            .status()
            .expect("git init")
            .success()
    );
    commit_baseline(&directory);
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(
        attach.status.success(),
        "{}",
        String::from_utf8_lossy(&attach.stderr)
    );
    let start = Command::new(binary)
        .args(["start", "--deliverable", "repository_work", "--repo"])
        .arg(&directory)
        .args([
            "--id",
            "WI-PREFLIGHT-ADMISSION",
            "--intent",
            "verify shared action admission",
            "--goal",
            "keep preflight, status, and rejection aligned",
            "--scope",
            "src/**",
            "--out-of-scope",
            "target/**",
            "--acceptance",
            "action admission is shared",
            "--authority",
            "authorized",
            "--required-evidence",
            "verification",
        ])
        .output()
        .expect("start");
    assert!(
        start.status.success(),
        "{}",
        String::from_utf8_lossy(&start.stderr)
    );

    let preflight = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args([
            "--contract",
            ".ai/work-items/active/WI-PREFLIGHT-ADMISSION.contract.json",
        ])
        .output()
        .expect("preflight");
    assert!(
        preflight.status.success(),
        "{}",
        String::from_utf8_lossy(&preflight.stderr)
    );
    let preflight_json: serde_json::Value =
        serde_json::from_slice(&preflight.stdout).expect("preflight JSON");
    let status = Command::new(binary)
        .args(["work-item", "status", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-PREFLIGHT-ADMISSION", "--json"])
        .output()
        .expect("status");
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let status_json: serde_json::Value =
        serde_json::from_slice(&status.stdout).expect("status JSON");

    assert_eq!(
        preflight_json["actionAdmission"], status_json,
        "preflight must return the same versioned blockers, safe actions, and next-action projection as status"
    );
    assert!(status_json["actionExplanation"]["admissionDigest"].is_string());
    assert!(status_json["actionExplanation"]["recommendedAction"].is_string());
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn preflight_turns_green_after_matching_verification_evidence() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-preflight-green-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    commit_baseline(&directory);
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    let start = Command::new(binary)
        .args(["start", "--deliverable", "repository_work", "--repo"])
        .arg(&directory)
        .args([
            "--id",
            "WI-PREFLIGHT",
            "--intent",
            "verify",
            "--goal",
            "green after evidence",
            "--scope",
            "src/**",
            "--out-of-scope",
            "target/**",
            "--acceptance",
            "verification passes",
            "--authority",
            "authorized",
            "--required-evidence",
            "verification",
        ])
        .output()
        .expect("start");
    assert!(
        start.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&start.stderr)
    );
    let initial_preflight = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args([
            "--contract",
            ".ai/work-items/active/WI-PREFLIGHT.contract.json",
        ])
        .output()
        .expect("initial preflight");
    assert!(initial_preflight.status.success());
    let initial_preflight: serde_json::Value =
        serde_json::from_slice(&initial_preflight.stdout).expect("initial preflight JSON");
    assert_eq!(
        initial_preflight["executionChecklist"]["evidence"][0]["status"],
        "pending_generation"
    );
    let checkpoint = Command::new(binary)
        .args(["checkpoint", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-PREFLIGHT"])
        .output()
        .expect("checkpoint");
    assert!(
        checkpoint.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&checkpoint.stderr)
    );
    let verify = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-PREFLIGHT", "--command", "true"])
        .output()
        .expect("verify");
    assert!(verify.status.success());
    let output = Command::new(binary)
        .args(["work-item", "status", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-PREFLIGHT", "--json"])
        .output()
        .expect("status after verification");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["governanceState"], "green");
    assert_eq!(json["verification"], "verified");
    assert_eq!(json["evidenceFreshness"]["state"], "fresh");
    assert!(!json["blocking"].as_bool().unwrap());
    assert!(json["blockers"].as_array().expect("blockers").is_empty());
    assert!(
        !json["unknowns"]
            .as_array()
            .expect("unknowns")
            .iter()
            .any(|value| value == "evidence_stale"),
        "current verification evidence must not remain stale: {json:#?}"
    );
    assert!(
        json["safeActions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "finish")
    );
    assert!(
        !json["safeActions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "run_preflight")
    );
    assert_eq!(json["actionExplanation"]["admissionState"], "allowed");
    fs::create_dir_all(directory.join("src")).expect("source directory");
    let source = directory.join("src/lib.rs");
    fs::write(&source, "pub const FIXTURE: u8 = 1;\n").expect("changed in-scope source");
    let summary = directory.join(".ai/work-items/active/WI-PREFLIGHT.summary.json");
    let before_status = fs::read(&summary).expect("summary before read-only status");
    let stale = Command::new(binary)
        .args(["work-item", "status", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-PREFLIGHT", "--json"])
        .output()
        .expect("status after in-scope change");
    assert!(stale.status.success(), "{stale:?}");
    let stale: serde_json::Value = serde_json::from_slice(&stale.stdout).expect("stale status");
    assert_eq!(
        stale["evidenceFreshness"]["state"], "stale_or_invalid",
        "{stale:#}"
    );
    assert!(
        !stale["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "finish"),
        "stale verification must not authorize finish: {stale:#}"
    );
    assert_eq!(
        fs::read(summary).expect("summary after status"),
        before_status
    );
    fs::remove_file(source).expect("restore fixture source");
    let finish = Command::new(binary)
        .args(["finish", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-PREFLIGHT"])
        .output()
        .expect("finish");
    assert!(
        finish.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&finish.stderr)
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn preflight_rejects_a_repository_that_requires_migration() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-preflight-migration-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    let start = Command::new(binary)
        .args(["start", "--deliverable", "repository_work", "--repo"])
        .arg(&directory)
        .args([
            "--id",
            "WI-MIGRATION-PREFLIGHT",
            "--intent",
            "verify",
            "--goal",
            "migration gate",
            "--scope",
            "src/**",
            "--authority",
            "authorized",
        ])
        .output()
        .expect("start");
    assert!(start.status.success());
    downgrade_to_schema_one(&directory);
    let contract = directory.join(".ai/work-items/active/WI-MIGRATION-PREFLIGHT.contract.json");
    let output = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract"])
        .arg(&contract)
        .output()
        .expect("preflight");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("MIGRATION_REQUIRED"));
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn preflight_rejects_a_repository_with_an_unsupported_future_schema() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-preflight-incompatible-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    set_schema_version(&directory, 999);
    let output = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract", ".ai/work-items/active/missing.contract.json"])
        .output()
        .expect("preflight");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("INCOMPATIBLE"));
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn start_and_preflight_expose_the_same_gate_derived_checklist() {
    assert_documentation_checklist(
        "docs/reference/reference-parity.ja.md,docs/work-items/**,crates/cockpit-cli/src/**",
        true,
    );
    assert_documentation_checklist(
        "docs/reference/**,docs/work-items/**,crates/cockpit-cli/src/**",
        false,
    );
}

fn assert_documentation_checklist(scope: &str, requires_registration: bool) {
    let directory = tempfile::tempdir().expect("fixture repository");
    let root = directory.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .expect("git init")
            .success()
    );
    fs::create_dir_all(root.join("tests/ci")).expect("gate manifest directory");
    fs::write(
        root.join("tests/ci/repository_gate_manifest.json"),
        include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .expect("registered manifest fixture");
    assert!(
        Command::new("git")
            .args(["add", "tests/ci/repository_gate_manifest.json"])
            .current_dir(root)
            .status()
            .expect("stage manifest fixture")
            .success()
    );
    commit_baseline(root);
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    assert!(
        Command::new(binary)
            .args(["attach", "--repo"])
            .arg(root)
            .output()
            .expect("attach")
            .status
            .success()
    );
    let id = "WI-993-checklist";
    let start = Command::new(binary)
        .args(["start", "--deliverable", "repository_work", "--repo"])
        .arg(root)
        .args([
            "--id",
            id,
            "--intent",
            "verify an execution checklist",
            "--goal",
            "discover requirements before writing",
            "--scope",
            scope,
            "--acceptance",
            "list documentation requirements",
            "--authority",
            "authorized",
            "--required-evidence",
            "verification",
        ])
        .output()
        .expect("start");
    assert!(
        start.status.success(),
        "{}",
        String::from_utf8_lossy(&start.stderr)
    );
    let start: serde_json::Value = serde_json::from_slice(&start.stdout).expect("start JSON");
    let checklist = &start["startAdvisory"]["executionChecklist"];
    let public_help = &checklist["publicHelpPreparation"];
    assert_eq!(public_help["gateId"], "ci_public_help");
    assert_eq!(
        public_help["commandReferences"],
        serde_json::json!([
            "docs/reference/commands.md",
            "docs/reference/commands.ja.md",
            "docs/reference/commands.zh-CN.md"
        ])
    );
    assert_eq!(
        public_help["command"],
        serde_json::json!([
            "cargo",
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--test",
            "public_help",
            "--",
            "public_help"
        ])
    );
    if requires_registration {
        assert_eq!(checklist["documentation"], "required");
        assert_eq!(checklist["documents"].as_array().unwrap().len(), 6);
        assert_eq!(checklist["documents"][0]["status"], "needs_preparation");
        assert_eq!(
            checklist["documents"][0]["requiredFrontmatter"]["workItemId"],
            id
        );
    } else {
        assert_eq!(checklist["documentation"], "not_applicable");
        assert_eq!(checklist["documents"], serde_json::json!([]));
    }

    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let before = fs::read(&contract).expect("Contract bytes");
    let preflight = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(root)
        .args(["--contract"])
        .arg(&contract)
        .output()
        .expect("preflight");
    assert!(
        preflight.status.success(),
        "{}",
        String::from_utf8_lossy(&preflight.stderr)
    );
    let preflight: serde_json::Value =
        serde_json::from_slice(&preflight.stdout).expect("preflight JSON");
    let mut start_requirements = checklist.clone();
    let start_notice = start_requirements
        .as_object_mut()
        .expect("start checklist object")
        .remove("knowledgeRecommendation")
        .expect("one initial Knowledge recommendation");
    assert_eq!(start_notice["contextWorkItemId"], id);
    assert_eq!(start_notice["queryRequired"], false);
    assert_eq!(preflight["executionChecklist"], start_requirements);
    assert!(
        checklist["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["kind"] == "runtime_record"
                    && entry["pathOrClass"] == format!(".ai/evidence/{id}.verification.json")
                    && entry["status"] == "pending_generation"
            })
    );
    assert_eq!(before, fs::read(contract).expect("unchanged Contract"));
    assert!(
        !root
            .join(format!(".ai/evidence/{id}.verification.json"))
            .exists()
    );
}
