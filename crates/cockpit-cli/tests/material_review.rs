#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("run git fixture command");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn plan_fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    git(root, &["init", "-q"]);
    fs::write(root.join("README.md"), "baseline\n").unwrap();
    git(root, &["add", "."]);
    git(
        root,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "base",
        ],
    );
    let base = git(root, &["rev-parse", "HEAD"]);
    let contract = json!({
        "protocolVersion": 1,
        "repositoryId": cockpit_repository::repository_id(&fs::canonicalize(root).unwrap())
            .to_string(),
        "workItemId": "WI-MATERIAL",
        "intent": "review bounded committed material",
        "goal": "retain exact material evidence",
        "scope": ["README.md"],
        "outOfScope": [],
        "risk": "high",
        "authority": "authorized",
        "acceptanceCriteria": ["exact material request"],
        "requiredEvidenceClasses": [],
        "verification": ["true"],
        "baseRevision": base,
        "projectProfileDigest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        "repositorySnapshotDigest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
    });
    let active = root.join(".ai/work-items/active");
    fs::create_dir_all(&active).unwrap();
    fs::write(
        active.join("WI-MATERIAL.contract.json"),
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    directory
}

#[test]
fn material_review_command_is_discoverable_from_work_item_help() {
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["work-item", "--help"])
        .output()
        .expect("run ai-cockpit work-item help");

    assert!(
        output.status.success(),
        "work-item help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(
        help.contains("material-review"),
        "work-item help must expose material-review; got:\n{help}"
    );
}

#[test]
fn material_review_record_help_exposes_admission_and_self_declared_limits() {
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["work-item", "material-review", "record", "--help"])
        .output()
        .expect("run material review record help");

    assert!(
        output.status.success(),
        "record help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(
        help.contains("self-declared"),
        "missing assurance boundary: {help}"
    );
    assert!(help.contains("human"), "missing approval boundary: {help}");
    assert!(
        help.contains("--input"),
        "missing strict input option: {help}"
    );
}

