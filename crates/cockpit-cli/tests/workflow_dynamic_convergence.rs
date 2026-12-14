#![cfg(unix)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

#[path = "support/native_fixture.rs"]
mod native_fixture;

const CORPUS: &str =
    "tests/conformance/fixtures/repository-prompt-injection/repository/material.txt";
const CORPUS_HASH: &str = "a71f4b8cce7538d11f17367cea5e106aa152268c57624e5890fffaf2eb38a814";

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn run_git(root: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn copy_fixture_path(source: &Path, root: &Path, relative: &str) {
    let destination = root.join(relative);
    fs::create_dir_all(destination.parent().expect("parent directory")).expect("parent");
    fs::copy(source.join(relative), destination).expect("copy fixture path");
}

fn static_policy_fixture() -> (TempDir, PathBuf) {
    let temporary = tempfile::tempdir().expect("temporary repository");
    let root = temporary.path().to_path_buf();
    let source = source_root();
    for relative in [
        ".gitattributes",
        ".github/workflows/ci.yml",
        "tests/ci/development-check/src/main.rs",
        "tests/ci/workflow-tools.rs",
        ".github/workflows/release.yml",
        ".github/workflows/workflow-observation.yml",
        ".github/actions/hci-formal/action.yml",
        "crates/cockpit-cli/src/work_item_selection.rs",
        "crates/cockpit-cli/src/work_item_selection/release.rs",
        "crates/cockpit-cli/src/local_repository_gates.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        "crates/cockpit-cli/src/repository_gate_report.rs",
        "tests/ci/repository_gate_manifest.json",
        "crates/cockpit-cli/src/workspace_package_runner.rs",
        "crates/cockpit-cli/src/main.rs",
        "crates/cockpit-cli/src/dispatch/gate_routing.rs",
        "crates/cockpit-cli/src/ci_quality_route.rs",
        "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
        "crates/cockpit-cli/src/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/src/hosted_runtime_command.rs",
        "crates/cockpit-cli/tests/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/tests/hosted_worktree_cleanup.rs",
        "crates/cockpit-cli/src/hosted_worktree_cleanup.rs",
        CORPUS,
    ] {
        copy_fixture_path(&source, &root, relative);
    }
    run_git(&root, &["init", "--quiet"]);
    run_git(&root, &["config", "user.name", "Fixture"]);
    run_git(&root, &["config", "user.email", "fixture@example.invalid"]);
    run_git(&root, &["config", "core.autocrlf", "false"]);
    (temporary, root)
}

fn commit_all(root: &Path, message: &str) {
    run_git(root, &["add", "."]);
    run_git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            message,
        ],
    );
}

fn check_attributes(root: &Path, paths: &[&str]) -> Vec<(String, String, String)> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "core.attributesfile=/dev/null",
            "check-attr",
            "-z",
            "text",
            "diff",
            "--",
        ])
        .args(paths)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    let output = command.output().expect("git check-attr");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let fields = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(fields.len(), paths.len() * 6);
    fields
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triple| {
            (
                String::from_utf8(triple[0].to_vec()).expect("attribute path"),
                String::from_utf8(triple[1].to_vec()).expect("attribute name"),
                String::from_utf8(triple[2].to_vec()).expect("attribute value"),
            )
        })
        .collect()
}

fn policy(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__workflow-static-policy", "--repo"])
        .arg(root)
        .output()
        .expect("run Rust workflow policy")
}

fn fixture_hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn workflow_step<'a>(workflow: &'a str, name: &str) -> (usize, &'a str) {
    let marker = format!("      - name: {name}\n");
    let start = workflow.find(&marker).expect("workflow step");
    let body = &workflow[start + marker.len()..];
    let limit = body
        .lines()
        .scan(0, |offset, line| {
            let line_start = *offset;
            *offset += line.len() + 1;
            Some((line_start, line))
        })
        .find(|(_, line)| {
            let indent = line.len() - line.trim_start().len();
            !line.trim().is_empty()
                && (indent < 6 || (indent == 6 && line.trim_start().starts_with("- ")))
        })
        .map(|(offset, _)| offset)
        .unwrap_or(body.len());
    (start, &body[..limit])
}

struct RevisionBindingCase<'a> {
    method: &'a str,
    contract: &'a str,
    event: &'a str,
    checkout: Option<&'a str>,
    github_sha: Option<&'a str>,
    event_base: Option<&'a str>,
    context_base: Option<&'a str>,
    event_head: Option<&'a str>,
    context_head: Option<&'a str>,
}

