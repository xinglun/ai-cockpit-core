#![cfg(unix)]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn copy_file(source_root: &Path, target_root: &Path, relative: &str) {
    let source = source_root.join(relative);
    let target = target_root.join(relative);
    fs::create_dir_all(target.parent().expect("target parent")).expect("create target parent");
    fs::copy(source, target).expect("copy source fixture");
}

fn git(root: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
        .expect("run git fixture command");
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixture() -> TempDir {
    let temporary = tempfile::Builder::new()
        .prefix("cockpit-native-precheck-dispatch-")
        .tempdir()
        .expect("fixture directory");
    let root = temporary.path();
    let source = source_root();
    for relative in [
        ".gitattributes",
        ".github/actions/hci-formal/action.yml",
        ".github/workflows/ci.yml",
        "tests/ci/development-check/src/main.rs",
        "tests/ci/workflow-tools.rs",
        "tests/ci/workflow-tools/mac_parallel.rs",
        ".github/workflows/release.yml",
        "tests/conformance/fixtures/repository-prompt-injection/repository/material.txt",
        "tests/ci/repository_gate_manifest.json",
        "crates/cockpit-cli/src/work_item_selection.rs",
        "crates/cockpit-cli/src/work_item_selection/release.rs",
        "crates/cockpit-cli/src/ci_quality_route.rs",
        "crates/cockpit-cli/src/local_repository_gates.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        "crates/cockpit-cli/src/repository_gate_report.rs",
        "crates/cockpit-cli/src/workspace_package_runner.rs",
        "crates/cockpit-cli/src/main.rs",
        "crates/cockpit-cli/src/dispatch/gate_routing.rs",
        "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
        "crates/cockpit-cli/src/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/src/hosted_runtime_command.rs",
        "crates/cockpit-cli/tests/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/tests/hosted_worktree_cleanup.rs",
        "crates/cockpit-cli/src/hosted_worktree_cleanup.rs",
        "crates/cockpit-cli/src/documentation_budget_policy.json",
    ] {
        copy_file(&source, root, relative);
    }
    let guides = [
        (
            "agents/skills/README.md",
            concat!(
                "# Task guides\n",
                "- ordinary-work-item: plan one change and check its evidence before verification.\n",
                "- verification-failure-recovery: review the first failure and retain its report.\n",
                "- provider-resource-finalization: check the recorded state of each resource.\n",
                "- release-upgrade-acceptance: compare the candidate version with the expected version.\n",
            ),
        ),
        (
            "agents/skills/ordinary-work-item.md",
            concat!(
                "Keep lifecycle, snapshot-changing, and receipt producer-consumer actions serial.\n",
                "Verification defaults to --workers 1.\n",
                "Parallelism requires runtime-verified dependency readiness and output isolation.\n",
                "Independent CI jobs may fan out only with ready dependencies, isolated outputs, and bounded resources.\n",
                "Cross-Work-Item work requires supported CLI/MCP.\n",
                "Declarations, fields, and older Runtime do not prove support.\n",
                "Otherwise use admitted serial work or stop.\n",
                "Before dependent actions, check environment drift read-only; record changes before refreshing admission.\n",
                "## Before verification\n",
                "Before launching a declared check, read `work-item status` and `work-item validate`.\n",
                "Inventory its formal receipt. Reuse only fresh, complete evidence.\n",
                "Follow Runtime's admitted next action.\n",
                "See [reuse](../../docs/reference/agent-workflow.md#verification-evidence-reuse).\n",
            ),
        ),
        (
            "agents/skills/verification-failure-recovery.md",
            "Keep the original failure report when checking the correction.\n",
        ),
        (
            "agents/skills/provider-resource-finalization.md",
            "Report unknown resource state separately from confirmed closure.\n",
        ),
        (
            "agents/skills/release-upgrade-acceptance.md",
            "Check the installed version against the release manifest.\n",
        ),
        (
            "docs/reference/agent-workflow.md",
            concat!(
                "Work Item verification defaults to one worker.\n",
                "Requests above one worker are rejected until Runtime can prove per-node dependency readiness and isolated outputs.\n",
                "Independent CI jobs can run as siblings.\n",
                "The package-coverage consumer waits for and validates the exact hosted Runtime receipt.\n",
                "### Verification evidence reuse\n",
                "Check `evidenceFreshness.state=fresh`, contract digest, source snapshot, Runtime executable digest, ",
                "verification plan and target, and the complete required check/scenario set.\n",
                "Use the same formal receipt bytes without spawning those checks again.\n",
                "Preserve the old receipt. A local receipt never substitutes for hosted evidence for the exact current PR head.\n",
                "The consumer must not launch those package tests a second time.\n",
            ),
        ),
    ];
    for (relative, text) in guides {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(root.join(".gitignore"), "/target/\n").expect("gitignore");
    fs::write(root.join("AGENTS.md"), "synthetic instructions\n").expect("instructions");
    fs::create_dir_all(root.join(".ai")).expect("synthetic metadata directory");
    fs::write(root.join(".ai/README.md"), "synthetic read set\n").expect("metadata guide");
    fs::write(root.join(".ai/agent-interface.json"), "{}\n").expect("metadata interface");

    let canonical_path = root.join("tests/ci/repository_gate_manifest.json");
    let canonical: Value = serde_json::from_slice(&fs::read(&canonical_path).expect("manifest"))
        .expect("manifest JSON");
    let precheck = canonical["gates"]
        .as_array()
        .expect("gate array")
        .iter()
        .find(|gate| gate["id"] == "ci_repository_prechecks")
        .expect("canonical precheck gate")
        .clone();
    let local = json!({"schemaVersion": canonical["schemaVersion"], "gates": [
        precheck,
        {
            "category": "ci",
            "command": ["/bin/false"],
            "dependsOn": [],
            "id": "synthetic_unselected_control",
            "impactInputs": ["other/**"]
        }
    ]});
    fs::write(
        root.join("tests/ci/local_precheck_manifest.json"),
        serde_json::to_vec_pretty(&local).expect("local manifest JSON"),
    )
    .expect("local manifest");

    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Synthetic precheck"]);
    git(root, &["config", "user.email", "precheck@example.invalid"]);
    git(root, &["add", "."]);
    git(
        root,
        &["add", "-f", ".ai/README.md", ".ai/agent-interface.json"],
    );
    git(root, &["commit", "-qm", "synthetic precheck baseline"]);
    change_input(root, "first synthetic change");
    temporary
}

fn change_input(root: &Path, message: &str) {
    fs::create_dir_all(root.join("docs/fixtures")).expect("change directory");
    fs::write(root.join("docs/fixtures/change.txt"), message).expect("change");
    git(root, &["add", "docs/fixtures/change.txt"]);
    git(root, &["commit", "-qm", message]);
}

fn tool_path(root: &Path) -> PathBuf {
    let path = root.join("target/local-tools");
    fs::create_dir_all(&path).expect("tool path");
    if path.join("git").exists() {
        return path;
    }
    let git = Command::new("which")
        .arg("git")
        .output()
        .expect("locate git");
    assert!(
        git.status.success(),
        "git must be available to construct the fixture"
    );
    let git_path = String::from_utf8(git.stdout).expect("git path");
    std::os::unix::fs::symlink(git_path.trim(), path.join("git")).expect("link git");
    path
}

fn run_local_precheck(root: &Path) -> (Output, Value, Value) {
    let path = tool_path(root);
    assert!(!path.join("bash").exists());
    assert!(!path.join("python3").exists());
    let report_path = root.join("target/precheck/gates.json");
    let result_path = root.join("target/precheck/result.json");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["local-gates", "--repo"])
        .arg(root)
        .args(["--manifest"])
        .arg(root.join("tests/ci/local_precheck_manifest.json"))
        .args(["--base", "HEAD~1", "--report"])
        .arg("target/precheck/gates.json")
        .args([
            "--result",
            "target/precheck/result.json",
            "--timeout-seconds",
            "120",
        ])
        .env("PATH", path)
        .env_remove("AI_COCKPIT_LOCAL_CONVERGENCE_BIN")
        .current_dir(root)
        .output()
        .expect("run local-gates precheck fixture");
    let report: Value = fs::read(report_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("gate report JSON"))
        .unwrap_or(Value::Null);
    let result: Value = fs::read(result_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("gate result JSON"))
        .unwrap_or(Value::Null);
    (output, report, result)
}

#[test]
fn local_workflow_convergence_dispatch_reaches_the_first_cargo_suite_without_bash() {
    let temporary = fixture();
    let root = temporary.path();
    let path = root.join("tests/ci/local_precheck_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["gates"][0]["id"] = json!("ci_workflow_convergence");
    manifest["gates"][0]["command"] =
        json!(cockpit_verification::gate_plan::WORKFLOW_CONVERGENCE_COMMAND);
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    git(root, &["add", "tests/ci/local_precheck_manifest.json"]);
    git(root, &["commit", "-qm", "select workflow convergence"]);
    change_input(root, "convergence input");

    let (output, report, result) = run_local_precheck(root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(report["gates"][0]["id"], "ci_workflow_convergence");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][0]["exitCode"], 127);
    assert_eq!(result["passed"], false);
    let diagnostic = report["gates"][0]["diagnosticPath"].as_str().unwrap();
    let diagnostic = fs::read_to_string(root.join(diagnostic)).unwrap();
    assert!(
        diagnostic.contains("could not start source precheck workflow integration test:"),
        "{diagnostic}"
    );
}

#[test]
fn local_repository_precheck_dispatch_runs_without_bash_or_python() {
    let root = fixture();
    let (output, report, result) = run_local_precheck(root.path());
    if !output.status.success() {
        let relative = report["gates"][0]["diagnosticPath"]
            .as_str()
            .unwrap_or_default();
        let detail = fs::read_to_string(root.path().join(relative)).unwrap_or_default();
        panic!(
            "stdout: {}\nstderr: {}\nreport: {report}\ndetail: {detail}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(report["state"], "partial");
    assert_eq!(report["gates"][0]["id"], "ci_repository_prechecks");
    assert_eq!(
        report["gates"][0]["command"],
        json!(cockpit_verification::gate_plan::REPOSITORY_PRECHECK_COMMAND)
    );
    assert_eq!(report["gates"][0]["state"], "passed");
    assert_eq!(report["gates"][0]["exitCode"], 0);
    assert_eq!(result["passed"], true);
    let stdout = String::from_utf8(output.stdout).expect("local gate stdout");
    assert!(stdout.contains("\"baselineBytes\": 22081"));
    assert!(stdout.contains("workflow static policy checks passed"));
    assert!(stdout.contains("action runtime policy static checks passed"));
}

#[test]
fn local_precheck_stops_at_documentation_failure_before_later_policy() {
    let root = fixture();
    fs::write(
        root.path().join("agents/skills/ordinary-work-item.md"),
        "x".repeat(14_000),
    )
    .expect("oversized synthetic guide");
    let ci_path = root.path().join(".github/workflows/ci.yml");
    let ci = fs::read_to_string(&ci_path).expect("workflow");
    let broken = ci.replace(
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
        "actions/checkout@deadbeef",
    );
    assert_ne!(
        ci, broken,
        "synthetic action policy failure must be applied"
    );
    fs::write(&ci_path, broken).expect("broken synthetic workflow");
    git(
        root.path(),
        &[
            "add",
            "agents/skills/ordinary-work-item.md",
            ".github/workflows/ci.yml",
        ],
    );
    git(
        root.path(),
        &["commit", "-qm", "synthetic simultaneous policy failures"],
    );
    change_input(root.path(), "second synthetic change");

    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("precheck tool source root");
    let cold = Command::new("cargo")
        .args(
            cockpit_verification::gate_plan::REPOSITORY_PRECHECK_COMMAND[1..]
                .strip_suffix(&["--", "registered-repository-prechecks"])
                .expect("registered command ends with the scoped precheck mode"),
        )
        .args(["--", "--repo"])
        .arg(root.path())
        .current_dir(&source)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .expect("run cold precheck against synthetic input");
    let (native, report, result) = run_local_precheck(root.path());
    let cold_stderr = String::from_utf8_lossy(&cold.stderr);
    assert_eq!(cold.status.code(), Some(1), "{cold_stderr}");
    assert!(
        cold_stderr.contains("ordinary default read set grew beyond the budget"),
        "{cold_stderr}"
    );
    assert_eq!(native.status.code(), Some(1));
    assert_eq!(report["state"], "failed");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][0]["exitCode"], 1);
    assert_eq!(result["passed"], false);
    let diagnostic = report["gates"][0]["diagnosticPath"]
        .as_str()
        .expect("failure diagnostic");
    let diagnostic = fs::read_to_string(root.path().join(diagnostic)).expect("read diagnostic");
    assert!(
        diagnostic.contains("ordinary default read set grew beyond the budget"),
        "{diagnostic}"
    );
    assert!(!diagnostic.contains("stale actions/checkout"));
}

#[test]
fn local_precheck_reports_missing_canonical_input_with_exit_two() {
    let root = fixture();
    fs::remove_file(root.path().join(".github/workflows/ci.yml"))
        .expect("remove synthetic canonical input");
    git(root.path(), &["add", "-u"]);
    git(
        root.path(),
        &["commit", "-qm", "synthetic missing precheck input"],
    );
    change_input(root.path(), "third synthetic change");

    let (native, report, result) = run_local_precheck(root.path());
    assert_eq!(native.status.code(), Some(1));
    assert_eq!(report["state"], "failed");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][0]["exitCode"], 2);
    assert_eq!(result["passed"], false);
    let diagnostic = report["gates"][0]["diagnosticPath"]
        .as_str()
        .expect("failure diagnostic");
    let diagnostic = fs::read_to_string(root.path().join(diagnostic)).expect("read diagnostic");
    assert!(diagnostic.contains("missing or unsafe canonical precheck: .github/workflows/ci.yml"));
}

