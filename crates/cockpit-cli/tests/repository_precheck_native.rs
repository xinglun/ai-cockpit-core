use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn copy_path(source_root: &Path, destination_root: &Path, relative: &str) {
    let source = source_root.join(relative);
    let destination = destination_root.join(relative);
    fs::create_dir_all(destination.parent().expect("destination parent")).unwrap();
    fs::copy(source, destination).unwrap();
}

fn fixture() -> (TempDir, PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().to_path_buf();
    let source = project_root();
    for relative in [
        "tests/ci/repository_gate_manifest.json",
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
        ".github/workflows/ci.yml",
        ".github/workflows/release.yml",
    ] {
        copy_path(&source, &root, relative);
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
    fs::write(
        root.join("AGENTS.md"),
        "synthetic repository instructions\n",
    )
    .unwrap();
    fs::create_dir_all(root.join(".ai")).unwrap();
    fs::write(root.join(".ai/README.md"), "synthetic read-set fixture\n").unwrap();
    fs::write(root.join(".ai/agent-interface.json"), "{}\n").unwrap();
    (temporary, root)
}

fn run_native(command: &str, root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg(command)
        .arg("--repo")
        .arg(root)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn legacy_json(value: &serde_json::Value) -> String {
    let compact = serde_json::to_string(value).unwrap();
    let mut output = String::with_capacity(compact.len() + 32);
    let mut in_string = false;
    let mut escaped = false;
    for character in compact.chars() {
        output.push(character);
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
        } else if character == '"' {
            in_string = true;
        } else if character == ',' || character == ':' {
            output.push(' ');
        }
    }
    output
}

#[test]
fn documentation_policy_emits_the_legacy_report_shape() {
    let (_temporary, root) = fixture();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let report: serde_json::Value = serde_json::from_str(stdout(&output).trim()).unwrap();
    let mut keys = report
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "baselineBytes",
            "currentBytes",
            "files",
            "omittedUntrackedGeneratedFiles",
            "reductionBytes",
            "reductionPercent",
        ]
    );
    assert_eq!(report["baselineBytes"], 22_081);
    assert_eq!(
        report["omittedUntrackedGeneratedFiles"],
        serde_json::json!([])
    );
    assert_eq!(report["files"].as_object().unwrap().len(), 5);
    assert!(report["currentBytes"].as_u64().unwrap() <= 13_248);
    assert!(report["reductionBytes"].as_i64().unwrap() > 0);
    let paths = [
        "AGENTS.md",
        ".ai/README.md",
        ".ai/agent-interface.json",
        "agents/skills/README.md",
        "agents/skills/ordinary-work-item.md",
    ];
    let files = paths
        .iter()
        .map(|path| {
            (
                (*path).to_string(),
                fs::metadata(root.join(path)).unwrap().len(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let current = files.values().sum::<u64>();
    let reduction = 22_081_i64 - current as i64;
    let percent = (reduction as f64 / 22_081.0 * 100.0 * 10.0).round_ties_even() / 10.0;
    let expected = serde_json::json!({
        "baselineBytes": 22_081,
        "currentBytes": current,
        "reductionBytes": reduction,
        "reductionPercent": percent,
        "files": files,
        "omittedUntrackedGeneratedFiles": [],
    });
    assert_eq!(stdout(&output).trim(), legacy_json(&expected));
}

#[test]
fn documentation_policy_uses_runtime_source_not_target_repository_policy() {
    let (_temporary, root) = fixture();
    let target_policy = root.join("crates/cockpit-cli/src/documentation_budget_policy.json");
    fs::create_dir_all(target_policy.parent().unwrap()).unwrap();
    fs::write(target_policy, br#"{"baselineBytes":1,"maximumBytes":1}"#).unwrap();

    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let report: serde_json::Value = serde_json::from_str(stdout(&output).trim()).unwrap();
    assert_eq!(report["baselineBytes"], 22_081);
}

#[test]
fn documentation_policy_rejects_budget_growth_and_missing_rules() {
    let (_temporary, root) = fixture();
    fs::write(
        root.join("agents/skills/ordinary-work-item.md"),
        format!("{}\nprovider\n", "x".repeat(13_000)),
    )
    .unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("budget"));

    let (_temporary, root) = fixture();
    fs::write(
        root.join("agents/skills/ordinary-work-item.md"),
        "## Before Verification\nordinary\n",
    )
    .unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("required verification entry rule"));
}

#[test]
fn documentation_policy_preserves_generated_file_index_semantics() {
    let (_temporary, root) = fixture();
    Command::new("git")
        .args(["init", "--quiet"])
        .arg(&root)
        .status()
        .unwrap();
    fs::remove_file(root.join(".ai/agent-interface.json")).unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let report: serde_json::Value = serde_json::from_str(stdout(&output).trim()).unwrap();
    assert_eq!(
        report["omittedUntrackedGeneratedFiles"],
        serde_json::json!([".ai/agent-interface.json"])
    );

    let omitted_total = report["currentBytes"].as_u64().unwrap();
    let expected = [
        "AGENTS.md",
        ".ai/README.md",
        "agents/skills/README.md",
        "agents/skills/ordinary-work-item.md",
    ]
    .iter()
    .map(|path| fs::metadata(root.join(path)).unwrap().len())
    .sum::<u64>();
    assert_eq!(omitted_total, expected);
    assert!(report["files"].get(".ai/agent-interface.json").is_none());
    assert_eq!(report["files"].as_object().unwrap().len(), 4);

    let generated = b"{\"fixture\":true}\n";
    fs::write(root.join(".ai/agent-interface.json"), generated).unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let report: serde_json::Value = serde_json::from_str(stdout(&output).trim()).unwrap();
    assert_eq!(report["files"][".ai/agent-interface.json"], generated.len());
    assert_eq!(
        report["currentBytes"],
        omitted_total + generated.len() as u64
    );
    assert_eq!(
        report["omittedUntrackedGeneratedFiles"],
        serde_json::json!([])
    );
    Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["add", "-f", ".ai/agent-interface.json"])
        .status()
        .unwrap();
    fs::remove_file(root.join(".ai/agent-interface.json")).unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("tracked generated interface is missing"));
    assert!(stdout(&output).is_empty());

    assert!(
        Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["rm", "--cached", "--quiet", ".ai/agent-interface.json"])
            .status()
            .unwrap()
            .success()
    );
    fs::remove_file(root.join("AGENTS.md")).unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("required read-set entry is missing: AGENTS.md"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn documentation_policy_rejects_missing_reuse_contract_and_manifest_entry() {
    let (_temporary, root) = fixture();
    let workflow = root.join("docs/reference/agent-workflow.md");
    fs::write(&workflow, "### Verification Evidence Reuse\nSynthetic.\n").unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("verification reuse guidance omits required rule"));

    let (_temporary, root) = fixture();
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    let original: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let mut changed = original;
    let gates = changed["gates"].as_array().unwrap();
    let retained = gates
        .iter()
        .filter(|gate| gate["id"] != "ci_hosted_runtime_verification_regression")
        .cloned()
        .collect();
    changed["gates"] = serde_json::Value::Array(retained);
    fs::write(&manifest, serde_json::to_vec(&changed).unwrap()).unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("not protected by ci_hosted_runtime_verification_regression"));
}