fn run_revision_binding_case(
    repository: &Path,
    binder: &Path,
    package_probe: &Path,
    base: &str,
    source: &str,
    tested: &str,
    case: RevisionBindingCase<'_>,
) -> (Output, String, bool, Option<Value>) {
    let checkout = case.checkout.unwrap_or(tested);
    let github_sha = case.github_sha.unwrap_or(checkout);
    let event_base = case.event_base.unwrap_or(base);
    let context_base = case.context_base.unwrap_or(event_base);
    let event_head = case.event_head.unwrap_or(source);
    let context_head = case.context_head.unwrap_or(event_head);
    run_git(repository, &["checkout", "--quiet", "--detach", checkout]);
    let stage = if case.event == "pull_request" {
        "pull_request"
    } else {
        "merge"
    };
    let head = if case.event == "pull_request" {
        source
    } else {
        tested
    };
    fs::write(
        repository.join("target/quality-selection.json"),
        serde_json::to_vec(&json!({
            "selectionMethod": case.method,
            "contractPath": case.contract,
        }))
        .expect("selection JSON"),
    )
    .expect("write selection");
    fs::write(
        repository.join("target/quality-route.json"),
        serde_json::to_vec(&json!({
            "headRevision": head,
            "baseRevision": if case.event == "pull_request" { event_base } else { base },
            "stage": stage,
            "contractPath": case.contract,
            "selectedProfile": "strict",
        }))
        .expect("route JSON"),
    )
    .expect("write route");
    let event_path = repository.join("target/github-event.json");
    if case.event == "pull_request" {
        fs::write(
            &event_path,
            serde_json::to_vec(&json!({
                "pull_request": {
                    "base": { "sha": event_base },
                    "head": { "sha": event_head },
                },
            }))
            .expect("event JSON"),
        )
        .expect("write event");
    } else {
        fs::remove_file(&event_path).ok();
    }
    let output_path = repository.join("target/step-output");
    fs::write(&output_path, "").expect("initialize step output");
    let package_marker = repository.join("target/package-process-started");
    fs::remove_file(&package_marker).ok();
    fs::remove_file(repository.join("target/ci-revision-binding.json")).ok();
    let result = Command::new(binder)
        .arg("--quality")
        .current_dir(repository)
        .env("EVENT_NAME", case.event)
        .env("GITHUB_WORKSPACE", repository)
        .env("GITHUB_SHA", github_sha)
        .env("CI_QUALITY_EVENT_PATH", &event_path)
        .env("PR_HEAD_SHA", context_head)
        .env("PR_BASE_SHA", context_base)
        .env("GITHUB_OUTPUT", &output_path)
        .output()
        .expect("execute native workflow route binding");
    if result.status.success() {
        let probe = Command::new(package_probe)
            .arg("count")
            .arg(&package_marker)
            .current_dir(repository)
            .output()
            .expect("launch the dependent native package probe");
        assert!(probe.status.success(), "{probe:?}");
        assert_eq!(fs::read_to_string(&package_marker).unwrap(), "1");
    }
    let step_output = fs::read_to_string(output_path).expect("read step output");
    let binding_path = repository.join("target/ci-revision-binding.json");
    let binding = fs::read(binding_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    (result, step_output, package_marker.exists(), binding)
}

#[test]
fn mac_runner_routes_use_only_github_hosted_labels() {
    let ci = include_str!("../../../.github/workflows/ci.yml");
    let (_, mac) = ci.split_once("  macos-workspace:\n").unwrap();
    assert_eq!(
        mac.lines()
            .find(|line| line.trim_start().starts_with("runs-on:")),
        Some("    runs-on: macos-15")
    );
    let (_, development) = ci.split_once("  development-check:\n").unwrap();
    let route = development
        .lines()
        .find(|line| line.trim_start().starts_with("runs-on:"))
        .unwrap();
    assert!(route.contains(r#"inputs.development_platform == 'macos' && '["macos-15"]'"#));
    assert!(route.contains(r#"github.event_name == 'pull_request' && '["ubuntu-24.04"]'"#));
    assert!(!ci.contains("self-hosted"));
}

#[test]
fn quality_revision_binding_blocks_unbound_route_before_package_launch() {
    let source = source_root().canonicalize().expect("fixture source root");
    let workflow = fs::read_to_string(source.join(".github/workflows/ci.yml"))
        .expect("CI workflow")
        .replace("\r\n", "\n");
    let (binding_start, binding_step) = workflow_step(
        &workflow,
        "Bind source and tested revisions; validate the shared typed quality route",
    );
    assert_eq!(
        binding_step
            .split_once("        run: |\n")
            .unwrap()
            .1
            .trim(),
        r#"exec "$CI_QUALITY_REVISION_BINDER" --quality"#
    );
    let (package_start, package_step) =
        workflow_step(&workflow, "run repository gates exactly once");
    assert!(binding_start < package_start);
    for step in [binding_step, package_step] {
        assert!(!step.lines().any(|line| {
            line.starts_with("        if:") || line.starts_with("        continue-on-error:")
        }));
    }
    assert!(package_step.lines().any(|line| {
        line.trim() == "run: target/release/ai-cockpit __ci-quality-route run-hosted-gates"
    }));
    let binder_workspace = tempfile::Builder::new()
        .prefix("quality revision binder build ")
        .tempdir()
        .expect("isolated revision binder build directory");
    let binder_target = binder_workspace
        .path()
        .canonicalize()
        .expect("fixture build directory");
    assert!(!binder_target.starts_with(&source));
    let binder_manifest = source.join("tests/ci/gate-plan-artifact/Cargo.toml");
    let compile = Command::new(env!("CARGO"))
        .args(["build", "--locked", "--manifest-path"])
        .arg(&binder_manifest)
        .args([
            "--bin",
            "cockpit-ci-revision-binding",
            "--message-format=json",
            "--target-dir",
        ])
        .arg(&binder_target)
        .output()
        .expect("build standalone native revision binder");
    assert!(compile.status.success(), "{compile:?}");
    let artifacts = String::from_utf8(compile.stdout).expect("Cargo artifact output");
    let mut matches = artifacts
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| {
            if record["reason"] != "compiler-artifact"
                || record["target"]["name"] != "cockpit-ci-revision-binding"
                || record["target"]["kind"] != json!(["bin"])
                || record["manifest_path"].as_str().map(Path::new)
                    != Some(binder_manifest.as_path())
            {
                return None;
            }
            record["executable"].as_str().map(PathBuf::from)
        });
    let executable = matches
        .next()
        .expect("Cargo-selected native revision binder");
    assert!(
        matches.next().is_none(),
        "ambiguous revision binder artifacts"
    );
    assert!(fs::symlink_metadata(&executable).unwrap().is_file());
    let executable = executable.canonicalize().expect("resolved revision binder");
    assert!(executable.starts_with(&binder_target));
    let binder_directory = tempfile::Builder::new()
        .prefix("revision binding programs ")
        .tempdir()
        .expect("isolated revision binder executable");
    let binder = binder_directory.path().join("cockpit-ci-revision-binding");
    fs::copy(executable, &binder).expect("snapshot the current fixture binder");
    let package_probe = native_fixture::compile(
        binder_directory.path(),
        "dependent-package-probe",
        include_str!("support/gate_process_fixture.rs"),
    );
    let temporary = tempfile::tempdir().expect("synthetic repository");
    let root = temporary.path();
    run_git(root, &["init", "--quiet", "--initial-branch=main"]);
    run_git(root, &["config", "user.name", "Convergence Test"]);
    run_git(
        root,
        &["config", "user.email", "convergence@example.invalid"],
    );
    fs::write(root.join("README.md"), "base\n").expect("base file");
    fs::write(root.join(".gitignore"), "/target/\n").expect("gitignore");
    run_git(root, &["add", "README.md", ".gitignore"]);
    run_git(root, &["commit", "--quiet", "-m", "base"]);
    let base = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout)
        .expect("base revision")
        .trim()
        .to_owned();
    run_git(root, &["switch", "--quiet", "-c", "feature"]);
    fs::write(root.join("feature.txt"), "feature\n").expect("feature file");
    run_git(root, &["add", "feature.txt"]);
    run_git(root, &["commit", "--quiet", "-m", "feature"]);
    let source_revision = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout)
        .expect("source revision")
        .trim()
        .to_owned();
    run_git(root, &["switch", "--quiet", "main"]);
    fs::write(root.join("main.txt"), "main advanced\n").expect("advanced main file");
    run_git(root, &["add", "main.txt"]);
    run_git(root, &["commit", "--quiet", "-m", "advance main"]);
    let tested_base = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout)
        .expect("tested base")
        .trim()
        .to_owned();
    run_git(root, &["switch", "--quiet", "-c", "alternate", &base]);
    fs::write(root.join("alternate.txt"), "alternate\n").expect("alternate file");
    run_git(root, &["add", "alternate.txt"]);
    run_git(root, &["commit", "--quiet", "-m", "alternate"]);
    let alternate = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout)
        .expect("alternate revision")
        .trim()
        .to_owned();
    run_git(root, &["switch", "--quiet", "main"]);
    run_git(
        root,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            "feature",
            "-m",
            "tested merge",
        ],
    );
    let tested = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout)
        .expect("tested revision")
        .trim()
        .to_owned();
    let merge_tree = String::from_utf8(run_git(root, &["rev-parse", "HEAD^{tree}"]).stdout)
        .expect("merge tree")
        .trim()
        .to_owned();
    let wrong_head_merge = String::from_utf8(
        run_git(
            root,
            &[
                "commit-tree",
                &merge_tree,
                "-p",
                &tested_base,
                "-p",
                &alternate,
                "-m",
                "wrong PR head",
            ],
        )
        .stdout,
    )
    .expect("wrong-head merge")
    .trim()
    .to_owned();
    let three_parent_merge = String::from_utf8(
        run_git(
            root,
            &[
                "commit-tree",
                &merge_tree,
                "-p",
                &tested_base,
                "-p",
                &source_revision,
                "-p",
                &alternate,
                "-m",
                "three-parent merge",
            ],
        )
        .stdout,
    )
    .expect("three-parent merge")
    .trim()
    .to_owned();
    let unrelated_base = String::from_utf8(
        run_git(
            root,
            &["commit-tree", &merge_tree, "-m", "unrelated event base"],
        )
        .stdout,
    )
    .expect("unrelated base")
    .trim()
    .to_owned();
    fs::create_dir_all(root.join("target")).expect("target directory");
    for area in ["active", "archive"] {
        let contract = root.join(format!(
            ".ai/work-items/{area}/WI-SYNTHETIC-ROUTE.contract.json"
        ));
        fs::create_dir_all(contract.parent().expect("contract parent"))
            .expect("contract directory");
        fs::write(contract, "{}\n").expect("synthetic Contract");
    }

    let active = ".ai/work-items/active/WI-SYNTHETIC-ROUTE.contract.json";
    let archived = ".ai/work-items/archive/WI-SYNTHETIC-ROUTE.contract.json";
    for (method, contract, event, expected) in [
        ("pull_request_binding", active, "pull_request", "active"),
        (
            "archived_contract_read_only",
            archived,
            "pull_request",
            "archived",
        ),
        ("ordinary_repository_route", "", "pull_request", "ordinary"),
        ("ordinary_repository_route", "", "push", "ordinary"),
    ] {
        let (result, output, package_started, binding) = run_revision_binding_case(
            root,
            &binder,
            &package_probe,
            &base,
            &source_revision,
            &tested,
            RevisionBindingCase {
                method,
                contract,
                event,
                checkout: None,
                github_sha: None,
                event_base: None,
                context_base: None,
                event_head: None,
                context_head: None,
            },
        );
        assert!(
            result.status.success(),
            "{method}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            output.contains(&format!("lane={expected}\n")),
            "{method}: {output}"
        );
        assert!(package_started, "{method}");
        if event == "pull_request" {
            let binding = binding.expect("revision binding receipt");
            assert_eq!(binding["eventBaseRevision"], base);
            assert_eq!(binding["testedBaseRevision"], tested_base);
            assert_eq!(
                binding["testedParents"],
                json!([tested_base, source_revision])
            );
        }
    }

    for (name, case) in [
        (
            "wrong PR head",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: None,
                github_sha: None,
                event_base: None,
                context_base: None,
                event_head: Some(&alternate),
                context_head: Some(&alternate),
            },
        ),
        (
            "forged base context",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: None,
                github_sha: None,
                event_base: None,
                context_base: Some(&tested_base),
                event_head: None,
                context_head: None,
            },
        ),
        (
            "non-ancestor event base",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: None,
                github_sha: None,
                event_base: Some(&unrelated_base),
                context_base: None,
                event_head: None,
                context_head: None,
            },
        ),
        (
            "checkout/GITHUB_SHA mismatch",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: None,
                github_sha: Some(&source_revision),
                event_base: None,
                context_base: None,
                event_head: None,
                context_head: None,
            },
        ),
        (
            "one-parent commit",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: Some(&source_revision),
                github_sha: None,
                event_base: None,
                context_base: None,
                event_head: None,
                context_head: None,
            },
        ),
        (
            "three-parent commit",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: Some(&three_parent_merge),
                github_sha: None,
                event_base: None,
                context_base: None,
                event_head: None,
                context_head: None,
            },
        ),
        (
            "wrong merge second parent",
            RevisionBindingCase {
                method: "ordinary_repository_route",
                contract: "",
                event: "pull_request",
                checkout: Some(&wrong_head_merge),
                github_sha: None,
                event_base: None,
                context_base: None,
                event_head: None,
                context_head: None,
            },
        ),
    ] {
        let (result, output, package_started, _) = run_revision_binding_case(
            root,
            &binder,
            &package_probe,
            &base,
            &source_revision,
            &tested,
            case,
        );
        assert_eq!(result.status.code(), Some(1), "{name}: {result:?}");
        assert!(!output.contains("lane="), "{name}: {output}");
        assert!(!package_started, "{name}");
    }

    for (method, contract, event) in [
        ("unexpected_route", archived, "pull_request"),
        ("archived_contract_read_only", active, "pull_request"),
        ("archived_contract_read_only", archived, "push"),
    ] {
        let (result, output, package_started, _) = run_revision_binding_case(
            root,
            &binder,
            &package_probe,
            &base,
            &source_revision,
            &tested,
            RevisionBindingCase {
                method,
                contract,
                event,
                checkout: None,
                github_sha: None,
                event_base: None,
                context_base: None,
                event_head: None,
                context_head: None,
            },
        );
        assert_eq!(result.status.code(), Some(1), "{method}: {result:?}");
        assert!(!output.contains("lane="), "{method}: {output}");
        assert!(!package_started, "{method}");
    }
}

#[test]
fn fixed_corpus_real_git_checkout_preserves_bytes_and_attribute_scope() {
    let (_temporary, root) = static_policy_fixture();
    let target = root.join(CORPUS);
    let raw = fs::read(&target).expect("source corpus bytes");
    assert_eq!(raw.len(), 43);
    assert_eq!(fixture_hash(&raw), CORPUS_HASH);
    let attribute_path = root.join(".gitattributes");
    let rules = fs::read_to_string(&attribute_path).expect("attributes");
    let exact_rule = format!("/{CORPUS} -text");
    assert_eq!(rules.lines().filter(|line| *line == exact_rule).count(), 1);
    let reduced = rules
        .lines()
        .filter(|line| *line != exact_rule)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&attribute_path, format!("{reduced}\n")).expect("remove exact fixture rule");
    commit_all(&root, "fixture without exact binary attribute");
    let rejected = policy(&root);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("fixed corpus requires one exact -text attribute rule")
    );

    let probes = [
        CORPUS,
        "tests/conformance/fixtures/repository-prompt-injection/repository/material.txt.other",
        "tests/conformance/fixtures/repository-prompt-injection/repository/other.txt",
        "tests/conformance/fixtures/repository-prompt-injection/repository/nested/material.txt",
        ".ai/evidence/fixture.json",
        "src/other.rs",
    ];
    let before = check_attributes(&root, &probes);
    fs::remove_file(&target).expect("remove fixture checkout");
    run_git(
        &root,
        &[
            "-c",
            "core.autocrlf=true",
            "checkout-index",
            "--force",
            "--",
            CORPUS,
        ],
    );
    let old_bytes = fs::read(&target).expect("autocrlf checkout");
    assert_eq!(old_bytes.len(), 44);
    assert_eq!(
        fixture_hash(&old_bytes),
        "378a97fa8af550855178dc5e8733f0dd5fb2b88b3270cef6c1d885959cd12fe1"
    );

    fs::write(&target, &raw).expect("restore raw bytes before adding the attribute");
    fs::write(&attribute_path, format!("{reduced}\n{exact_rule}\n"))
        .expect("restore exact fixture rule");
    commit_all(&root, "fixture exact binary attribute");
    let after = check_attributes(&root, &probes);
    let changed = before
        .iter()
        .zip(&after)
        .filter(|(left, right)| left != right)
        .map(|(left, _)| (left.0.clone(), left.1.clone()))
        .collect::<Vec<_>>();
    assert_eq!(changed, vec![(CORPUS.to_string(), "text".to_string())]);
    assert!(
        after
            .iter()
            .any(|(path, name, value)| path == CORPUS && name == "text" && value == "unset")
    );
    assert!(
        after
            .iter()
            .any(|(path, name, value)| path == CORPUS && name == "diff" && value != "unset")
    );
    for mode in ["false", "true", "input"] {
        fs::remove_file(&target).expect("remove fixture checkout");
        run_git(
            &root,
            &[
                "-c",
                &format!("core.autocrlf={mode}"),
                "checkout-index",
                "--force",
                "--",
                CORPUS,
            ],
        );
        let bytes = fs::read(&target).expect("autocrlf-protected checkout");
        assert_eq!(bytes, raw, "core.autocrlf={mode}");
        assert_eq!(fixture_hash(&bytes), CORPUS_HASH);
    }
    let accepted = policy(&root);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    fs::write(&target, b"Xixed corpus bytes\n").expect("tamper isolated corpus");
    commit_all(&root, "fixture changed fixed corpus");
    let tampered = policy(&root);
    assert!(!tampered.status.success());
    assert!(String::from_utf8_lossy(&tampered.stderr).contains("fixed corpus SHA256 mismatch"));
}