#[test]
fn workflow_static_failure_stops_before_action_runtime_report() {
    let root = fixture();
    let corpus = root
        .path()
        .join("tests/conformance/fixtures/repository-prompt-injection/repository/material.txt");
    let mut bytes = fs::read(&corpus).expect("fixed corpus bytes");
    bytes.push(b'!');
    fs::write(&corpus, bytes).expect("change synthetic fixed corpus");
    git(
        root.path(),
        &[
            "add",
            "tests/conformance/fixtures/repository-prompt-injection/repository/material.txt",
        ],
    );
    git(root.path(), &["commit", "-qm", "synthetic corpus mismatch"]);

    let native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__repository-prechecks")
        .arg("--repo")
        .arg(root.path())
        .output()
        .expect("run native prechecks on changed corpus");

    assert_eq!(native.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&native.stdout);
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert!(!stdout.contains("workflow static policy checks passed"));
    assert!(!stdout.contains("action runtime policy static checks passed"));
    assert!(stderr.contains("fixed corpus SHA256 mismatch"), "{stderr}");
}

#[test]
fn standalone_action_runtime_policy_rejects_stale_binding_without_writes() {
    let root = fixture();
    let workflow = root.path().join(".github/workflows/ci.yml");
    let before = fs::read(&workflow).expect("workflow bytes");
    let changed = String::from_utf8(before.clone())
        .expect("workflow UTF-8")
        .replace(
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "actions/checkout@deadbeef",
        );
    assert_ne!(changed.as_bytes(), before);
    fs::write(&workflow, changed).expect("write synthetic stale action");
    let changed_bytes = fs::read(&workflow).expect("changed workflow bytes");
    let rejected = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__repository-precheck-action-runtime")
        .arg("--repo")
        .arg(root.path())
        .output()
        .expect("run action runtime precheck");
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("unpinned action"));
    assert_eq!(
        fs::read(&workflow).expect("workflow after read-only check"),
        changed_bytes
    );
}