#[cfg(unix)]
#[test]
fn documentation_policy_rejects_a_symlink_in_the_read_set() {
    use std::os::unix::fs::symlink;

    let (_temporary, root) = fixture();
    fs::remove_file(root.join("AGENTS.md")).unwrap();
    symlink(root.join(".ai/README.md"), root.join("AGENTS.md")).unwrap();
    let output = run_native("__repository-precheck-doc-budget", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("not a regular file: AGENTS.md"));
}

#[test]
fn action_policy_accepts_the_current_workflows_and_rejects_stale_or_missing_pins() {
    let (_temporary, root) = fixture();
    let output = run_native("__repository-precheck-action-runtime", &root);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "action runtime policy passed: .github/workflows/ci.yml .github/workflows/release.yml\naction runtime policy static checks passed\n"
    );

    let ci = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&ci).unwrap();
    fs::write(
        &ci,
        original.replace(
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "actions/checkout@v7",
        ),
    )
    .unwrap();
    let output = run_native("__repository-precheck-action-runtime", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("unpinned action"));

    fs::write(
        &ci,
        original.replace(
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683",
        ),
    )
    .unwrap();
    let output = run_native("__repository-precheck-action-runtime", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("stale actions/checkout"));

    fs::write(
        &ci,
        original.replace(
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "",
        ),
    )
    .unwrap();
    let release = root.join(".github/workflows/release.yml");
    let release_original = fs::read_to_string(&release).unwrap();
    fs::write(
        &release,
        release_original.replace(
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "",
        ),
    )
    .unwrap();
    let output = run_native("__repository-precheck-action-runtime", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("required action is absent"));

    let (_temporary, root) = fixture();
    let ci = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&ci).unwrap();
    fs::write(
        &ci,
        format!(
            "{}\n  uses: unapproved/action@{}\n",
            original,
            "a".repeat(40)
        ),
    )
    .unwrap();
    let output = run_native("__repository-precheck-action-runtime", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("without an approved runtime baseline"));

    let (_temporary, root) = fixture();
    let ci = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&ci).unwrap();
    let modified = original.replace("__ci-quality-route run-hosted-gates", "other-runner");
    assert_ne!(modified, original);
    fs::write(&ci, modified).unwrap();
    let output = run_native("__repository-precheck-action-runtime", &root);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("missing a registered repository gate runner"));
}