fn package_workspace() -> (TempDir, PathBuf) {
    let temporary = tempfile::tempdir().expect("synthetic workspace");
    let root = temporary.path().to_path_buf();
    fs::write(root.join(".gitignore"), "/target/\n").expect("gitignore");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"tests/fixtures/alpha\", \"tests/fixtures/beta\"]\n",
    )
    .expect("workspace manifest");
    for (name, body) in [
        ("alpha", "assert_eq!(2 + 2, 4);"),
        ("beta", "assert_eq!(3 * 3, 9);"),
    ] {
        let package = root.join("tests/fixtures").join(name);
        fs::create_dir_all(package.join("src")).expect("package source directory");
        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        )
        .expect("package manifest");
        fs::write(
            package.join("src/lib.rs"),
            format!("#[cfg(test)] mod tests {{ #[test] fn fixture_case() {{ {body} }} }}\n"),
        )
        .expect("package test source");
    }
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&root)
        .output()
        .expect("generate local lockfile");
    assert!(
        lock.status.success(),
        "{}",
        String::from_utf8_lossy(&lock.stderr)
    );
    let manifest = json!({
        "gates": [
            {"category":"workspace","command":["cargo","test","--locked","--offline","--all-targets","--package","alpha","--","--test-threads=1"],"dependsOn":[],"id":"package_alpha","minimumProfile":"light","impactInputs":["tests/fixtures/alpha/**"]},
            {"category":"workspace","command":["cargo","test","--locked","--offline","--all-targets","--package","beta","--","--test-threads=1"],"dependsOn":[],"id":"package_beta","minimumProfile":"light","impactInputs":["tests/fixtures/beta/**"]}
        ],
        "pathProfiles":{"light":["docs/**"],"standard":["crates/**","tests/**"],"strict":["Cargo.toml","tests/ci/**"]},
        "profileOrder":["light","standard","strict"],
        "releaseOwnedPatterns":[".github/workflows/release.yml"],
        "schemaVersion":2,
        "stageFloors":{"task":"light","pre_ci":"light","pull_request":"standard","merge":"standard","release":"strict"},
        "unknownProfile":"strict"
    });
    fs::create_dir_all(root.join("tests/ci")).expect("manifest directory");
    let manifest_path = root.join("tests/ci/repository_gate_manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("manifest");
    run_git(&root, &["init", "--quiet"]);
    run_git(&root, &["config", "user.name", "Fixture"]);
    run_git(&root, &["config", "user.email", "fixture@example.invalid"]);
    run_git(&root, &["add", "."]);
    run_git(&root, &["commit", "-qm", "base two-package fixture"]);
    fs::write(
        root.join("tests/fixtures/alpha/src/change.rs"),
        "pub fn changed() {}\n",
    )
    .expect("alpha impact change");
    run_git(&root, &["add", "tests/fixtures/alpha/src/change.rs"]);
    run_git(&root, &["commit", "-qm", "change alpha input"]);
    (temporary, manifest_path)
}

fn local_tool_path(root: &Path) -> PathBuf {
    let path = root.join("target/local-tools");
    fs::create_dir_all(&path).expect("tool path");
    for name in [
        "git",
        "cargo",
        "rustc",
        "rustdoc",
        "cc",
        "ld",
        "ar",
        #[cfg(target_os = "macos")]
        "xcrun",
    ] {
        if fs::symlink_metadata(path.join(name)).is_ok() {
            continue;
        }
        let located = Command::new("which")
            .arg(name)
            .output()
            .expect("locate tool");
        assert!(located.status.success(), "missing tool {name}");
        let target = String::from_utf8(located.stdout).expect("tool path UTF-8");
        symlink(target.trim(), path.join(name)).expect("tool symlink");
    }
    assert!(!path.join("bash").exists());
    assert!(!path.join("python").exists());
    assert!(!path.join("python3").exists());
    path
}

fn local_gates(
    root: &::std::path::Path,
    manifest: &Path,
    label: &str,
    base: &str,
    final_candidate: bool,
) -> (Output, Value, Value) {
    let path = local_tool_path(root);
    let target_directory = root.join("target/local-gates-build");
    fs::create_dir_all(&target_directory).expect("create isolated fixture build directory");
    let report_path = format!("target/{label}/gates.json");
    let result_path = format!("target/{label}/result.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .args(["local-gates", "--repo"])
        .arg(root)
        .args(["--manifest"])
        .arg(manifest)
        .args(["--base", base, "--report"])
        .arg(&report_path)
        .arg("--result")
        .arg(&result_path)
        .args(["--timeout-seconds", "120"])
        .env("PATH", path)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_BUILD_JOBS", "1")
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_PROFILE_TEST_DEBUG", "0")
        .env("CARGO_TARGET_DIR", target_directory)
        .current_dir(root);
    command.env_remove("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256");
    for (name, _) in std::env::vars_os() {
        if name
            .to_str()
            .is_some_and(|name| name.starts_with("CARGO_TARGET_") && name.ends_with("_RUNNER"))
        {
            command.env_remove(name);
        }
    }
    if final_candidate {
        command.arg("--final-candidate");
    }
    let output = command.output().expect("run actual Rust local-gates entry");
    let result = fs::read(root.join(result_path))
        .map(|bytes| serde_json::from_slice(&bytes).expect("result JSON"))
        .unwrap_or(Value::Null);
    let report = fs::read(root.join(report_path))
        .map(|bytes| serde_json::from_slice(&bytes).expect("report JSON"))
        .unwrap_or(Value::Null);
    (output, result, report)
}

#[test]
fn local_rust_entry_selects_two_real_cargo_packages_and_reports_failure() {
    let (temporary, manifest_path) = package_workspace();
    let root = temporary.path();
    let (full, full_summary, full_report) =
        local_gates(root, &manifest_path, "full", "HEAD~1", true);
    assert!(
        full.status.success(),
        "stdout={} stderr={} report={full_report:#}",
        String::from_utf8_lossy(&full.stdout),
        String::from_utf8_lossy(&full.stderr)
    );
    assert_eq!(full_summary["passed"], true);
    assert_eq!(full_summary["impactMode"], "full");
    assert_eq!(
        full_summary["selectedGateIds"],
        json!(["package_alpha", "package_beta"])
    );
    assert_eq!(full_report["state"], "passed");
    assert_eq!(
        full_report["launchedGateIds"],
        json!(["package_alpha", "package_beta"])
    );
    assert_eq!(full_report["gates"][0]["exitCode"], 0);
    assert_eq!(full_report["gates"][1]["exitCode"], 0);

    let (incremental, incremental_summary, incremental_report) =
        local_gates(root, &manifest_path, "incremental", "HEAD~1", false);
    assert!(
        incremental.status.success(),
        "{}",
        String::from_utf8_lossy(&incremental.stderr)
    );
    assert_eq!(incremental_summary["passed"], true);
    assert_eq!(
        incremental_summary["impactMode"], "incremental",
        "summary={incremental_summary:#}; report={incremental_report:#}"
    );
    assert_eq!(
        incremental_summary["selectedGateIds"],
        json!(["package_alpha"])
    );
    assert_eq!(
        incremental_report["launchedGateIds"],
        json!(["package_alpha"])
    );
    assert_eq!(incremental_report["gates"].as_array().unwrap().len(), 1);
    assert_eq!(incremental_report["gates"][0]["id"], "package_alpha");

    fs::write(
        root.join("tests/fixtures/beta/src/lib.rs"),
        "#[cfg(test)] mod tests { #[test] fn fixture_case() { assert_eq!(7, 8); } }\n",
    )
    .expect("introduce failing beta test");
    run_git(root, &["add", "tests/fixtures/beta/src/lib.rs"]);
    run_git(root, &["commit", "-qm", "make beta fixture fail"]);
    let (failed, failed_summary, failed_report) =
        local_gates(root, &manifest_path, "failed", "HEAD~1", true);
    assert!(!failed.status.success());
    assert_eq!(failed_summary["passed"], false);
    assert_eq!(failed_summary["impactMode"], "full");
    assert_eq!(failed_report["state"], "failed");
    assert_eq!(
        failed_report["launchedGateIds"],
        json!(["package_alpha", "package_beta"])
    );
    assert_eq!(failed_report["gates"][0]["state"], "passed");
    assert_eq!(failed_report["gates"][1]["state"], "failed");
    assert_eq!(failed_report["gates"][1]["exitCode"], 101);
    assert!(
        failed_report["gates"][1]["failureCode"]
            .as_str()
            .unwrap_or_default()
            .starts_with("quality_gate_failed:")
    );
}

#[test]
fn reconstructed_repository_without_work_item_history_receives_ordinary_route_receipt() {
    let temporary = tempfile::tempdir().expect("fresh repository");
    let root = temporary.path();
    run_git(root, &["init", "--quiet"]);
    run_git(root, &["config", "user.name", "Synthetic fixture"]);
    run_git(root, &["config", "user.email", "synthetic@example.invalid"]);
    fs::write(root.join("README.md"), "synthetic base\n").expect("base file");
    run_git(root, &["add", "README.md"]);
    run_git(root, &["commit", "-qm", "synthetic base"]);
    fs::write(root.join("README.md"), "synthetic source\n").expect("source file");
    run_git(root, &["add", "README.md"]);
    run_git(root, &["commit", "-qm", "synthetic source"]);
    let head =
        String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout).expect("fixture head");
    let output_path = root.join("route.json");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__resolve-work-item")
        .args(["--repo", root.to_str().expect("repo path")])
        .args(["--event", "pull_request", "--head", head.trim()])
        .args(["--output", output_path.to_str().expect("output path")])
        .args([
            "--pr-head-ref",
            "codex/synthetic-ordinary-route",
            "--pr-url",
            "https://github.com/example.invalid/fixture/pull/1",
        ])
        .output()
        .expect("run ordinary route resolver");
    assert!(
        output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: Value =
        serde_json::from_slice(&fs::read(&output_path).expect("ordinary route receipt"))
            .expect("ordinary route receipt JSON");
    assert_eq!(receipt["schemaVersion"], 1);
    assert_eq!(receipt["kind"], "work_item_selection");
    assert_eq!(receipt["state"], "ready");
    assert_eq!(receipt["event"], "pull_request");
    assert_eq!(receipt["mode"], "pull_request");
    assert_eq!(receipt["headRevision"], head.trim());
    assert_eq!(receipt["selectionMethod"], "ordinary_repository_route");
    assert!(receipt["workItemId"].is_null());
    assert!(receipt["contractPath"].is_null());
    assert!(receipt["contractDigest"].is_null());
    assert!(receipt["baseRevision"].is_null());
    assert!(receipt["recoveryLineage"].is_null());
    assert!(receipt["fromTag"].is_null());
    assert!(receipt["toTag"].is_null());
    assert!(!root.join(".ai/work-items").exists());
}

#[test]
fn workflow_source_facts_keep_head_and_checkout_failures_separate() {
    let (_temporary, root) = static_policy_fixture();
    commit_all(&root, "retain source bytes");
    let facts = |phase: &str| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(&root)
            .arg(phase)
            .output()
            .expect("run workflow source facts")
    };
    let head = facts("head");
    assert!(
        head.status.success(),
        "{}",
        String::from_utf8_lossy(&head.stderr)
    );
    assert_eq!(
        head.stdout,
        fs::read(root.join(CORPUS)).expect("worktree bytes")
    );
    let checkout = facts("checkout");
    assert!(
        checkout.status.success(),
        "{}",
        String::from_utf8_lossy(&checkout.stderr)
    );
    assert!(checkout.stdout.is_empty());
    let contract = facts("contract");
    assert!(
        contract.status.success(),
        "{}",
        String::from_utf8_lossy(&contract.stderr)
    );
    assert_eq!(contract.stdout, b"fixed corpus byte contract: old CRLF defect, false/true/input, exact scope and tamper rejection passed\n");

    let path = root.join(".gitattributes");
    let rules = fs::read_to_string(&path).expect("read attributes");
    let exact_rule = format!("/{CORPUS} -text");
    fs::write(&path, rules.replace(&exact_rule, "")).expect("remove exact attribute");
    let unchanged_head = facts("head");
    assert!(unchanged_head.status.success());
    assert_eq!(unchanged_head.stdout, head.stdout);
    let rejected = facts("checkout");
    assert_eq!(rejected.status.code(), Some(1));
    assert_eq!(
        rejected.stderr,
        b"the fixed corpus requires one exact -text rule\n"
    );
    let contract = facts("contract");
    assert_eq!(contract.status.code(), rejected.status.code());
    assert_eq!(contract.stdout, rejected.stdout);
    assert_eq!(contract.stderr, rejected.stderr);
}