#[test]
fn material_review_plan_is_read_only_and_reports_stage_one_disabled_state() {
    let directory = plan_fixture();
    let output = Command::new(crate::stable_fixture_cli::path())
        .args([
            "work-item",
            "material-review",
            "plan",
            "--repo",
            directory.path().to_str().unwrap(),
            "--id",
            "WI-MATERIAL",
        ])
        .output()
        .expect("run material review plan");

    assert!(
        output.status.success(),
        "material-review plan failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let request: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(request["workItemId"], "WI-MATERIAL");
    assert_eq!(request["reviewEnabled"], false);
    assert_eq!(request["reviewDiagnostic"], "material_review_not_enabled");
    assert_eq!(request["rawUnknownCodes"], json!([]));

    let status = git(directory.path(), &["status", "--porcelain"]);
    assert_eq!(status, "?? .ai/");
}

#[test]
fn material_review_record_fails_closed_when_stage_one_has_no_opt_in() {
    let directory = plan_fixture();
    let root = directory.path();
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let plan = Command::new(binary)
        .args([
            "work-item",
            "material-review",
            "plan",
            "--repo",
            root.to_str().unwrap(),
            "--id",
            "WI-MATERIAL",
        ])
        .output()
        .expect("run material review plan");
    assert!(plan.status.success());
    let plan: serde_json::Value = serde_json::from_slice(&plan.stdout).unwrap();
    let input = json!({
        "schemaVersion": 1,
        "decision": "accept_permitted_unknowns",
        "requestDigest": plan["requestDigest"],
        "reviewerActor": "agent:FixtureReviewer",
        "authoritySource": "user-delegation:synthetic-fixture-approval",
        "assurance": "self_declared",
        "evidenceRefs": [{
            "path": "docs/review-evidence.md",
            "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
        }],
        "rationale": "Review the exact bounded material request.",
        "residualRisk": "The scanner remains incomplete for permitted syntax."
    });
    let input_path = root.join(".ai/material-review-input.json");
    fs::write(&input_path, serde_json::to_vec_pretty(&input).unwrap()).unwrap();

    let record = Command::new(binary)
        .args([
            "work-item",
            "material-review",
            "record",
            "--repo",
            root.to_str().unwrap(),
            "--id",
            "WI-MATERIAL",
            "--input",
            input_path.to_str().unwrap(),
        ])
        .output()
        .expect("run material review record");

    assert!(!record.status.success(), "disabled review must fail closed");
    let stderr = String::from_utf8_lossy(&record.stderr);
    assert!(
        stderr.contains("not enabled"),
        "expected disabled-profile diagnostic, got: {stderr}"
    );
    assert!(
        !root
            .join(".ai/evidence/material-inspection-review")
            .exists()
    );
    assert!(
        !root
            .join(".ai/work-items/active/WI-MATERIAL.summary.json")
            .exists()
    );
}

fn candidate_freeze_fixture(bind_resource: bool) -> (tempfile::TempDir, std::path::PathBuf) {
    candidate_freeze_fixture_with_start(bind_resource, false)
}

fn candidate_freeze_fixture_with_start(
    bind_resource: bool,
    mcp_start: bool,
) -> (tempfile::TempDir, std::path::PathBuf) {
    candidate_fixture_with_checkpoint_or_preflight(bind_resource, mcp_start, true)
}

fn candidate_fixture_with_checkpoint_or_preflight(
    bind_resource: bool,
    mcp_start: bool,
    checkpoint: bool,
) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("disposable Git repo");
    let root = directory.path().join("primary");
    let linked = directory.path().join("linked");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-qb", "main"]);
    git(&root, &["config", "user.name", "Local Candidate Fixture"]);
    git(
        &root,
        &["config", "user.email", "candidate-fixture@example.invalid"],
    );
    fs::write(root.join("README.md"), "baseline\n").unwrap();
    git(&root, &["add", "README.md"]);
    git(&root, &["commit", "-qm", "synthetic baseline"]);
    candidate_cli(&root, &["attach", "--non-interactive"]);
    git(&root, &["add", ".ai"]);
    git(&root, &["commit", "-qm", "synthetic attached baseline"]);
    git(
        &root,
        &[
            "worktree",
            "add",
            "-qb",
            "task/candidate",
            linked.to_str().unwrap(),
            "main",
        ],
    );
    let mut start_args = vec![
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        "WI-CANDIDATE-FREEZE",
        "--intent",
        "review staged candidate",
        "--goal",
        "retain exact local source",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
        "--verification",
        "true",
    ];
    if !bind_resource && checkpoint {
        start_args.push("--prepare");
    }
    let started = if mcp_start {
        assert!(!bind_resource);
        let result = candidate_mcp(
            &linked,
            "work_item_start",
            json!({"deliverable":"repository_work",
                "workItemId":"WI-CANDIDATE-FREEZE", "intent":"review staged candidate",
                "goal":"retain exact local source", "scope":["README.md"], "authority":"authorized",
                "verification":["true"], "prepare":true
            }),
        );
        assert_ne!(result["isError"], true, "{result}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    } else {
        candidate_cli(&linked, &start_args)
    };
    if !bind_resource && checkpoint {
        assert_eq!(started["state"], "checkpointed", "{started}");
        return (directory, linked);
    }
    if bind_resource {
        let context = directory.path().join("local-fixture-resource-context.json");
        fs::write(
            &context,
            serde_json::to_vec(&json!({
                "branch":"task/candidate",
                "worktree":fs::canonicalize(&linked).unwrap().to_str().unwrap(),
                "baseBranch":"main",
                "baseRemote":"pending",
                "provider":"pending",
                "pullRequest":"pending",
            }))
            .unwrap(),
        )
        .unwrap();
        candidate_cli(
            &linked,
            &[
                "work-item",
                "finalize-plan",
                "--id",
                "WI-CANDIDATE-FREEZE",
                "--input",
                context.to_str().unwrap(),
            ],
        );
    }
    candidate_cli(
        &linked,
        &[
            "preflight",
            "--contract",
            ".ai/work-items/active/WI-CANDIDATE-FREEZE.contract.json",
        ],
    );
    if checkpoint {
        candidate_cli(&linked, &["checkpoint", "--id", "WI-CANDIDATE-FREEZE"]);
    }
    (directory, linked)
}

fn candidate_fixture_command(root: &Path) -> Command {
    candidate_fixture_command_for(root, &crate::stable_fixture_cli::path())
}

fn candidate_fixture_command_for(root: &Path, binary: &str) -> Command {
    let mut command = Command::new(binary);
    command.env("HOME", root).env("XDG_CONFIG_HOME", root);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
}

fn candidate_cli(root: &Path, args: &[&str]) -> Value {
    let output = candidate_fixture_command(root)
        .args(args)
        .arg("--repo")
        .arg(root)
        .output()
        .unwrap_or_else(|error| {
            panic!(
                "fixture CLI command {:?}, spawn errno={:?}, kind={:?}: {error}",
                args.first(),
                error.raw_os_error(),
                error.kind()
            )
        });
    assert!(output.status.success(), "args={args:?}, {output:?}");
    serde_json::from_slice(&output.stdout).expect("native JSON output")
}

#[test]
fn staged_candidate_has_a_native_exit_instead_of_nonexistent_owner_review() {
    let (fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let before = git(&root, &["rev-parse", "HEAD"]);
    let primary = fixture.path().join("primary");
    let primary_head = git(&primary, &["rev-parse", "HEAD"]);
    let contract = format!(".ai/work-items/active/{id}.contract.json");
    fs::write(root.join("README.md"), "approved staged source\n").unwrap();
    git(&root, &["add", "README.md"]);
    let native = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    assert_eq!(native["humanDecisionRequired"], false, "{native}");
    assert_eq!(
        native["actionExplanation"]["recommendedAction"], "freeze_local_candidate",
        "{native}"
    );
    assert_eq!(
        native["actionExplanation"]["admissionState"], "allowed",
        "{native}"
    );
    assert!(
        !native["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "run_verification")
    );
    let preflight = candidate_fixture_command(&root)
        .args(["preflight", "--contract", &contract, "--repo"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(!preflight.status.success(), "{preflight:?}");
    assert!(
        String::from_utf8_lossy(&preflight.stderr).contains("freeze_local_candidate"),
        "{preflight:?}"
    );
    let original = candidate_fixture_command(&root)
        .args(["work-item", "material-review", "plan", "--id", id, "--repo"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(!original.status.success());
    assert!(
        String::from_utf8_lossy(&original.stderr)
            .contains("staged, unstaged, or untracked changes: README.md")
    );
    let plan = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "exact local candidate",
        ],
    );
    assert_eq!(plan["binding"]["parent"], before);
    assert_eq!(plan["binding"]["stagedPaths"], json!(["README.md"]));
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);

    let plan_path = fixture.path().join("candidate-plan.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let pinned_executable = crate::stable_fixture_cli::path();
    let invoke_apply = || {
        candidate_fixture_command_for(&root, &pinned_executable)
            .args([
                "work-item",
                "material-review",
                "freeze",
                "--id",
                id,
                "--apply",
            ])
            .arg(&plan_path)
            .arg("--repo")
            .arg(&root)
            .output()
            .unwrap()
    };
    fs::write(root.join("README.md"), "different staged source\n").unwrap();
    git(&root, &["add", "README.md"]);
    let stale = invoke_apply();
    assert!(!stale.status.success(), "{stale:?}");
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
    assert_eq!(
        git(&root, &["show", ":README.md"]),
        "different staged source"
    );
    fs::write(root.join("README.md"), "approved staged source\n").unwrap();
    git(&root, &["add", "README.md"]);
    let plan = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "exact local candidate",
        ],
    );
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let outcomes = std::thread::scope(|scope| {
        let worker = scope.spawn(invoke_apply);
        let direct = invoke_apply();
        (worker.join().unwrap(), direct)
    });
    for result in [&outcomes.0, &outcomes.1] {
        assert!(result.status.success(), "{result:?}");
    }
    let first: Value = serde_json::from_slice(&outcomes.0.stdout).unwrap();
    let second: Value = serde_json::from_slice(&outcomes.1.stdout).unwrap();
    assert_eq!(first["commit"], second["commit"]);
    assert_ne!(first["replayed"], second["replayed"]);
    assert_eq!(first["nextAction"], "run_preflight");
    assert_eq!(git(&root, &["rev-parse", "HEAD^"]), before);
    assert_eq!(
        git(&root, &["show", "HEAD:README.md"]),
        "approved staged source"
    );
    assert_eq!(
        git(&root, &["show", "-s", "--format=%an <%ae>%n%cn <%ce>"]),
        "Local Candidate Fixture <candidate-fixture@example.invalid>
Local Candidate Fixture <candidate-fixture@example.invalid>"
    );
    assert_eq!(git(&primary, &["rev-parse", "HEAD"]), primary_head);
    assert_eq!(
        git(&root, &["status", "--short", "--untracked-files=no"]),
        ""
    );
    assert_eq!(
        candidate_cli(&root, &["work-item", "material-review", "plan", "--id", id])["workItemId"],
        id
    );
}

fn candidate_mcp(root: &Path, route: &str, arguments: Value) -> Value {
    use std::io::Write;
    use std::process::Stdio;
    let mut process = candidate_fixture_command(root)
        .args(["mcp", "--repo"])
        .arg(root)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = json!({"jsonrpc":"2.0", "id":17, "method":"tools/call",
        "params":{"name":route, "arguments":arguments}});
    writeln!(process.stdin.take().unwrap(), "{request}").unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let frame: Value = serde_json::from_slice(&output.stdout).unwrap();
    frame["result"].clone()
}

#[test]
fn unavailable_material_next_step_matches_plain_cli_json_and_mcp() {
    let (_fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let plain = || {
        let output = candidate_fixture_command(&root)
            .args(["work-item", "status", "--id", id, "--repo"])
            .arg(&root)
            .env("AI_COCKPIT_LANGUAGE", "en-US")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(plain().contains("Next action: read `work-item outcome"));
    let foreign = root.join("unrelated.txt");
    fs::write(&foreign, "must be preserved\n").unwrap();

    let projected = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    let explanation = &projected["actionExplanation"];
    assert_eq!(explanation["admissionState"], "blocked");
    assert_eq!(explanation["recommendedAction"], "resolve_blockers");
    let reason = explanation["recommendationReason"].as_str().unwrap();
    assert!(reason.contains("work-item material-review plan --repo"));
    assert!(reason.contains("Preserve and isolate any unrelated source changes"));
    let text = plain();
    assert!(
        text.lines()
            .any(|line| line == format!("Next action: {reason}"))
    );
    assert!(!text.contains("Next action: read `work-item outcome"));

    let result = candidate_mcp(&root, "work_item_status", json!({"workItemId": id}));
    assert_ne!(result["isError"], true, "{result}");
    let mcp: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&mcp["actionExplanation"], explanation);
    assert_eq!(fs::read_to_string(foreign).unwrap(), "must be preserved\n");
}

#[test]
fn material_candidate_mcp_uses_the_same_native_local_plan() {
    let (_fixture, root) = candidate_freeze_fixture_with_start(false, true);
    let id = "WI-CANDIDATE-FREEZE";
    fs::write(root.join("README.md"), "stdio approved staged source\n").unwrap();
    git(&root, &["add", "README.md"]);
    let invoke = |arguments| candidate_mcp(&root, "work_item_material_candidate_freeze", arguments);
    let plan_cli = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "same exact candidate",
        ],
    );
    let planned = invoke(json!({"workItemId":id, "message":"same exact candidate"}));
    assert_ne!(planned["isError"], true, "{planned}");
    let plan_mcp: Value =
        serde_json::from_str(planned["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(plan_cli, plan_mcp);
    let frozen = invoke(json!({"workItemId":id, "apply":plan_mcp}));
    assert_ne!(frozen["isError"], true, "{frozen}");
    let receipt: Value =
        serde_json::from_str(frozen["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(receipt["commit"], git(&root, &["rev-parse", "HEAD"]));
}

#[test]
fn candidate_plan_does_not_bypass_configured_git_signing_or_hooks() {
    let (fixture, root) = candidate_freeze_fixture(true);
    let head = git(&root, &["rev-parse", "HEAD"]);
    fs::write(
        root.join("README.md"),
        "local staged configuration fixture\n",
    )
    .unwrap();
    git(&root, &["add", "README.md"]);
    let plan = || {
        let mut command = candidate_fixture_command(&root);
        command
            .args([
                "work-item",
                "material-review",
                "freeze",
                "--id",
                "WI-CANDIDATE-FREEZE",
                "--message",
                "unsupported configuration fixture",
                "--repo",
            ])
            .arg(&root);
        command
    };
    let external = plan().env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(!external.status.success(), "{external:?}");
    assert!(
        String::from_utf8_lossy(&external.stderr)
            .contains("Git environment overrides require the established external Git workflow"),
        "{external:?}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    git(&root, &["config", "commit.gpgsign", "true"]);
    let signing = plan().output().unwrap();
    assert!(!signing.status.success(), "{signing:?}");
    assert!(String::from_utf8_lossy(&signing.stderr).contains("signing"));
    git(&root, &["config", "--unset", "commit.gpgsign"]);
    let hooks = fixture.path().join("custom-hooks");
    fs::create_dir(&hooks).unwrap();
    git(
        &root,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );
    let custom = plan().output().unwrap();
    assert!(!custom.status.success(), "{custom:?}");
    assert!(String::from_utf8_lossy(&custom.stderr).contains("hooks"));
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        git(&root, &["show", ":README.md"]),
        "local staged configuration fixture"
    );
}

#[test]
fn unbound_legacy_checkpoint_preserves_staged_candidate_without_claiming_ownership() {
    let (_fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(
        summary
            .as_object_mut()
            .unwrap()
            .remove("localCandidateCheckpoint")
            .is_some()
    );
    fs::write(path, serde_json::to_vec(&summary).unwrap()).unwrap();
    fs::write(root.join("README.md"), "keep staged legacy source").unwrap();
    git(&root, &["add", "README.md"]);
    let before = git(&root, &["rev-parse", "HEAD"]);
    let status = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    assert!(
        !status["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "freeze_local_candidate")
    );
    assert!(
        status["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic
                .as_str()
                .is_some_and(|line| line.contains("ownership is not durably bound"))),
        "{status}"
    );
    assert_eq!(
        git(&root, &["show", ":README.md"]),
        "keep staged legacy source"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
}

mod checkpoint_identity_cli {
    #[test]
    fn checkpoint_retries_at_its_own_step_after_topic_identity_is_restored() {
        super::checkpoint_retries_at_its_own_step_after_topic_identity_is_restored();
    }

    #[test]
    fn contradictory_native_checkpoint_vetoes_exact_legacy_candidate_ownership() {
        super::contradictory_native_checkpoint_vetoes_exact_legacy_candidate_ownership();
    }
}

fn contradictory_native_checkpoint_vetoes_exact_legacy_candidate_ownership() {
    let (fixture, root) = candidate_freeze_fixture(true);
    let id = "WI-CANDIDATE-FREEZE";
    let path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let contract = fs::read(&contract_path).unwrap();
    let exact: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        exact["localCandidateCheckpoint"]["branchRef"],
        "refs/heads/task/candidate"
    );
    let primary = fixture.path().join("primary");
    let primary_head = git(&primary, &["rev-parse", "HEAD"]);
    let topic_head = git(&root, &["rev-parse", "HEAD"]);
    let source = "exact staged branch ownership control";
    fs::write(root.join("README.md"), source).unwrap();
    git(&root, &["add", "README.md"]);
    let args = [
        "work-item",
        "material-review",
        "freeze",
        "--id",
        id,
        "--message",
        "checkpoint custody fixture",
    ];
    let assert_exact_plan = || {
        let plan = candidate_cli(&root, &args);
        assert_eq!(plan["binding"]["workItemId"], id);
        assert_eq!(plan["binding"]["branchRef"], "refs/heads/task/candidate");
        assert_eq!(plan["binding"]["parent"], topic_head);
        assert_eq!(plan["binding"]["stagedPaths"], json!(["README.md"]));
        plan
    };

    let both = assert_exact_plan();
    let mut contradictory = exact.clone();
    contradictory["localCandidateCheckpoint"]["branchRef"] = "refs/heads/task/unrelated".into();
    let contradictory_bytes = serde_json::to_vec(&contradictory).unwrap();
    fs::write(&path, &contradictory_bytes).unwrap();
    let status = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    assert!(
        !status["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "freeze_local_candidate"),
        "{status}"
    );
    assert!(
        status["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry.as_str().is_some_and(|line| {
                line.contains("does not identify this exact topic, parent and worktree")
            })),
        "{status}"
    );
    let blocked = candidate_fixture_command(&root)
        .args(args)
        .arg("--repo")
        .arg(&root)
        .output()
        .unwrap();
    assert!(!blocked.status.success(), "{blocked:?}");
    let diagnostic = String::from_utf8_lossy(&blocked.stderr);
    assert!(
        diagnostic.contains("current action admission rejected requested action")
            && diagnostic.contains("freeze_local_candidate"),
        "{diagnostic}"
    );
    assert_eq!(fs::read(&path).unwrap(), contradictory_bytes);

    let mut legacy = exact;
    assert!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("localCandidateCheckpoint")
            .is_some()
    );
    let legacy_bytes = serde_json::to_vec(&legacy).unwrap();
    fs::write(&path, &legacy_bytes).unwrap();
    let absent = assert_exact_plan();
    assert_ne!(
        both["binding"]["checkpointDigest"],
        absent["binding"]["checkpointDigest"]
    );
    assert_eq!(fs::read(&path).unwrap(), legacy_bytes);
    assert_eq!(fs::read(&contract_path).unwrap(), contract);
    assert_eq!(git(&root, &["show", ":README.md"]), source);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), topic_head);
    assert_eq!(git(&primary, &["rev-parse", "HEAD"]), primary_head);
}

#[test]
fn stale_plan_does_not_run_hooks_from_the_actual_primary_update_context() {
    let (fixture, root) = candidate_freeze_fixture(true);
    let primary = fixture.path().join("primary");
    let before = git(&root, &["rev-parse", "HEAD"]);
    let id = "WI-CANDIDATE-FREEZE";
    fs::write(root.join("README.md"), "reviewed candidate").unwrap();
    git(&root, &["add", "README.md"]);
    let plan = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "bounded primary context",
        ],
    );
    let serialized = fixture.path().join("plan.json");
    fs::write(&serialized, serde_json::to_vec(&plan).unwrap()).unwrap();
    git(&primary, &["config", "extensions.worktreeConfig", "true"]);
    let separate_policy = fixture.path().join("primary-synthetic-hooks");
    fs::create_dir(&separate_policy).unwrap();
    git(
        &primary,
        &[
            "config",
            "--worktree",
            "core.hooksPath",
            separate_policy.to_str().unwrap(),
        ],
    );
    let output = candidate_fixture_command(&root)
        .args([
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--apply",
        ])
        .arg(serialized)
        .arg("--repo")
        .arg(&root)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("hooks"),
        "{output:?}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
    assert_eq!(git(&root, &["show", ":README.md"]), "reviewed candidate");
}

#[test]
fn hidden_gitlink_delta_is_refused_even_when_porcelain_omits_it() {
    let (_fixture, root) = candidate_freeze_fixture(true);
    let before = git(&root, &["rev-parse", "HEAD"]);
    fs::write(root.join("README.md"), "reviewed regular path").unwrap();
    git(&root, &["add", "README.md"]);
    let linked_index_entry = format!("160000,{before},unrelated-gitlink");
    git(
        &root,
        &["update-index", "--add", "--cacheinfo", &linked_index_entry],
    );
    assert!(
        !git(&root, &["status", "--short", "--ignore-submodules=all"])
            .contains("unrelated-gitlink")
    );
    let status = candidate_cli(
        &root,
        &[
            "work-item",
            "status",
            "--id",
            "WI-CANDIDATE-FREEZE",
            "--json",
        ],
    );
    assert!(
        !status["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "freeze_local_candidate"),
        "{status}"
    );
    assert!(
        status["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic
                .as_str()
                .is_some_and(|line| line.contains("Git link"))),
        "{status}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
    assert!(git(&root, &["ls-files", "--stage", "unrelated-gitlink"]).starts_with("160000 "));
}

#[test]
fn ordinary_checkpoint_does_not_silently_rebind_moved_worktree_or_parent() {
    let id = "WI-CANDIDATE-FREEZE";
    for move_worktree in [false, true] {
        let (fixture, root) = candidate_freeze_fixture(false);
        let root = if move_worktree {
            let moved = fixture.path().join("renamed-fixture");
            git(
                &fixture.path().join("primary"),
                &[
                    "worktree",
                    "move",
                    root.to_str().unwrap(),
                    moved.to_str().unwrap(),
                ],
            );
            moved
        } else {
            git(
                &root,
                &["commit", "--allow-empty", "-qm", "different parent"],
            );
            root
        };
        let before = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join("README.md"), "keep this exact staged source").unwrap();
        git(&root, &["add", "README.md"]);
        let status = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
        assert!(
            !status["safeActions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|action| action == "freeze_local_candidate"),
            "{status}"
        );
        assert!(
            status["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| note
                    .as_str()
                    .is_some_and(|text| text.contains("exact topic, parent and worktree"))),
            "{status}"
        );
        assert_eq!(
            git(&root, &["show", ":README.md"]),
            "keep this exact staged source"
        );
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
    }
}

#[test]
fn protected_candidate_respects_exact_caller_and_withdrawal_before_ref_update() {
    assert_protected_candidate_action(true);
}

#[test]
fn protected_candidate_without_ref_action_keeps_recovery_visible() {
    assert_protected_candidate_action(false);
}

fn assert_protected_candidate_action(grant_freeze: bool) {
    let (fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-LOCAL-PROTECTED-CANDIDATE";
    let policy = fixture.path().join("policy.json");
    let correct = fixture.path().join("caller.json");
    let foreign = fixture.path().join("foreign.json");
    let review = fixture.path().join("review.json");
    let apply = fixture.path().join("plan.json");
    let actor = "agent:synthetic-candidate";
    let authority = "fixture:synthetic-local-owner";
    let caller = json!({"schemaVersion":1,"actor":actor,"authoritySource":authority,"assurance":"self_declared"});
    let mut allowed = vec!["run_preflight", "checkpoint", "modify_source"];
    if grant_freeze {
        allowed.push("freeze_local_candidate");
    }
    for (path, value) in [
        (
            &policy,
            json!({
                "schemaVersion":1,"agentActor":actor,"authoritySource":authority,
                "allowedActions":allowed,
                "closeoutActions":[],"expiresAt":"2099-01-01T00:00:00Z"
            }),
        ),
        (&correct, caller.clone()),
        (
            &foreign,
            json!({"schemaVersion":1,"actor":"agent:foreign-fixture","authoritySource":authority,"assurance":"self_declared"}),
        ),
    ] {
        fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
    }
    candidate_cli(
        &root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "fixture policy",
            "--goal",
            "stage exact authorized content",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "only the effective local grant may freeze",
            "--verification",
            "true",
            "--task-authorization",
            policy.to_str().unwrap(),
        ],
    );
    let file = format!(".ai/work-items/active/{id}.contract.json");
    candidate_cli(&root, &["preflight", "--contract", &file]);
    let path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let native: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let preflight = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    let runtime_record = json!({"decisionEvidence":{
        "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
        "workItemId":id,"repositoryId":preflight["repositoryId"],
        "contractDigest":preflight["sourceDigests"]["contract"],
        "preflightDecisionDigest":native["preflightDecisionDigest"],
        "repositorySnapshotDigest":native["preflightRepositorySnapshotDigest"],
        "recordedAt":"2026-12-07T12:00:00Z","recordedBy":"fixture:test-recorder",
        "reason":"Synthetic local test decision; not a human or provider authentication"
    }});
    fs::write(&review, serde_json::to_vec(&runtime_record).unwrap()).unwrap();
    candidate_cli(
        &root,
        &[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            review.to_str().unwrap(),
        ],
    );
    let checkpoint = candidate_cli(
        &root,
        &[
            "checkpoint",
            "--id",
            id,
            "--task-caller",
            correct.to_str().unwrap(),
        ],
    );
    assert_eq!(checkpoint["state"], "checkpointed");
    let native: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(native["localCandidateCheckpoint"]["workItemId"], id);
    let before = git(&root, &["rev-parse", "HEAD"]);
    fs::write(root.join("README.md"), "synthetic protected Git content").unwrap();
    git(&root, &["add", "README.md"]);
    let base = ["work-item", "material-review", "freeze", "--id", id];
    let prepare = ["--message", "synthetic protected freeze"];
    if !grant_freeze {
        assert_candidate_recovery_visible(
            &root,
            id,
            "task_authorization_freeze_action_outside_scope",
        );
        let denied = candidate_fixture_command(&root)
            .args(base)
            .args(prepare)
            .args(["--task-caller", correct.to_str().unwrap()])
            .arg("--repo")
            .arg(&root)
            .output()
            .unwrap();
        assert!(!denied.status.success(), "{denied:?}");
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
        assert_eq!(
            git(&root, &["show", ":README.md"]),
            "synthetic protected Git content"
        );
        return;
    }
    for identity in [None, Some(foreign.to_str().unwrap())] {
        let mut command = candidate_fixture_command(&root);
        command.args(base).args(prepare).arg("--repo").arg(&root);
        if let Some(identity) = identity {
            command.args(["--task-caller", identity]);
        }
        let denied = command.output().unwrap();
        assert!(!denied.status.success(), "{denied:?}");
        assert!(
            String::from_utf8_lossy(&denied.stderr).contains("task_authorization"),
            "{denied:?}"
        );
    }
    let plan = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "synthetic protected freeze",
            "--task-caller",
            correct.to_str().unwrap(),
        ],
    );
    fs::write(&apply, serde_json::to_vec(&plan).unwrap()).unwrap();
    let status = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    let grant = status["taskAuthorization"]["grantId"]
        .as_str()
        .expect("native task grant");
    fs::write(&review,serde_json::to_vec(&json!({"taskAuthorizationTermination":{
        "schemaVersion":1,"grantId":grant,"decision":"withdrawn","caller":caller,"reason":"synthetic fixture withdrawal"
    }})).unwrap()).unwrap();
    candidate_cli(
        &root,
        &[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            review.to_str().unwrap(),
        ],
    );
    assert_candidate_recovery_visible(&root, id, "task_authorization_withdrawn");
    let denied = candidate_fixture_command(&root)
        .args(base)
        .args([
            "--apply",
            apply.to_str().unwrap(),
            "--task-caller",
            correct.to_str().unwrap(),
        ])
        .arg("--repo")
        .arg(&root)
        .output()
        .unwrap();
    assert!(!denied.status.success(), "{denied:?}");
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("task_authorization_withdrawn"),
        "{denied:?}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
    assert_eq!(
        git(&root, &["show", ":README.md"]),
        "synthetic protected Git content"
    );
}

fn assert_candidate_recovery_visible(root: &Path, id: &str, reason: &str) {
    let after = candidate_cli(root, &["work-item", "status", "--id", id, "--json"]);
    let mcp = candidate_mcp(root, "work_item_status", json!({"workItemId":id}));
    let same: Value = serde_json::from_str(mcp["content"][0]["text"].as_str().unwrap()).unwrap();
    for status in [&after, &same] {
        let safe = status["safeActions"].as_array().unwrap();
        assert!(
            !safe.iter().any(|action| action == "freeze_local_candidate"),
            "{status}"
        );
        assert!(
            safe.iter()
                .any(|action| action == "resolve_blockers" || action == "stop"),
            "{status}"
        );
        assert!(
            status["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| note.as_str().is_some_and(|text| text.contains(reason))),
            "{status}"
        );
    }
}

#[test]
fn legacy_candidate_preserve_creates_a_private_package_without_advancing_the_work_item() {
    let (_fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert!(
        summary
            .as_object_mut()
            .unwrap()
            .remove("localCandidateCheckpoint")
            .is_some()
    );
    let retained_summary = serde_json::to_vec(&summary).unwrap();
    fs::write(&summary_path, &retained_summary).unwrap();
    fs::write(root.join("README.md"), b"staged bytes").unwrap();
    git(&root, &["add", "--", "README.md"]);
    fs::write(root.join("README.md"), b"unstaged bytes").unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);
    let status = git(&root, &["status", "--porcelain"]);
    let args = ["work-item", "material-review", "preserve", "--id", id];
    let first = candidate_cli(&root, &args);
    assert_eq!(first["state"], "preserved_only", "{first}");
    let next = first["nextStep"].as_str().expect("preserve-only guidance");
    assert!(
        next.contains("Do not repeat preservation for this same capture"),
        "{first}"
    );
    assert!(next.contains("does not authorize continuation"), "{first}");
    assert!(next.contains("continue independent work"), "{first}");
    let held = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    let reason = held["actionExplanation"]["recommendationReason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("status has not verified a current private preservation package"),
        "{held}"
    );
    assert!(
        reason.contains("do not repeat preservation for the same capture"),
        "{held}"
    );
    for action in ["run_preflight", "run_verification", "activate_successor"] {
        assert!(
            !held["safeActions"]
                .as_array()
                .unwrap()
                .contains(&json!(action)),
            "{held}"
        );
    }
    let plain = candidate_fixture_command(&root)
        .args(["work-item", "status", "--id", id, "--repo"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(plain.status.success(), "{plain:?}");
    assert!(
        String::from_utf8_lossy(&plain.stdout).contains(reason),
        "{plain:?}"
    );
    assert_eq!(first["workItemId"], id);
    assert_eq!(first["sourceHead"], head);
    assert_eq!(first["sourceFileCount"], 1);
    assert_eq!(first["historicalOwnershipVerified"], false);
    assert_eq!(first["materialReviewGranted"], false);
    assert!(first.get("members").is_none());
    let second = candidate_cli(&root, &args);
    assert_eq!(first, second);
    let mcp = candidate_mcp(
        &root,
        "work_item_material_candidate_preserve",
        json!({"workItemId": id}),
    );
    let result: Value = serde_json::from_str(
        mcp["content"][0]["text"]
            .as_str()
            .expect("MCP preserve must return its typed receipt"),
    )
    .unwrap();
    assert_eq!(result, first);
    assert_eq!(fs::read(summary_path).unwrap(), retained_summary);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&root, &["status", "--porcelain"]), status);
    fs::write(root.join("README.md"), b"changed after preservation").unwrap();
    let changed = candidate_cli(&root, &["work-item", "status", "--id", id, "--json"]);
    assert!(
        changed["actionExplanation"]["recommendationReason"]
            .as_str()
            .unwrap()
            .contains("status has not verified a current private preservation package"),
        "{changed}"
    );
    assert!(changed.get("recoveryDigest").is_none(), "{changed}");
}

fn checkpoint_retries_at_its_own_step_after_topic_identity_is_restored() {
    fn evidence_files(root: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        fn scan(
            directory: &Path,
            files: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
        ) {
            for entry in fs::read_dir(directory).unwrap() {
                let entry = entry.unwrap();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    scan(&entry.path(), files);
                } else {
                    assert!(kind.is_file(), "unexpected fixture entry: {entry:?}");
                    files.insert(entry.path(), fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut files = std::collections::BTreeMap::new();
        scan(&root.join(".ai/work-items"), &mut files);
        files
    }

    let (fixture, root) = candidate_fixture_with_checkpoint_or_preflight(false, false, false);
    let id = "WI-CANDIDATE-FREEZE";
    let primary = fixture.path().join("primary");
    let primary_head = git(&primary, &["rev-parse", "HEAD"]);
    let topic_head = git(&root, &["rev-parse", "HEAD"]);
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let before = fs::read(&summary_path).unwrap();
    let contract = fs::read(&contract_path).unwrap();

    git(&root, &["switch", "--detach", "HEAD"]);
    let detached_evidence = evidence_files(&root);
    let blocked = candidate_fixture_command(&root)
        .args(["checkpoint", "--id", id, "--repo"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        !blocked.status.success(),
        "checkpoint must not claim a detached topic is ready: {blocked:?}"
    );
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("named linked topic before editing"),
        "{blocked:?}"
    );
    assert!(
        String::from_utf8_lossy(&blocked.stderr)
            .contains("return to its branch and retry checkpoint"),
        "{blocked:?}"
    );
    assert_eq!(fs::read(&summary_path).unwrap(), before);
    assert_eq!(evidence_files(&root), detached_evidence);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), topic_head);

    git(&root, &["switch", "task/candidate"]);
    let checkpoint = candidate_cli(&root, &["checkpoint", "--id", id]);
    assert_eq!(checkpoint["workItemId"], id);
    assert_eq!(checkpoint["state"], "checkpointed");
    let after: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(after["checkpointCount"], 1);
    assert_eq!(
        after["localCandidateCheckpoint"]["branchRef"],
        "refs/heads/task/candidate"
    );
    assert_eq!(after["localCandidateCheckpoint"]["parent"], topic_head);
    assert_eq!(fs::read(&contract_path).unwrap(), contract);

    let clean_home = fixture.path().join("material-home");
    fs::create_dir(&clean_home).unwrap();
    let material_cli = |args: &[&str]| {
        let mut command = candidate_fixture_command(&root);
        command
            .args(args)
            .arg("--repo")
            .arg(&root)
            .env("HOME", &clean_home)
            .env("XDG_CONFIG_HOME", &clean_home);
        let output = command.output().unwrap();
        assert!(output.status.success(), "args={args:?}, {output:?}");
        serde_json::from_slice::<Value>(&output.stdout).expect("native JSON output")
    };
    fs::write(
        root.join("README.md"),
        "candidate after upstream recovery\n",
    )
    .unwrap();
    git(&root, &["add", "README.md"]);
    let plan = material_cli(&[
        "work-item",
        "material-review",
        "freeze",
        "--id",
        id,
        "--message",
        "synthetic recovered candidate",
    ]);
    assert_eq!(plan["binding"]["workItemId"], id);
    assert_eq!(plan["binding"]["parent"], topic_head);
    assert_eq!(plan["binding"]["stagedPaths"], json!(["README.md"]));
    let plan_path = fixture.path().join("checkpoint-recovery-freeze-plan.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let frozen = material_cli(&[
        "work-item",
        "material-review",
        "freeze",
        "--id",
        id,
        "--apply",
        plan_path.to_str().unwrap(),
    ]);
    assert_eq!(frozen["nextAction"], "run_preflight");
    assert_eq!(git(&root, &["rev-parse", "HEAD^"]), topic_head);
    assert_eq!(git(&primary, &["rev-parse", "HEAD"]), primary_head);
    let material = material_cli(&["work-item", "material-review", "plan", "--id", id]);
    assert_eq!(material["workItemId"], id);
    assert_eq!(fs::read(&contract_path).unwrap(), contract);
}

#[test]
fn exact_material_candidate_replay_releases_its_interrupted_reservation() {
    let (fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let parent = git(&root, &["rev-parse", "HEAD"]);
    let git_dir = std::path::PathBuf::from(git(&root, &["rev-parse", "--absolute-git-dir"]));
    fs::write(root.join("README.md"), "exact interrupted staged source\n").unwrap();
    git(&root, &["add", "README.md"]);
    let plan = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "exact interrupted candidate",
        ],
    );
    let apply = |plan: &Value| {
        candidate_mcp(
            &root,
            "work_item_material_candidate_freeze",
            json!({"workItemId":id, "apply":plan}),
        )
    };
    let receipt = |response: Value| {
        assert_ne!(response["isError"], true, "{response}");
        serde_json::from_str::<Value>(response["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let committed = receipt(apply(&plan));
    let revision = git(&root, &["rev-parse", "HEAD"]);
    let reflog = git(&root, &["reflog", "show", "--format=%H", "HEAD"]);
    let owner = git_dir.join("cockpit-local-candidate.owner");
    let prepared = git_dir.join(format!(
        "cockpit-material-candidate-{}.json",
        plan["planDigest"]
            .as_str()
            .unwrap()
            .strip_prefix("sha256:")
            .unwrap()
    ));
    let prepared_bytes = fs::read(&prepared).unwrap();
    let paths = ["locked", "HEAD.lock", "index.lock"].map(|name| git_dir.join(name));
    for path in &paths {
        fs::hard_link(&owner, path).unwrap();
    }

    let mut foreign = plan.clone();
    foreign["binding"]["workItemId"] = json!("WI-FOREIGN");
    assert_eq!(apply(&foreign)["isError"], true);
    assert!(paths.iter().all(|path| path.is_file()));

    let plan_path = fixture.path().join("interrupted-candidate-plan.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let replay = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--apply",
            plan_path.to_str().unwrap(),
        ],
    );
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["commit"], committed["commit"]);
    assert!(
        paths.iter().all(|path| !path.exists()),
        "exact replay returned a success receipt while leaving stale Git locks: {paths:?}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), revision);
    assert_eq!(git(&root, &["rev-parse", "HEAD^"]), parent);
    assert_eq!(
        git(&root, &["reflog", "show", "--format=%H", "HEAD"]),
        reflog
    );
    assert_eq!(fs::read(prepared).unwrap(), prepared_bytes);
    fs::write(root.join("README.md"), "index is writable again\n").unwrap();
    git(&root, &["add", "README.md"]);
}

#[test]
fn interrupted_material_candidate_reservation_is_exclusive_to_its_plan() {
    let (_fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let parent = git(&root, &["rev-parse", "HEAD"]);
    let git_dir = std::path::PathBuf::from(git(&root, &["rev-parse", "--absolute-git-dir"]));
    fs::write(root.join("README.md"), "exact reserved staged source\n").unwrap();
    git(&root, &["add", "README.md"]);

    let mcp = |args| candidate_mcp(&root, "work_item_material_candidate_freeze", args);
    let content = |response: Value| {
        assert_ne!(response["isError"], true, "{response}");
        serde_json::from_str::<Value>(response["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let plan = content(mcp(
        json!({"workItemId":id, "message":"original reserved candidate"}),
    ));
    let apply = |plan: &Value| mcp(json!({"workItemId":id, "apply":plan}));
    let applied = content(apply(&plan));
    let revision = applied["commit"].as_str().unwrap();

    git(
        &root,
        &["update-ref", "refs/heads/task/candidate", &parent, revision],
    );
    let owner = git_dir.join("cockpit-local-candidate.owner");
    let paths = ["locked", "HEAD.lock", "index.lock"].map(|name| git_dir.join(name));
    for path in &paths {
        fs::hard_link(&owner, path).unwrap();
    }
    let marker = fs::read(&owner).unwrap();
    let alternate = content(mcp(
        json!({"workItemId":id, "message":"different candidate"}),
    ));
    assert_ne!(alternate["planDigest"], plan["planDigest"]);
    let conflict = apply(&alternate);
    assert_eq!(
        conflict["isError"], true,
        "a different authorized plan must not seize another plan's abandoned locks: {conflict}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), parent);
    assert!(paths.iter().all(|path| fs::read(path).unwrap() == marker));
    let alternate_digest = alternate["planDigest"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap();
    assert!(
        !git_dir
            .join(format!(
                "cockpit-material-candidate-{alternate_digest}.json"
            ))
            .exists()
    );

    fs::remove_file(&paths[2]).unwrap();
    fs::write(&paths[2], &marker).unwrap();
    let same_bytes_foreign_file = apply(&plan);
    assert_eq!(
        same_bytes_foreign_file["isError"], true,
        "copied marker bytes alone are not file ownership: {same_bytes_foreign_file}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), parent);
    assert!(paths.iter().all(|path| fs::read(path).unwrap() == marker));

    fs::remove_file(&paths[2]).unwrap();
    let restored = content(apply(&plan));
    assert_eq!(restored["commit"], revision);
    assert_eq!(restored["replayed"], false);
    assert_eq!(git(&root, &["rev-parse", "HEAD^"]), parent);
    assert!(paths.iter().all(|path| !path.exists()));
    assert_eq!(content(apply(&plan))["replayed"], true);
}

fn assert_exact_replay_keeps_commit_when_reservation_cleanup_is_unsettled(scenario: &str) {
    let (fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let git_dir = std::path::PathBuf::from(git(&root, &["rev-parse", "--absolute-git-dir"]));
    fs::write(root.join("README.md"), "published reservation fixture\n").unwrap();
    git(&root, &["add", "README.md"]);
    let mcp = |arguments| candidate_mcp(&root, "work_item_material_candidate_freeze", arguments);
    let content = |response: Value| {
        assert_ne!(response["isError"], true, "{response}");
        response["structuredContent"].clone()
    };
    let plan = content(mcp(
        json!({"workItemId":id, "message":"published reservation fixture"}),
    ));
    let apply = || mcp(json!({"workItemId":id, "apply":plan}));
    let published = content(apply());
    let reflog = git(&root, &["reflog", "show", "--format=%H", "HEAD"]);
    let owner = git_dir.join("cockpit-local-candidate.owner");
    let hidden_owner = git_dir.join("displaced-fixture-owner");
    let own = git_dir.join("HEAD.lock");
    let foreign = git_dir.join("index.lock");
    let expected = match scenario {
        "foreign" => {
            fs::write(&foreign, b"unrelated Git lock").unwrap();
            "foreign_lock_preserved"
        }
        "mixed" => {
            fs::hard_link(&owner, &own).unwrap();
            fs::write(&foreign, b"unrelated Git lock").unwrap();
            "pending"
        }
        "missing" => {
            fs::hard_link(&owner, &own).unwrap();
            fs::rename(&owner, &hidden_owner).unwrap();
            "ownership_unverified"
        }
        _ => unreachable!(),
    };

    let response = apply();
    assert_ne!(
        response["isError"], true,
        "existing success must remain available: {response}"
    );
    if scenario == "mixed" {
        let path = fixture.path().join("mixed-reservation-plan.json");
        fs::write(&path, serde_json::to_vec(&plan).unwrap()).unwrap();
        let cli = candidate_cli(
            &root,
            &[
                "work-item",
                "material-review",
                "freeze",
                "--id",
                id,
                "--apply",
                path.to_str().unwrap(),
            ],
        );
        assert_eq!(cli, response["structuredContent"]);
    }
    assert_eq!(own.exists(), scenario != "foreign");
    if scenario != "missing" {
        assert_eq!(fs::read(&foreign).unwrap(), b"unrelated Git lock");
        fs::remove_file(&foreign).unwrap();
    } else {
        fs::rename(&hidden_owner, &owner).unwrap();
    }
    let replay = content(response);
    assert_eq!(replay["commit"], published["commit"]);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["nextAction"], "run_preflight");
    assert_eq!(replay["reservationCleanup"], expected);
    assert_eq!(
        git(&root, &["reflog", "show", "--format=%H", "HEAD"]),
        reflog
    );

    let settled = content(apply());
    assert_eq!(settled["commit"], published["commit"]);
    assert!(settled.get("reservationCleanup").is_none());
    assert!(!own.exists() && !foreign.exists());
}

#[test]
fn published_candidate_replay_surfaces_foreign_reservation_cleanup() {
    assert_exact_replay_keeps_commit_when_reservation_cleanup_is_unsettled("foreign");
}

#[test]
fn published_candidate_replay_surfaces_mixed_reservation_cleanup() {
    assert_exact_replay_keeps_commit_when_reservation_cleanup_is_unsettled("mixed");
}

#[test]
fn published_candidate_replay_surfaces_missing_reservation_marker() {
    assert_exact_replay_keeps_commit_when_reservation_cleanup_is_unsettled("missing");
}

#[test]
fn exact_published_candidate_reconciles_only_its_own_reservation_after_verify_and_finish() {
    let (fixture, root) = candidate_freeze_fixture(false);
    let id = "WI-CANDIDATE-FREEZE";
    let primary = fixture.path().join("primary");
    let primary_head = git(&primary, &["rev-parse", "HEAD"]);
    let git_dir = std::path::PathBuf::from(git(&root, &["rev-parse", "--absolute-git-dir"]));
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let original_summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();

    fs::write(
        root.join("README.md"),
        "published before finish resumes normally\n",
    )
    .unwrap();
    git(&root, &["add", "README.md"]);
    let plan = candidate_cli(
        &root,
        &[
            "work-item",
            "material-review",
            "freeze",
            "--id",
            id,
            "--message",
            "fixture publication with delayed reservation settlement",
        ],
    );
    let plan_path = fixture.path().join("exact-native-candidate-plan.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let apply_args = [
        "work-item",
        "material-review",
        "freeze",
        "--id",
        id,
        "--apply",
        plan_path.to_str().unwrap(),
    ];
    let published = candidate_cli(&root, &apply_args);
    let owner = git_dir.join("cockpit-local-candidate.owner");
    let locks = ["locked", "HEAD.lock", "index.lock"].map(|name| git_dir.join(name));
    for path in &locks {
        fs::hard_link(&owner, path).unwrap();
    }
    let owner_bytes = fs::read(owner).unwrap();

    let refreshed = candidate_cli(
        &root,
        &["preflight", "--contract", contract_path.to_str().unwrap()],
    );
    assert_eq!(refreshed["state"], "green", "{refreshed:#}");
    let execution = candidate_cli(&root, &["verify", "--work-item", id, "--command", "true"]);
    assert_eq!(execution["passed"], true, "{execution:#}");
    let finished = candidate_cli(&root, &["finish", "--id", id, "--json"]);
    assert_eq!(finished["state"], "finish_ready", "{finished:#}");
    let summary_bytes = fs::read(&summary_path).unwrap();
    let current_summary: Value = serde_json::from_slice(&summary_bytes).unwrap();
    assert_eq!(
        current_summary["localCandidateCheckpoint"],
        original_summary["localCandidateCheckpoint"]
    );
    assert!(original_summary["checkpointEvidence"].is_null());
    assert!(current_summary["checkpointEvidence"].is_null());
    for field in [
        "checkpointAt",
        "checkpointContractDigest",
        "localCandidateCheckpoint",
    ] {
        assert_eq!(original_summary[field], current_summary[field], "{field}");
    }
    assert_eq!(
        original_summary["checkpointRepositorySnapshotDigest"],
        current_summary["localCandidateCheckpoint"]["snapshotDigest"],
    );
    assert_ne!(
        original_summary["checkpointRepositorySnapshotDigest"],
        current_summary["checkpointRepositorySnapshotDigest"],
    );
    let contract_bytes = fs::read(&contract_path).unwrap();
    let evidence = root.join(format!(".ai/evidence/{id}.verification.json"));
    let evidence_bytes = fs::read(&evidence).unwrap();
    let prepared = git_dir.join(format!(
        "cockpit-material-candidate-{}.json",
        plan["planDigest"]
            .as_str()
            .unwrap()
            .trim_start_matches("sha256:"),
    ));
    let prepared_bytes = fs::read(&prepared).unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);
    let index = fs::read(git_dir.join("index")).unwrap();
    let reflog = git(&root, &["reflog", "show", "--format=%H", "HEAD"]);

    let replay = || {
        candidate_fixture_command(&root)
            .args(apply_args)
            .arg("--repo")
            .arg(&root)
            .output()
            .unwrap()
    };
    let assert_owned_locks_unchanged = || {
        assert!(
            locks
                .iter()
                .all(|path| fs::read(path).unwrap() == owner_bytes)
        );
    };
    let mut legacy: Value = serde_json::from_slice(&prepared_bytes).unwrap();
    assert!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("nativeCustodyDigest")
            .is_some()
    );
    fs::write(&prepared, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let refused = replay();
    assert!(!refused.status.success(), "{refused:?}");
    assert_owned_locks_unchanged();
    fs::write(&prepared, &prepared_bytes).unwrap();

    let mut changed_contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
    changed_contract["scope"] = json!(["not-the-approved-source.md"]);
    fs::write(
        &contract_path,
        serde_json::to_vec(&changed_contract).unwrap(),
    )
    .unwrap();
    let refused = replay();
    assert!(!refused.status.success(), "{refused:?}");
    assert_owned_locks_unchanged();
    fs::write(&contract_path, &contract_bytes).unwrap();

    fs::remove_file(&locks[2]).unwrap();
    fs::write(&locks[2], b"fixture third-party Git lock").unwrap();
    let mixed = replay();
    assert!(mixed.status.success(), "{mixed:?}");
    let mixed: Value = serde_json::from_slice(&mixed.stdout).unwrap();
    assert_eq!(mixed["commit"], published["commit"]);
    assert_eq!(mixed["reservationCleanup"], "pending");
    assert_eq!(fs::read(&locks[0]).unwrap(), owner_bytes);
    assert_eq!(fs::read(&locks[1]).unwrap(), owner_bytes);
    assert_eq!(
        fs::read(&locks[2]).unwrap(),
        b"fixture third-party Git lock"
    );
    fs::remove_file(&locks[2]).unwrap();
    fs::hard_link(git_dir.join("cockpit-local-candidate.owner"), &locks[2]).unwrap();

    let result = replay();
    assert!(result.status.success(), "{:?}", result);
    let recovered: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(recovered["commit"], published["commit"]);
    assert_eq!(recovered["replayed"], true);
    assert_eq!(recovered["nextAction"], "refresh_status");
    assert!(recovered.get("reservationCleanup").is_none());
    assert!(locks.iter().all(|path| !path.exists()));
    assert_eq!(
        fs::read(git_dir.join("cockpit-local-candidate.owner")).unwrap(),
        owner_bytes
    );
    assert_eq!(fs::read(summary_path).unwrap(), summary_bytes);
    assert_eq!(fs::read(contract_path).unwrap(), contract_bytes);
    assert_eq!(fs::read(evidence).unwrap(), evidence_bytes);
    assert_eq!(fs::read(prepared).unwrap(), prepared_bytes);
    assert_eq!(fs::read(git_dir.join("index")).unwrap(), index);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        git(&root, &["reflog", "show", "--format=%H", "HEAD"]),
        reflog
    );
    assert_eq!(git(&primary, &["rev-parse", "HEAD"]), primary_head);
    assert_eq!(published["commit"], head);
}