#[test]
fn action_policy_checks_the_unique_semantic_dispatch_in_its_job() {
    let (_temporary, root) = fixture();
    let path = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&path).unwrap();
    let dispatch = "run: target/release/ai-cockpit __ci-quality-route run-hosted-gates";
    let folded = original.replacen(
        dispatch,
        "run: >-\n          target/release/ai-cockpit   __ci-quality-route\n          run-hosted-gates",
        1,
    );
    assert_ne!(folded, original);
    fs::write(&path, folded).unwrap();
    let check = || run_native("__repository-precheck-action-runtime", &root);
    let accepted = check();
    assert!(accepted.status.success(), "{}", stderr(&accepted));

    for invalid in [
        original.replace(dispatch, "run: false"),
        original.replace(dispatch, &format!("{dispatch}\n      - {dispatch}")),
        original
            .replace(dispatch, "run: false")
            .replace(
                "run: cargo fetch --locked --target x86_64-unknown-linux-gnu",
                dispatch,
            )
            .replace("  quality:", "  other-job:"),
    ] {
        fs::write(&path, &invalid).unwrap();
        let output = check();
        assert!(!output.status.success(), "{output:?}");
        assert!(
            stderr(&output).contains("registered repository gate runner"),
            "{output:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
    }
}

#[test]
fn action_runtime_regression_preserves_shell_gate_status_and_output() {
    let (_temporary, root) = fixture();
    let runner = "__repository-precheck-action-runtime-regression";
    let output = run_native(runner, &root);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "action runtime policy passed: .github/workflows/ci.yml .github/workflows/release.yml\naction runtime policy static checks passed\n"
    );

    let ci = root.join(".github/workflows/ci.yml");
    let input = fs::read_to_string(&ci).unwrap();
    fs::write(
        &ci,
        input.replace("3d3c42e5aac5ba805825da76410c181273ba90b1", "wrong-format"),
    )
    .unwrap();
    let release = root.join(".github/workflows/release.yml");
    let input = fs::read_to_string(&release).unwrap();
    fs::write(
        &release,
        input
            .replace("run_repository_gates.py", "other-runner.py")
            .replace(
                "run: target/release/ai-cockpit __repository-gate-execute --release-join --repo release-source",
                "other-native-runner",
            ),
    )
    .unwrap();
    let output = run_native(runner, &root);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output)
            .contains("missing a registered repository gate runner: .github/workflows/release.yml")
    );
    assert!(stdout(&output).is_empty());
}

#[test]
fn action_runtime_regression_rejects_a_missing_workflow() {
    let (_temporary, root) = fixture();
    fs::remove_file(root.join(".github/workflows/release.yml")).unwrap();
    let output = run_native("__repository-precheck-action-runtime-regression", &root);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("workflow is missing: .github/workflows/release.yml"));
    assert!(stdout(&output).is_empty());
}