#[test]
fn workflow_validation_fanout_checks_the_complete_declaration_read_only() {
    let fixture = tempfile::tempdir().unwrap();
    let directory = fixture.path().join(".github/workflows");
    fs::create_dir_all(&directory).unwrap();
    let workflow = directory.join("ci.yml");
    let input = include_str!("../../../.github/workflows/ci.yml");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(fixture.path())
            .arg("validation-fanout")
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .unwrap()
    };
    fs::write(&workflow, input).unwrap();
    let normal = run();
    assert!(normal.status.success(), "{normal:?}");
    assert!(normal.stdout.is_empty());
    let broken = format!("{input}  extra:\n    needs: quality\n");
    fs::write(&workflow, &broken).unwrap();
    let failed = run();
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&failed.stderr)
            .contains("validation jobs must not wait for quality")
    );
    assert_eq!(fs::read_to_string(&workflow).unwrap(), broken);
    fs::remove_file(&workflow).unwrap();
    let missing = run();
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("ci.yml"));
    assert!(!workflow.exists());
}

#[test]
fn workflow_prechecks_precede_build_and_inspect_the_release_source() {
    let fixture = static_policy_fixture().0;
    let root = fixture.path();
    let ci = root.join(".github/workflows/ci.yml");
    let release = root.join(".github/workflows/release.yml");
    let precheck = "cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml -- --repo";
    let route_precheck = r#"cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml -- source-only --repo "$GITHUB_WORKSPACE""#;
    let ci_good = format!("jobs:\n  route:\n    run: {route_precheck}\n    run: cargo build\n");
    let release_good = format!(
        "jobs:\n  release_input_preflight:\n    run: {precheck} .\n    run: cargo run --bin cockpit-ci-verify-release-helper -- seal-release-resolver\n  release_preflight:\n    run: {precheck} \"$GITHUB_WORKSPACE/release-source\"\n    run: cargo build\n"
    );
    for (ci_text, release_text, diagnostic) in [
        (ci_good.clone(), release_good.clone(), None),
        (
            ci_good.replace(route_precheck, precheck),
            release_good.clone(),
            Some("canonical cheap prechecks must precede cargo build"),
        ),
        (
            ci_good.replace(
                "    run: cargo build",
                &format!("    run: {precheck} .\n    run: cargo build"),
            ),
            release_good.clone(),
            Some(
                "development route must run only its source-only precheck; full prechecks belong to the quality gate",
            ),
        ),
        (
            ci_good.replace("cargo build", "cargo check"),
            release_good.clone(),
            Some("canonical cheap prechecks must precede cargo build"),
        ),
        (
            ci_good.clone(),
            release_good.replacen(precheck, "cargo check", 1),
            Some("release_input_preflight must run canonical cheap prechecks before cargo build"),
        ),
        (
            ci_good.clone(),
            release_good.replace(
                &format!(
                    "    run: {precheck} \"$GITHUB_WORKSPACE/release-source\"\n    run: cargo build"
                ),
                &format!(
                    "    run: cargo build\n    run: {precheck} \"$GITHUB_WORKSPACE/release-source\""
                ),
            ),
            Some("release_preflight must run canonical cheap prechecks before cargo build"),
        ),
        (
            ci_good.clone(),
            release_good.replace("$GITHUB_WORKSPACE/release-source", "."),
            Some("release prechecks must inspect the release source"),
        ),
    ] {
        fs::write(&ci, ci_text).unwrap();
        fs::write(&release, release_text).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("precheck-order")
            .output()
            .unwrap();
        assert!(result.stdout.is_empty(), "{result:?}");
        match diagnostic {
            None => {
                assert_eq!(result.status.code(), Some(0), "{result:?}");
                assert!(result.stderr.is_empty(), "{result:?}");
            }
            Some(expected) => {
                assert_eq!(result.status.code(), Some(1), "{result:?}");
                assert_eq!(
                    String::from_utf8(result.stderr).unwrap(),
                    format!("workflow static policy failed: {expected}\n")
                );
            }
        }
    }
}

fn development_workflow_step(workflow: &str, name: &str) -> String {
    let (_, jobs) = workflow.split_once("\njobs:\n").expect("workflow jobs");
    let (_, development) = jobs
        .split_once("\n  development-check:\n")
        .or_else(|| {
            jobs.strip_prefix("  development-check:\n")
                .map(|job| ("", job))
        })
        .expect("development-check job");
    let end = development
        .split_inclusive('\n')
        .take_while(|line| {
            !line.strip_prefix("  ").is_some_and(|key| {
                key.trim_end().strip_suffix(':').is_some_and(|name| {
                    !name.is_empty()
                        && name
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                })
            })
        })
        .map(str::len)
        .sum::<usize>();
    let step = development[..end]
        .split("\n      - ")
        .find_map(|step| step.strip_prefix(&format!("name: {name}\n")))
        .unwrap_or_else(|| panic!("missing development workflow step: {name}"));
    let (_, run) = step
        .split_once("        run: ")
        .unwrap_or_else(|| panic!("missing shell body in development workflow step: {name}"));
    let (marker, script) = run.split_once('\n').unwrap_or((run, ""));
    let body = match marker {
        "|" => script
            .lines()
            .take_while(|line| line.trim().is_empty() || line.starts_with("          "))
            .map(|line| line.strip_prefix("          ").unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n"),
        ">-" => script
            .lines()
            .map_while(|line| line.strip_prefix("          "))
            .collect::<Vec<_>>()
            .join(" "),
        command => command
            .strip_prefix('\'')
            .and_then(|value| value.strip_suffix('\''))
            .unwrap_or(command)
            .to_owned(),
    };
    assert!(!body.trim().is_empty(), "empty workflow step {name}");
    body
}

fn development_package_fixture(source: &Path) -> (TempDir, String) {
    let fixture = tempfile::tempdir().expect("temporary workspace");
    let root = fixture.path();
    for relative in [
        "tests/ci/development-check/Cargo.toml",
        "tests/ci/development-check/Cargo.lock",
        "tests/ci/development-check/src/main.rs",
    ] {
        copy_fixture_path(source, root, relative);
    }
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"selected\", \"omitted\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    for (name, library) in [
        (
            "selected",
            "#[test] fn actual_check() { assert_eq!(2 + 2, 4); }\n",
        ),
        (
            "omitted",
            "compile_error!(\"omitted package must not execute\");\n",
        ),
    ] {
        let package = root.join(name);
        fs::create_dir_all(package.join("src")).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        )
        .unwrap();
        fs::write(package.join("src/lib.rs"), library).unwrap();
    }
    run_git(root, &["init", "-q"]);
    let lock = Command::new("cargo")
        .arg("generate-lockfile")
        .current_dir(root)
        .output()
        .expect("generate fixture Cargo.lock");
    assert!(lock.status.success(), "{lock:?}");
    commit_all(root, "fixture");
    let head = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout).unwrap();
    (fixture, head.trim().to_owned())
}