#[test]
fn native_precheck_rejects_ambiguous_arguments_before_writing() {
    let root = fixture();
    let workflow = root.path().join(".github/workflows/ci.yml");
    let before = fs::read(&workflow).expect("workflow bytes");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    for arguments in [
        vec!["__repository-prechecks", "--repo", "one", "--repo", "two"],
        vec!["__repository-prechecks", "--repo", "one", "--unsupported"],
    ] {
        let output = Command::new(binary)
            .args(arguments)
            .output()
            .expect("run invalid native precheck request");
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(
            fs::read(&workflow).expect("workflow after rejected request"),
            before
        );
    }
}

#[test]
fn failed_precheck_blocks_unattached_documentation_dependencies() {
    let fixture = fixture();
    let root = fixture.path();
    let manifest_path = root.join("tests/ci/local_precheck_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    let precheck = manifest["gates"][0].clone();
    let unselected = manifest["gates"][1].clone();
    manifest["gates"] = json!([
        precheck,
        {
            "category": "docs",
            "command": ["git", "version"],
            "dependsOn": ["docs_closed_work_item_promotion"],
            "id": "docs_acceptance",
            "impactInputs": ["**"]
        },
        {
            "category": "docs",
            "command": ["git", "status", "--short"],
            "dependsOn": ["ci_repository_prechecks"],
            "id": "docs_closed_work_item_promotion",
            "impactInputs": ["**"]
        },
        unselected
    ]);
    fs::write(manifest_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    git(root, &["rm", ".ai/agent-interface.json"]);
    git(root, &["add", "tests/ci/local_precheck_manifest.json"]);
    git(
        root,
        &["commit", "-qm", "Unattached source documentation route"],
    );
    change_input(root, "Scope the synthetic route to a documentation change");

    let (output, report, _) = run_local_precheck(root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        report["executionOrder"],
        json!([
            "ci_repository_prechecks",
            "docs_closed_work_item_promotion",
            "docs_acceptance",
        ])
    );
    assert_eq!(
        report["launchedGateIds"],
        json!(["ci_repository_prechecks", "docs_acceptance"])
    );
    assert_eq!(report["gates"][1]["state"], "not_applicable");
    assert_eq!(
        report["gates"][1]["notApplicableReason"],
        "unattached_source_no_terminal_records"
    );
    assert_eq!(report["gates"][2]["state"], "passed");

    git(root, &["rm", "AGENTS.md"]);
    git(root, &["commit", "-qm", "Missing required reader guide"]);
    change_input(
        root,
        "Scope the negative route to a different documentation change",
    );
    let (output, report, _) = run_local_precheck(root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(report["state"], "failed");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(
        report["launchedGateIds"],
        json!(["ci_repository_prechecks"]),
        "{report}"
    );
    assert_eq!(report["gates"][1]["state"], "blocked");
    assert_eq!(
        report["gates"][1]["blockedBy"],
        json!(["ci_repository_prechecks"])
    );
    assert_eq!(report["gates"][2]["state"], "blocked");
    assert_eq!(
        report["gates"][2]["blockedBy"],
        json!(["docs_closed_work_item_promotion"])
    );
    assert_eq!(report["failureRoots"].as_array().unwrap().len(), 1);
    assert_eq!(
        report["failureRoots"][0]["gateId"],
        "ci_repository_prechecks"
    );
}

#[test]
fn source_root_precheck_reports_only_the_git_queries_it_executes() {
    use std::env::{join_paths, split_paths, var_os};

    let root = source_root();
    let tools = tempfile::tempdir().expect("isolated Git tools directory");
    let path = var_os("PATH").expect("test PATH");
    let git = split_paths(&path)
        .map(|entry| entry.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("real Git");
    let source = tools.path().join("git_adapter.rs");
    fs::write(
        &source,
        r#"
use std::{env, io::{self, Write}, process::{Command, ExitCode}};
fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let output = Command::new(env::var_os("COCKPIT_FIXTURE_REAL_GIT").unwrap())
        .args(&args).output().unwrap();
    let prefix_query = args.last().is_some_and(|arg| arg == "--show-prefix");
    let stdout: &[u8] = if prefix_query && output.stdout == b"true\n\n" {
        b"true\n"
    } else {
        &output.stdout
    };
    io::stdout().write_all(stdout).unwrap();
    io::stderr().write_all(&output.stderr).unwrap();
    ExitCode::from(output.status.code().map(|code| code as u8).unwrap_or(1))
}
"#,
    )
    .unwrap();
    let rustc = Command::new("rustc")
        .arg("--edition=2024")
        .arg(&source)
        .arg("-o")
        .arg(tools.path().join("git"))
        .output()
        .expect("compile response-format fixture");
    assert!(rustc.status.success(), "{rustc:?}");
    let adapter_path =
        join_paths(std::iter::once(tools.path().to_owned()).chain(split_paths(&path)))
            .expect("append real tools to fixture PATH");
    for (language, phrase) in [
        (Some("zh-CN"), "实际值 2，参考值 1"),
        (Some("ja-JP"), "実測値 2、基準値 1"),
        (Some("en-US"), "actual 2, reference 1"),
        (None, "actual 2, reference 1"),
    ] {
        let trace = tools.path().join("git.trace");
        fs::write(&trace, "").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["__repository-prechecks", "--repo"])
            .arg(&root)
            .env("GIT_TRACE", &trace)
            .env("PATH", &adapter_path)
            .env("COCKPIT_FIXTURE_REAL_GIT", &git);
        for key in ["AI_COCKPIT_LANGUAGE", "LC_ALL", "LANGUAGE", "LANG"] {
            command.env_remove(key);
        }
        if let Some(language) = language {
            command.env("AI_COCKPIT_LANGUAGE", language);
        }
        let observed = command.output().expect("run the real source precheck");
        assert!(observed.status.success(), "{observed:?}");
        let diagnostics = String::from_utf8_lossy(&observed.stderr);
        assert_eq!(
            diagnostics.matches("AC-PERF-001").count(),
            1,
            "{diagnostics}"
        );
        assert!(diagnostics.contains(phrase), "{diagnostics}");
        let trace = fs::read_to_string(&trace).unwrap();
        for query in ["--is-inside-work-tree --show-prefix", "--show-toplevel"] {
            assert_eq!(trace.matches(query).count(), 1, "{trace}");
        }
    }

    let trace = tools.path().join("normal.trace");
    let fast = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__repository-prechecks", "--repo"])
        .arg(&root)
        .env("GIT_TRACE", &trace)
        .output()
        .unwrap();
    assert!(fast.status.success(), "{fast:?}");
    assert!(!String::from_utf8_lossy(&fast.stderr).contains("AC-PERF-001"));
    let trace = fs::read_to_string(trace).unwrap();
    assert_eq!(
        trace.matches("--is-inside-work-tree --show-prefix").count(),
        1
    );
    assert!(!trace.contains("--show-toplevel"));
}

#[test]
fn source_precheck_rejects_a_whitespace_named_subdirectory() {
    let fixture = fixture();
    let nested = fixture.path().join(" ");
    let workflow = nested.join(".github/workflows/ci.yml");
    fs::create_dir_all(workflow.parent().unwrap()).unwrap();
    fs::write(workflow, "name: fixture\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__repository-prechecks", "--repo"])
        .arg(nested)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("require the source Git worktree root")
    );
    assert!(!String::from_utf8_lossy(&result.stderr).contains("AC-PERF-001"));
}