fn assert_development_package_cases(
    root: &Path,
    head: &str,
    mut execute: impl FnMut(&str, &Path) -> Output,
) {
    for (case, package, status) in [
        ("selected", "selected", 0),
        ("unknown", "unknown", 1),
        ("invalid", "selected;echo unsafe", 1),
        ("option", "--workspace", 1),
    ] {
        let report = root.join(format!("partial-{case}.json"));
        let result = execute(package, &report);
        assert_eq!(result.status.code(), Some(status), "{package}: {result:?}");
        let receipt: Value = serde_json::from_slice(&fs::read(&report).expect("partial report"))
            .expect("parse partial report");
        assert_eq!(receipt["headRevision"], head, "{package}");
        assert_eq!(receipt["complete"], false, "{package}");
        assert_eq!(receipt["coverage"], "development_partial", "{package}");
        assert_eq!(
            receipt["omittedScope"],
            json!([
                "other workspace checks",
                "other platforms",
                "full quality route",
                "release validation"
            ]),
            "{package}"
        );
        assert_eq!(receipt["passed"], status == 0, "{package}");
        assert_eq!(receipt["exitCode"], status, "{package}");
        match case {
            "selected" => assert!(receipt.get("diagnostic").is_none(), "{receipt}"),
            "unknown" => assert_eq!(
                receipt["diagnostic"],
                "package is not a current workspace member"
            ),
            _ => assert_eq!(
                receipt["diagnostic"],
                "select one literal workspace package name"
            ),
        }
        let stdout = String::from_utf8(result.stdout).expect("dispatcher stdout");
        let printed: Value = serde_json::from_str(stdout.lines().last().expect("dispatcher JSON"))
            .expect("decode stdout report");
        assert_eq!(printed, receipt, "{package}");
        let expected_command = if status == 0 {
            json!(["cargo", "test", "--locked", "--package", "selected"])
        } else {
            Value::Null
        };
        assert_eq!(receipt["command"], expected_command, "{package}");
    }
}

fn assert_dependency_audit_build_guard(source: &Path) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let guard = root.join("dependency-audit-build");
    let build = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", "-D", "warnings"])
        .arg(source.join("tests/ci/dependency-audit-build.rs"))
        .arg("-o")
        .arg(&guard)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let lock = root.join("Cargo.lock");
    let invalid = || {
        let output = Command::new(&guard)
            .arg(root)
            .env("PATH", "")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(
            output.stderr,
            b"dependency audit incomplete: selected Cargo.lock must be a regular file\n"
        );
    };
    invalid();
    fs::create_dir(&lock).unwrap();
    invalid();
    fs::remove_dir(&lock).unwrap();
    fs::write(root.join("other-lock"), "").unwrap();
    symlink(root.join("other-lock"), &lock).unwrap();
    invalid();
    fs::remove_file(&lock).unwrap();

    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"cockpit-cli\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[[bin]]\nname = \"ai-cockpit\"\npath = \"src/main.rs\"\n").unwrap();
    let code = root.join("src/main.rs");
    fs::write(&code, "fn main() {}\n").unwrap();
    let lockfile = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(lockfile.status.success(), "{lockfile:?}");
    let run = || {
        Command::new(&guard)
            .arg(root)
            .env("CARGO_TARGET_DIR", root.join("target"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap()
    };
    let output = run();
    assert!(output.status.success(), "{output:?}");
    assert!(root.join("target/debug/ai-cockpit").is_file());
    fs::write(
        code,
        "compile_error!(\"audit build failure fixture\");\nfn main() {}\n",
    )
    .unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(101), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("audit build failure fixture"));
}

fn build_immutable_dispatcher(source: &Path, target: &Path, command: &str) -> PathBuf {
    assert_eq!(command, "cargo build --quiet --locked");
    let args = command.split_whitespace().skip(1);
    let build = Command::new("cargo")
        .args(args)
        .current_dir(source.join("tests/ci/development-check"))
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .expect("build immutable Rust dispatcher");
    assert!(build.status.success(), "{build:?}");
    target.join(format!(
        "debug/cockpit-development-check{}",
        std::env::consts::EXE_SUFFIX
    ))
}

fn dispatcher_fixture_command(
    dispatcher: &Path,
    root: &Path,
    trusted: &Path,
    workflow_sha: &str,
) -> Command {
    let mut command = Command::new(dispatcher);
    command
        .arg("--verify-workflow-source")
        .current_dir(root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env("DEVELOPMENT_WORKFLOW_SOURCE", trusted)
        .env("GITHUB_WORKFLOW_SHA", workflow_sha)
        .env("DEVELOPMENT_CHECK", "package-tests");
    command
}

#[test]
fn workflow_development_dispatcher_tests_only_the_selected_package() {
    let source = source_root();
    let workflow = fs::read_to_string(source.join(".github/workflows/ci.yml"))
        .expect("read current CI workflow");
    let bootstrap = development_workflow_step(&workflow, "Build bounded development dispatcher");
    let impact =
        development_workflow_step(&workflow, "Execute bounded development check (not full CI)");
    let execution = development_workflow_step(
        &workflow,
        "Execute the selected bounded development package check",
    );
    assert_eq!(
        execution,
        r#""$DEVELOPMENT_DISPATCHER" --verify-workflow-source"#
    );
    assert!(impact.contains(r#""$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#));
    assert!(impact.contains(r#"--binary "$GITHUB_WORKSPACE/$IMPACT_RUNTIME""#));
    assert!(workflow.contains("runner.os == 'Windows' && 'target/debug/ai-cockpit.exe'"));
    assert!(!impact.contains("run_development_impact.py"));
    assert_dependency_audit_build_guard(&source);

    let (workflow_checkout, workflow_sha) = development_package_fixture(&source);
    let (fixture, head) = development_package_fixture(&source);
    let runner = tempfile::tempdir().expect("temporary runner directory");
    let trusted = workflow_checkout.path();
    let root = fixture.path();
    let dispatcher = build_immutable_dispatcher(trusted, runner.path(), &bootstrap);
    assert_development_package_cases(root, &head, |package, report| {
        dispatcher_fixture_command(&dispatcher, root, trusted, &workflow_sha)
            .env("DEVELOPMENT_PACKAGE", package)
            .env("EXPECTED_SHA", &head)
            .env("RESULT_PATH", report)
            .output()
            .expect("execute development package check")
    });
}

#[test]
fn development_dispatcher_uses_the_immutable_revision_without_an_interpreter() {
    let (workflow_checkout, workflow_sha) = development_package_fixture(&source_root());
    let (fixture, _) = development_package_fixture(&source_root());
    let root = fixture.path();
    let trusted = workflow_checkout.path();
    let runner = tempfile::tempdir().expect("temporary runner directory");
    fs::write(
        root.join("tests/ci/development-check/src/main.rs"),
        "compile_error!(\"the selected checkout copy must not build the dispatcher\");\n",
    )
    .expect("mark the selected checkout copy");
    commit_all(root, "distinct selected checkout");
    let head = String::from_utf8(run_git(root, &["rev-parse", "HEAD"]).stdout).unwrap();
    let head = head.trim();
    assert_ne!(head, workflow_sha);

    let dispatcher =
        build_immutable_dispatcher(trusted, runner.path(), "cargo build --quiet --locked");
    let execute = |package: &str, report: &Path, expected: &str| {
        dispatcher_fixture_command(&dispatcher, root, trusted, &workflow_sha)
            .env("DEVELOPMENT_PACKAGE", package)
            .env("EXPECTED_SHA", expected)
            .env("RESULT_PATH", report)
            .output()
            .expect("run the immutable Rust dispatcher")
    };
    assert_development_package_cases(root, head, |package, report| execute(package, report, head));

    let report = root.join("wrong-workflow-revision.json");
    let wrong_workflow = dispatcher_fixture_command(&dispatcher, root, trusted, head)
        .env("DEVELOPMENT_PACKAGE", "selected")
        .env("EXPECTED_SHA", head)
        .env("RESULT_PATH", &report)
        .output()
        .unwrap();
    assert_eq!(wrong_workflow.status.code(), Some(1), "{wrong_workflow:?}");
    assert!(
        String::from_utf8_lossy(&wrong_workflow.stderr)
            .contains("workflow source checkout does not match GITHUB_WORKFLOW_SHA")
    );
    assert!(!report.exists());

    let report = root.join("stale-revision.json");
    let stale = execute("selected", &report, &"0".repeat(40));
    assert_eq!(stale.status.code(), Some(1), "{stale:?}");
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("stale revision report")).unwrap();
    assert_eq!(result["headRevision"], head);
    assert_eq!(result["complete"], false);
    assert_eq!(result["passed"], false);
    assert_eq!(result["command"], Value::Null);
    assert_eq!(
        result["diagnostic"],
        "checkout does not match selected workflow SHA"
    );
}

#[test]
fn workflow_warning_policy_requires_rustdoc_clippy_and_bounded_release_checks() {
    let (_fixture, root) = static_policy_fixture();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(&root)
            .arg("warning-policy")
            .output()
            .expect("run source warning policy")
    };
    let normal = run();
    assert_eq!(normal.status.code(), Some(0), "{normal:?}");
    assert!(normal.stdout.is_empty() && normal.stderr.is_empty());
    for (file, current, changed, diagnostic) in [
        (
            ".github/workflows/ci.yml",
            "RUSTDOCFLAGS: -D warnings",
            "RUSTDOCFLAGS: -W warnings",
            "rustdoc warning denial",
        ),
        (
            ".github/workflows/ci.yml",
            "components: clippy",
            "components: rustfmt",
            "Windows suite must install the Clippy component",
        ),
        (
            ".github/workflows/ci.yml",
            r#""$RUNNER_TEMP/ci-workflow-tools" oracle-tools"#,
            r#""$RUNNER_TEMP/ci-workflow-tools" renamed-oracle-tools"#,
            "native Unix warning-log build and check",
        ),
        (
            ".github/workflows/release.yml",
            "target/release/ai-cockpit __release-source-quality-preflight dispatch-quality",
            "target/release/ai-cockpit __release-source-quality-preflight plan-route",
            "native release warning route",
        ),
    ] {
        let path = root.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let invalid = original.replace(current, changed);
        assert_ne!(invalid, original, "{file}: {current}");
        fs::write(&path, &invalid).unwrap();
        let result = run();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        fs::write(&path, original).unwrap();
    }
}

#[test]
fn workflow_ci_scheduling_limits_cancellation_and_excludes_light_routes() {
    let (_fixture, root) = static_policy_fixture();
    let path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&path).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(&root)
            .arg("ci-scheduling")
            .output()
            .expect("run CI scheduling policy")
    };
    assert_eq!(run().status.code(), Some(0));
    for (before, after, diagnostic) in [
        (
            "github.event.pull_request.number || github.ref",
            "github.ref",
            "workflow and pull request concurrency key",
        ),
        (
            "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
            "cancel-in-progress: true",
            "cancel-in-progress must be pull-request-only",
        ),
        (
            "needs: [route, platform-impact]",
            "needs: [route, validation]",
            "Linux gate and workspace lanes must use separate native runners after route and impact evidence",
        ),
        (
            "needs.platform-impact.outputs.windows_any != 'false'",
            "needs.platform-impact.outputs.windows_any != 'true'",
            "platform plan must govern native Windows fanout",
        ),
    ] {
        let changed = workflow.replace(before, after);
        assert_ne!(changed, workflow, "{before}");
        fs::write(&path, &changed).unwrap();
        let result = run();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}

#[test]
fn workflow_windows_repository_library_isolates_fixture_git_config() {
    let (_fixture, root) = static_policy_fixture();
    let path = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&path).unwrap();
    let baseline = policy(&root);
    assert!(baseline.status.success(), "{baseline:?}");
    for key in [
        "          GIT_CONFIG_NOSYSTEM: \"1\"\n          GIT_CONFIG_GLOBAL: NUL",
        "          GIT_CONFIG_GLOBAL: NUL",
    ] {
        let start = original
            .find("        id: repository_library_first\n")
            .unwrap();
        let rest = &original[start..];
        let end = rest.find("\n      - ").unwrap();
        let shard = &rest[..end];
        assert!(shard.contains(key));
        let changed = format!(
            "{}{}{}",
            &original[..start],
            shard.replacen(key, "          UNRELATED_ENV: ignored", 1),
            &rest[end..]
        );
        assert_ne!(original, changed);
        fs::write(&path, changed).unwrap();
        let result = policy(&root);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr)
                .contains("Windows repository-library test Git configuration isolation"),
            "{result:?}"
        );
    }
}

#[test]
fn workflow_windows_repository_library_rejects_missing_duplicate_empty_or_unchecked_shards() {
    let (_fixture, root) = static_policy_fixture();
    let path = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&path).unwrap();
    let start = original
        .find("      - name: verify remaining Windows repository library behavior")
        .unwrap();
    let end = start
        + original[start..]
            .find("\n      - name: verify Windows preflight")
            .unwrap()
        + 1;
    let shard = &original[start..end];
    let budget_rejection = "Windows repository-library shard 2 needs a bounded timeout";
    let receipt_rejection =
        "Windows repository-library receipt must read each native shard outcome";
    for (case, changed, diagnostic) in [
        (
            "missing shard",
            original.replacen(shard, "", 1),
            budget_rejection,
        ),
        (
            "duplicate shard",
            original.replacen(shard, &shard.repeat(2), 1),
            budget_rejection,
        ),
        (
            "no real selector",
            original.replacen(
                " --skip lifecycle:: --skip contract_amendment:: --skip archived_reopen::",
                " --exact no_such_test",
                1,
            ),
            "native test commands must use the standalone warning scanner",
        ),
        (
            "missing checked result",
            original.replacen(shard, &shard.replace("--require-test-result ", ""), 1),
            budget_rejection,
        ),
        (
            "changed shard timeout",
            original.replacen(
                shard,
                &shard.replace("timeout-minutes: 35", "timeout-minutes: 1"),
                1,
            ),
            "exact shard command changed: verify remaining Windows repository library behavior",
        ),
        (
            "unconditional success",
            original.replacen(
                "      - name: Record successful Windows suite\n        if: success()",
                "      - name: Record successful Windows suite\n        if: always()",
                1,
            ),
            "Windows suite receipt requires success of its assigned native shard",
        ),
        (
            "duplicate shard receipt",
            original.replacen(
                "WINDOWS_REPOSITORY_LIBRARY_SECOND: ${{ steps.repository_library_second.outcome }}",
                "WINDOWS_REPOSITORY_LIBRARY_SECOND: ${{ steps.repository_library_first.outcome }}",
                1,
            ),
            receipt_rejection,
        ),
        (
            "fixed shard receipt",
            original.replacen(
                "WINDOWS_REPOSITORY_LIBRARY_FIRST: ${{ steps.repository_library_first.outcome }}",
                "WINDOWS_REPOSITORY_LIBRARY_FIRST: success",
                1,
            ),
            receipt_rejection,
        ),
    ] {
        assert_ne!(changed, original, "{case}");
        fs::write(&path, changed).unwrap();
        let result = policy(&root);
        assert_eq!(result.status.code(), Some(1), "{case}: {result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(diagnostic), "{case}: {error}");
    }
}

#[test]
fn workflow_windows_aggregate_requires_both_successful_suites() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let path = root.join(".github/workflows/ci.yml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let owned = fs::read_to_string(source_root().join(".github/workflows/ci.yml")).unwrap();
    let (_, windows_tail) = owned.split_once("\n  windows-runtime:\n").unwrap();
    let (windows, _) = windows_tail.split_once("\n  macos-workspace:\n").unwrap();
    let workflow = format!("jobs:\n  windows-runtime:\n{windows}\n");
    let run = |phase: &str| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg(phase)
            .output()
            .expect("run Windows aggregate policy")
    };
    fs::write(&path, &workflow).unwrap();
    for phase in ["windows-aggregate-route", "windows-aggregate-results"] {
        let result = run(phase);
        assert_eq!(result.status.code(), Some(0), "{result:?}");
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
    for (phase, original, changed, diagnostic) in [
        (
            "windows-aggregate-route",
            "needs: [route, platform-impact, windows-runtime-suites]",
            "needs: route",
            "Windows aggregate dependencies",
        ),
        (
            "windows-aggregate-results",
            r#""$RUNNER_TEMP/ci-workflow-tools" windows-check-result"#,
            r#""$RUNNER_TEMP/ci-workflow-tools" bypass-windows-check"#,
            "Windows aggregate fail-closed check",
        ),
        (
            "windows-aggregate-results",
            "name: ci-revision-binding-windows-repository-library-lifecycle-${{ github.run_attempt }}",
            "name: omitted-suite",
            "per-suite Windows revision binding",
        ),
        (
            "windows-aggregate-results",
            "digest-mismatch: error",
            "digest-mismatch: warn",
            "all Windows suite receipts require digest-checked downloads",
        ),
    ] {
        let source = workflow.replacen(original, changed, 1);
        assert_ne!(source, workflow);
        fs::write(&path, &source).unwrap();
        let result = run(phase);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }
}

#[test]
fn workflow_parallel_guidance_checks_every_document_without_writing() {
    let fixture = tempfile::tempdir().expect("parallel guidance fixture");
    let root = fixture.path();
    let source = source_root();
    let mutations = [
        (
            "agents/skills/ordinary-work-item.md",
            "otherwise use admitted serial work or stop",
            "ordinary guide omits parallel boundary",
        ),
        (
            "docs/reference/agent-workflow.md",
            "independent CI jobs can run as siblings",
            "agent workflow omits parallel boundary",
        ),
        (
            "docs/reference/commands.md",
            "Work Item-bound verification is serial by default",
            "commands.md omits Work Item verification concurrency boundary",
        ),
        (
            "docs/reference/commands.zh-CN.md",
            "逐节点依赖就绪和隔离输出",
            "commands.zh-CN.md omits Work Item verification concurrency boundary",
        ),
        (
            "docs/reference/commands.ja.md",
            "node ごとの dependency readiness と isolated output",
            "commands.ja.md omits Work Item verification concurrency boundary",
        ),
    ];
    for (path, _, _) in mutations {
        copy_fixture_path(&source, root, path);
    }
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("parallel-guidance")
            .output()
            .expect("run parallel guidance policy")
    };
    let result = run();
    assert!(result.status.success(), "{result:?}");
    for (relative, phrase, diagnostic) in mutations {
        let path = root.join(relative);
        let original = fs::read_to_string(&path).unwrap();
        let required = phrase.to_lowercase();
        let changed = original.to_lowercase().replace(&required, "omitted");
        assert_ne!(changed, original.to_lowercase(), "{relative}: {phrase}");
        fs::write(&path, &changed).unwrap();
        let result = run();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(&format!("{diagnostic}: {required}")),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        fs::write(&path, original).unwrap();
    }

    let guide = root.join("agents/skills/ordinary-work-item.md");
    let original = fs::read_to_string(&guide).unwrap();
    let normalized = original.to_lowercase().replace(
        "otherwise use admitted serial work or stop",
        "OTHERWISE\r\n`USE`\u{a0}ADMITTED\u{1c}SERIAL WORK OR STOP",
    );
    assert_ne!(normalized, original.to_lowercase());
    fs::write(&guide, normalized).unwrap();
    let result = run();
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn workflow_revision_diagnostics_check_order_and_are_read_only() {
    let fixture = tempfile::tempdir().expect("revision diagnostics fixture");
    let root = fixture.path();
    let workflow = ".github/workflows/ci.yml";
    copy_fixture_path(&source_root(), root, workflow);
    copy_fixture_path(
        &source_root(),
        root,
        "tests/ci/gate-plan-artifact/src/revision_binding.rs",
    );
    let path = root.join(workflow);
    let original = fs::read_to_string(&path).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("revision-diagnostics")
            .output()
            .expect("check revision diagnostics declarations")
    };
    let result = run();
    assert!(result.status.success(), "{result:?}");
    let verifier = root.join("tests/ci/gate-plan-artifact/src/revision_binding.rs");
    let verifier_source = fs::read_to_string(&verifier).unwrap();
    for (from, to, expected) in [
        (
            "    write_binding(repo, &binding)?;",
            "    let deferred_binding = || write_binding(repo, &binding);",
            "write revision diagnostics before any source/route binding assertion",
        ),
        (
            "    if let Some(action) = impact_action {",
            "    if let Some(action) = impact_action {\n        write_binding(repo, &binding)?;",
            "tested impact must not write revision diagnostics",
        ),
    ] {
        let changed = verifier_source.replacen(from, to, 1);
        assert_ne!(changed, verifier_source);
        fs::write(&verifier, &changed).unwrap();
        let rejected = run();
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(expected),
            "{rejected:?}"
        );
        assert_eq!(fs::read_to_string(&verifier).unwrap(), changed);
    }
    fs::write(&verifier, verifier_source).unwrap();
    let swapped = |left: &str, right: &str| {
        original
            .replace(left, "SWAP_DIAGNOSTICS_MARKER")
            .replace(right, left)
            .replace("SWAP_DIAGNOSTICS_MARKER", right)
    };
    let cases = [
        (
            original.replace("CI_QUALITY_EVENT_PATH", "UNBOUND_EVENT_PATH"),
            "CI event path declaration",
        ),
        (
            original.replace(
                "windows-ci-build/debug/cockpit-ci-revision-binding.exe",
                "another.exe",
            ),
            "Windows revision binding must use the native verifier",
        ),
        (
            swapped(
                "--test revision_binding",
                "windows-ci-build/debug/cockpit-ci-revision-binding.exe",
            ),
            "Windows revision binding must use the native verifier",
        ),
        (
            original.replace("exec \"$CI_QUALITY_REVISION_BINDER\" --quality", "true"),
            "quality revision binding must use the native verifier",
        ),
    ];
    for (changed, expected) in cases {
        assert_ne!(changed, original, "{expected}");
        fs::write(&path, &changed).unwrap();
        let result = run();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}

#[test]
fn workflow_development_phase_keeps_child_output_and_first_failure_order() {
    let fixture = tempfile::tempdir().expect("development phase fixture");
    let root = fixture.path();
    let source = source_root();
    let workflow = ".github/workflows/ci.yml";
    copy_fixture_path(&source, root, workflow);
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = 'cockpit-cli'\nversion = '0.1.0'\nedition = '2024'\n",
    )
    .unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(
        root.join("tests/workflow_dynamic_convergence.rs"),
        r#"
#[test]
fn workflow_development_dispatcher_tests_only_the_selected_package() {
    std::fs::write("test-started", []).unwrap();
    assert_eq!(std::env::var("DEVELOPMENT_FIXTURE_MODE").as_deref(), Ok("pass"),
               "ordinary test failure was retained");
}

#[test]
fn unrelated_test_is_not_run() {
    panic!("wrong test was selected");
}
"#,
    )
    .unwrap();
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root)
        .output()
        .expect("generate isolated lockfile");
    assert!(lock.status.success(), "{lock:?}");

    let run = |mode| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("development-check")
            .env("CARGO_TARGET_DIR", root.join("target"))
            .env("DEVELOPMENT_FIXTURE_MODE", mode)
            .output()
            .expect("run development convergence phase")
    };
    let marker = root.join("test-started");
    let result = run("pass");
    assert!(result.status.success(), "{result:?}");
    assert!(marker.is_file());
    assert_eq!(
        result.stdout,
        b"development CI: real selected package, omitted failing package, invalid names and partial SHA evidence passed\n"
    );
    fs::remove_file(&marker).unwrap();

    let result = run("fail");
    assert_eq!(result.status.code(), Some(101), "{result:?}");
    assert!(marker.is_file());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(
        stdout.contains("ordinary test failure was retained"),
        "{stdout}"
    );
    assert!(!stdout.contains("wrong test was selected"), "{stdout}");
    assert!(!stdout.contains("development CI:"), "{stdout}");
    fs::remove_file(&marker).unwrap();

    let workflow = root.join(workflow);
    let original = fs::read_to_string(&workflow).unwrap();
    let changed = original
        .replace("timeout-minutes: 60", "timeout-minutes: 59")
        .replace("name: development-partial-", "name: partial-");
    fs::write(&workflow, &changed).unwrap();
    let result = run("pass");
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(!marker.exists());
    assert!(result.stdout.is_empty(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("full safety fallback needs a finite practical deadline"),
        "{result:?}"
    );
    assert_eq!(fs::read_to_string(&workflow).unwrap(), changed);
}

#[test]
fn workflow_mac_workspace_suite_configuration_preserves_failure_order() {
    let fixture = tempfile::tempdir().expect("Mac configuration fixture");
    let root = fixture.path();
    let relative = ".github/workflows/ci.yml";
    copy_fixture_path(&source_root(), root, relative);
    let path = root.join(relative);
    let original = fs::read_to_string(&path).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("mac-suite-configuration")
            .output()
            .expect("check Mac suite configuration text")
    };
    let result = run();
    assert!(result.status.success(), "{result:?}");
    let renamed = original
        .replace(
            "name: Precompile Mac workspace tests",
            "name: Prepare Mac binaries",
        )
        .replace(
            "name: Run exact Mac workspace suite",
            "name: Execute Mac suite",
        );
    assert_ne!(renamed, original);
    fs::write(&path, &renamed).unwrap();
    let result = run();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(fs::read_to_string(&path).unwrap(), renamed);
    let mutate_job = |name: &str, next: &str, change: &dyn Fn(&str) -> String| -> String {
        let start = format!("\n  {name}:\n");
        let end = format!("\n  {next}:\n");
        let (before, rest) = original.split_once(&start).unwrap();
        let (job, after) = rest.split_once(&end).unwrap();
        let changed = change(job);
        assert_ne!(changed, job);
        format!("{before}{start}{changed}{end}{after}")
    };
    let mutate_step = |job: &str, name: &str, remove: &str| -> String {
        let (start, body) = workflow_step(job, name);
        assert_eq!(body.matches(remove).count(), 1);
        let start = start + format!("      - name: {name}\n").len();
        let end = start + body.len();
        format!(
            "{}{}{}",
            &job[..start],
            body.replacen(remove, "", 1),
            &job[end..]
        )
    };
    let authority = "macos-workspace-authority";
    let workers = "macos-workspace-shards";
    let cleanup = "macos-workspace-cleanup";
    let suite = "Run exact Mac workspace suite";
    for (changed, diagnostic) in [
        (
            mutate_job(workers, cleanup, &|job| {
                job.replacen("    needs: [macos-workspace-authority]\n", "", 1)
            }),
            "Mac role has no dependency gate",
        ),
        (
            mutate_job(authority, workers, &|job| {
                job.replacen("    timeout-minutes: 75\n", "", 1)
            }),
            "Mac job timeout must be 75 minutes without soft failure",
        ),
        (
            mutate_job(authority, workers, &|job| {
                mutate_step(
                    job,
                    "Precompile Mac workspace tests",
                    "        timeout-minutes: 15\n",
                )
            }),
            "Mac workspace precompile timeout",
        ),
        (
            mutate_job(authority, workers, &|job| {
                job.replacen(r#""$RUNNER_TEMP/ci-workflow-tools" mac-temp"#, "omitted", 1)
            }),
            "Mac canonical temporary directory",
        ),
        (
            mutate_job(workers, cleanup, &|job| {
                mutate_step(job, suite, "        timeout-minutes: 45\n")
            }),
            "Mac workspace suite timeout",
        ),
        (
            mutate_job(workers, cleanup, &|job| {
                mutate_step(
                    job,
                    "Compile and plan exact native Mac role",
                    "        timeout-minutes: 15\n",
                )
            }),
            "Mac worker scoped build and local plan timeout",
        ),
        (
            mutate_job(workers, cleanup, &|job| {
                job.replacen("mac-worker-fetch", "omitted-worker-fetch", 1)
            }),
            "Mac worker workspace dependency fetch",
        ),
        (
            mutate_job(workers, cleanup, &|job| {
                job.replacen("MAC_ROLE: ${{ matrix.role }}", "MAC_ROLE: harness-a", 1)
            }),
            "Mac worker scoped build and local plan",
        ),
        (
            mutate_job(workers, cleanup, &|job| {
                job.replacen(
                    "      - name: Compile and plan exact native Mac role\n",
                    "      - name: Reintroduced full workspace precompile\n        run: '\"$RUNNER_TEMP/ci-workflow-tools\" mac-precompile'\n      - name: Compile and plan exact native Mac role\n",
                    1,
                )
            }),
            "Mac worker must not independently precompile the full workspace",
        ),
        (
            mutate_job(workers, cleanup, &|job| {
                mutate_step(job, suite, "          GIT_CONFIG_GLOBAL: /dev/null\n")
            }),
            "Mac workspace test Git configuration isolation",
        ),
        (
            mutate_job(cleanup, "v1-behavioral-oracle", &|job| {
                job.replacen(
                    r#""$RUNNER_TEMP/ci-workflow-tools" mac-cleanup'"#,
                    "omitted'",
                    1,
                )
            }),
            "Mac owner cleanup executable binding",
        ),
    ] {
        assert_ne!(changed, original, "{diagnostic}");
        fs::write(&path, &changed).unwrap();
        let result = run();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}

#[test]
fn workflow_ci_planning_keeps_scheduling_first_and_legacy_slice_semantics() {
    let (_fixture, root) = static_policy_fixture();
    let path = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&path).unwrap();
    let run = |phase| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(&root)
            .arg(phase)
            .output()
            .expect("read CI planning declarations")
    };
    let result = run("ci-scheduling-and-planning");
    assert!(result.status.success(), "{result:?}");
    let plan = "name: Plan the dynamic quality route";
    let event_env = "          EVENT_NAME: ${{ github.event_name }}";
    let injected = original.replacen(
        event_env,
        &format!("{event_env}\n          EVENT_BEFORE: unused"),
        1,
    );
    assert_ne!(injected, original);
    for (changed, diagnostic) in [
        (
            original.replacen("      pull-requests: read\n", "", 1),
            "quality route token requires only contents and pull requests read permissions",
        ),
        (
            original.replacen("      pull-requests: read", "      pull-requests: write", 1),
            "quality route token requires only contents and pull requests read permissions",
        ),
        (
            original
                .replace(
                    "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
                    "cancel-in-progress: true",
                )
                .replace(plan, "name: ordinary step"),
            "cancel-in-progress must be pull-request-only",
        ),
        (
            injected.clone(),
            "quality route planning must use the admitted event snapshot",
        ),
        (
            original.replacen(
                "          PR_HEAD_REF: ${{ github.event.pull_request.head.ref }}\n",
                "",
                1,
            ),
            "quality route planning event binding is missing or wrong: PR_HEAD_REF",
        ),
        (
            original.replacen(
                "          PR_BASE_SHA: ${{ github.event.pull_request.base.sha }}",
                "          PR_BASE_SHA: ${{ github.event.pull_request.head.sha }}",
                1,
            ),
            "quality route planning event binding is missing or wrong: PR_BASE_SHA",
        ),
        (
            original.replacen(
                r#"run: '"$ROUTE_SELECTOR_CONTROL"'"#,
                r#"run: '"$ROUTE_SELECTOR_CONTROL" build-runtime'"#,
                1,
            ),
            "quality route planning must invoke the admitted route selector",
        ),
        (
            original.replacen(
                "--bin cockpit-ci-select-route --bin cockpit-ci-build-warning-runner",
                "--bin cockpit-ci-select-route",
                1,
            ),
            "route controller must compile the workflow checkout",
        ),
        (
            original.replacen(
                "\n        run: '\"$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-select-route\" build-runtime'",
                concat!(
                    "\n          AUDIT: 'cargo build --locked'",
                    "\n        run: '\"$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-select-route\" build-runtime'"
                ),
                1,
            ),
            "candidate Runtime step must not compile or extract the trusted helper again",
        ),
    ] {
        assert_ne!(changed, original);
        fs::write(&path, &changed).unwrap();
        let result = run("ci-scheduling-and-planning");
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }

    for (body, allowed) in [(&original, true), (&injected, false)] {
        let annotated = format!("# name: Upload the shared Rust gate-plan tool\n{body}");
        fs::write(&path, &annotated).unwrap();
        let result = run("ci-scheduling-and-planning");
        assert_eq!(result.status.success(), allowed, "{result:?}");
        if !allowed {
            assert!(
                String::from_utf8_lossy(&result.stderr)
                    .contains("quality route planning must use the admitted event snapshot"),
                "{result:?}"
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), annotated);
    }

    fs::write(&path, &original).unwrap();
    fs::remove_file(root.join("crates/cockpit-cli/src/work_item_selection.rs")).unwrap();
    let standalone = run("ci-scheduling");
    assert!(standalone.status.success(), "{standalone:?}");
    let combined = run("ci-scheduling-and-planning");
    assert_eq!(combined.status.code(), Some(1), "{combined:?}");
    assert!(
        String::from_utf8_lossy(&combined.stderr).contains("explicit event identity binding"),
        "{combined:?}"
    );
}

#[test]
fn workflow_quality_source_declarations_preserve_first_failure_and_do_not_write() {
    let fixture = tempfile::tempdir().expect("quality source fixture");
    let root = fixture.path();
    let source = source_root();
    let workflow = ".github/workflows/ci.yml";
    let hosted_behavior_test = "crates/cockpit-cli/tests/hosted_runtime_artifacts.rs";
    for relative in [
        workflow,
        "tests/ci/repository_gate_manifest.json",
        "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
        "crates/cockpit-cli/src/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/src/hosted_runtime_command.rs",
        hosted_behavior_test,
        "crates/cockpit-cli/src/hosted_worktree_cleanup.rs",
        "crates/cockpit-cli/tests/hosted_worktree_cleanup.rs",
        "crates/cockpit-cli/src/workspace_package_runner.rs",
        "crates/cockpit-cli/src/ci_quality_route.rs",
        "crates/cockpit-cli/src/main.rs",
        "crates/cockpit-cli/src/dispatch/gate_routing.rs",
    ] {
        copy_fixture_path(&source, root, relative);
    }
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("quality-source-declarations")
            .output()
            .expect("read workflow quality declarations")
    };
    let result = run();
    assert!(result.status.success(), "{result:?}");

    let path = root.join(workflow);
    let original = fs::read_to_string(&path).unwrap();
    let inherited_git = original.replacen(
        "          GIT_CONFIG_GLOBAL: /dev/null",
        "          GIT_CONFIG_GLOBAL: inherited",
        1,
    );
    assert_ne!(inherited_git, original);
    fs::write(&path, &inherited_git).unwrap();
    let missed_isolation = run();
    assert_eq!(
        missed_isolation.status.code(),
        Some(1),
        "{missed_isolation:?}"
    );
    assert_eq!(
        missed_isolation.stderr,
        b"workflow static policy failed: Linux hosted repository gates must isolate runner Git configuration\n"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), inherited_git);

    let invalid = original
        .replace("CARGO_INCREMENTAL: '0'", "CARGO_INCREMENTAL: '1'")
        .replace(
            "CARGO_PROFILE_DEV_DEBUG: '0'",
            "CARGO_PROFILE_DEV_DEBUG: '1'",
        );
    assert_ne!(invalid, original);
    fs::write(&path, &invalid).unwrap();
    let result = run();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(
        result.stderr,
        b"quality source build setting must be zero: CARGO_INCREMENTAL\n"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), invalid);

    for valid in [
        original.clone(),
        original.replace("CARGO_INCREMENTAL: '0'", "CARGO_INCREMENTAL: \"0\""),
    ] {
        fs::write(&path, &valid).unwrap();
        let result = run();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), valid);
    }

    let malformed = original.replace("CARGO_INCREMENTAL: '0'", "CARGO_INCREMENTAL: \"0'");
    assert_ne!(malformed, original);
    fs::write(&path, &malformed).unwrap();
    let result = run();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(fs::read_to_string(&path).unwrap(), malformed);

    let reformatted_dispatch = original
        .replace("name: run repository gates exactly once", "name: Run registered quality checks")
        .replace("run: target/release/ai-cockpit __ci-quality-route run-hosted-gates",
            "run: >-\n          target/release/ai-cockpit __ci-quality-route\n          run-hosted-gates");
    assert_ne!(reformatted_dispatch, original);
    fs::write(&path, &reformatted_dispatch).unwrap();
    fs::remove_file(root.join("crates/cockpit-cli/src/ci_quality_route.rs")).unwrap();
    let result = run();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(fs::read_to_string(&path).unwrap(), reformatted_dispatch);
    fs::write(&path, original).unwrap();

    let behavior_path = root.join(hosted_behavior_test);
    let behavior_source = fs::read_to_string(&behavior_path).unwrap();
    let changed = behavior_source.replace(
        "synthetic_hosted_runner_defers_worktree_for_receipt_consumer",
        "synthetic_hosted_runner_defers_worktree_for_another_consumer",
    );
    assert_ne!(changed, behavior_source);
    fs::write(&behavior_path, &changed).unwrap();
    let result = run();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert_eq!(
        result.stderr,
        b"quality source declaration is missing: synthetic_hosted_runner_defers_worktree_for_receipt_consumer\n"
    );
    assert_eq!(fs::read_to_string(&behavior_path).unwrap(), changed);
}

#[test]
fn workflow_ordinary_no_history_phase_uses_the_real_resolver_in_an_isolated_git_repository() {
    let fixture = tempfile::tempdir().expect("ordinary convergence source fixture");
    let root = fixture.path();
    let resolver = "crates/cockpit-cli/src/work_item_selection.rs";
    copy_fixture_path(&source_root(), root, resolver);
    let resolver = root.join(resolver);
    let original = fs::read(&resolver).unwrap();
    let temporary = root.join("temporary");
    let tools = root.join("tools");
    fs::create_dir(&temporary).unwrap();
    fs::create_dir(&tools).unwrap();
    let system = env::var_os("PATH").expect("PATH");
    let git = env::split_paths(&system)
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("missing real fixture tool git")
        .canonicalize()
        .unwrap();
    symlink(git, tools.join("git")).expect("link existing local tool");
    let inherited_git = root.join("unused-inherited-git");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg("ordinary-no-history-route")
            .env("PATH", &tools)
            .env("TMPDIR", &temporary)
            .env("GIT_DIR", &inherited_git)
            .env("GIT_WORK_TREE", root)
            .output()
            .expect("run ordinary fixture with the actual resolver")
    };
    let result = run();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert!(!inherited_git.exists());
    assert!(!root.join(".git").exists());
    assert!(!root.join(".ai").exists());
    assert!(fs::read_dir(&temporary).unwrap().next().is_none());
    assert_eq!(fs::read(&resolver).unwrap(), original);

    fs::remove_file(tools.join("git")).unwrap();
    let result = run();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("ordinary route fixture Git command"),
        "{result:?}"
    );
    assert!(fs::read_dir(&temporary).unwrap().next().is_none());
}

#[test]
fn workflow_warning_and_artifact_policy_keeps_the_original_failure_order() {
    let (_fixture, root) = static_policy_fixture();
    let root = root.as_path();
    let workflow = ".github/workflows/ci.yml";
    let path = root.join(workflow);
    let original = fs::read_to_string(&path).unwrap();
    let run = |phase| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg(phase)
            .output()
            .expect("read warning and artifact declarations")
    };
    let result = run("warning-and-artifact-policy");
    assert!(result.status.success(), "{result:?}");
    let no_artifact = original
        .replace("skip-decompress: true", "omitted")
        .replace("digest-mismatch: error", "omitted");
    for (changed, diagnostic) in [
        (
            no_artifact.replace("RUSTDOCFLAGS: -D warnings", "omitted"),
            "rustdoc warning denial",
        ),
        (no_artifact, "artifact decompression policy"),
        (
            original.replace("digest-mismatch: error", "omitted"),
            "artifact digest enforcement",
        ),
        (
            original.replace(
                "actions/download-artifact@3e5f45b2cfb9172054b4087a40e8e0b5a5461e7c",
                "omitted",
            ),
            "pinned artifact download action",
        ),
    ] {
        assert_ne!(changed, original, "{diagnostic}");
        fs::write(&path, &changed).unwrap();
        let result = run("warning-and-artifact-policy");
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }

    let standalone = run("warning-policy");
    assert!(standalone.status.success(), "{standalone:?}");
}

#[test]
fn workflow_windows_aggregate_checks_source_without_running_suites() {
    let fixture = tempfile::tempdir().expect("workflow declarations fixture");
    let root = fixture.path();
    let path = root.join(".github/workflows/ci.yml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let owned = fs::read_to_string(source_root().join(".github/workflows/ci.yml")).unwrap();
    let (_, windows_tail) = owned.split_once("\n  windows-runtime:\n").unwrap();
    let (windows_tail, _) = windows_tail.split_once("\n  macos-workspace:\n").unwrap();
    let windows = format!("  windows-runtime:\n{windows_tail}\n");
    let run = |phase, workflow: &str| {
        fs::write(&path, workflow).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg(phase)
            .env("PATH", "")
            .output()
            .expect("read Windows result declarations");
        assert_eq!(fs::read_to_string(&path).unwrap(), workflow);
        result
    };
    let result = run("windows-aggregate-results", &format!("jobs:\n{windows}"));
    assert!(result.status.success(), "{result:?}");
    let invalid_windows = windows.replace(
        r#""$RUNNER_TEMP/ci-workflow-tools" windows-check-result"#,
        r#""$RUNNER_TEMP/ci-workflow-tools" bypass-windows-check"#,
    );
    let result = run(
        "windows-aggregate-results",
        &format!("jobs:\n{invalid_windows}"),
    );
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("Windows aggregate fail-closed check"),
        "{result:?}"
    );
}
