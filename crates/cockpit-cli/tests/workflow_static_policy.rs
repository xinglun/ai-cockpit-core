use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

#[path = "../src/ci_quality_route/dispatch.rs"]
mod dispatch;

#[cfg(unix)]
#[path = "support/native_fixture.rs"]
mod native_fixture;

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn normalized_workflow_fixture(path: &Path) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

fn fixture() -> (TempDir, PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().to_path_buf();
    let source = project_root();
    for relative in [
        ".gitattributes",
        ".github/workflows/ci.yml",
        "tests/ci/development-check/src/main.rs",
        "tests/ci/workflow-tools.rs",
        "tests/ci/workflow-tools/mac_parallel.rs",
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
        "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
        "crates/cockpit-cli/src/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/src/hosted_runtime_command.rs",
        "crates/cockpit-cli/tests/hosted_runtime_artifacts.rs",
        "crates/cockpit-cli/tests/hosted_worktree_cleanup.rs",
        "crates/cockpit-cli/src/hosted_worktree_cleanup.rs",
        "tests/conformance/fixtures/repository-prompt-injection/repository/material.txt",
    ] {
        let from = source.join(relative);
        let to = root.join(relative);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        if relative.starts_with(".github/workflows/") {
            fs::write(to, normalized_workflow_fixture(&from)).unwrap();
        } else {
            fs::copy(from, to).unwrap();
        }
    }
    (temporary, root)
}

fn run_policy(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__workflow-static-policy")
        .arg("--repo")
        .arg(root)
        .output()
        .unwrap()
}

#[test]
fn static_policy_fixture_preserves_current_source_bindings() {
    let (_temporary, root) = fixture();
    let output = run_policy(&root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn actual_workflow_policy_refuses_disabled_hci_proof() {
    let (_temporary, root) = fixture();
    assert!(run_policy(&root).status.success());
    let path = root.join(".github/workflows/ci.yml");
    let source = fs::read_to_string(&path).unwrap();
    let header = "      - name: Verify HCI governance proof and native test coverage\n";
    assert_eq!(source.matches(header).count(), 1);
    fs::write(
        path,
        source.replacen(header, "      - name: Verify HCI governance proof and native test coverage\n        if: false\n", 1),
    )
    .unwrap();
    let result = run_policy(&root);
    assert!(!result.status.success(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("HCI formal workflow wiring"), "{stderr}");
    assert!(stderr.contains("HCI field if"), "{stderr}");
}

fn replace_job_dependency(workflow: &str, name: &str, dependency: &str) -> String {
    let marker = format!("  {name}:\n");
    let start = workflow.find(&marker).unwrap();
    let body_start = start + marker.len();
    let body = &workflow[body_start..];
    let mut body_offset = 0;
    let mut end = workflow.len();
    for line in body.split_inclusive('\n') {
        if line.starts_with("  ") && !line.starts_with("    ") && line.trim_end().ends_with(':') {
            end = body_start + body_offset;
            break;
        }
        body_offset += line.len();
    }
    let block = &workflow[start..end];
    let mut needs = block
        .split_inclusive('\n')
        .filter(|line| line.starts_with("    needs: "));
    let original = needs.next().expect("the job declares its dependency");
    assert!(
        needs.next().is_none(),
        "the job declares one dependency list"
    );
    let replacement = block.replacen(original, &format!("    needs: {dependency}\n"), 1);
    format!("{}{}{}", &workflow[..start], replacement, &workflow[end..])
}

fn policy_rejects_source_mutation(relative: &str, from: &str, to: &str, expected: &str) {
    let (_temporary, root) = fixture();
    let path = root.join(relative);
    let original = fs::read_to_string(&path).unwrap();
    assert!(original.contains(from), "missing fixture fragment: {from}");
    let changed = original.replace(from, to);
    assert_ne!(changed, original);
    fs::write(path, changed).unwrap();
    assert_static_policy_rejection(&root, relative, expected);
}

fn assert_static_policy_rejection(root: &Path, relative: &str, expected: &str) {
    let output = run_policy(root);
    assert!(
        !output.status.success(),
        "policy accepted {relative} mutation: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(expected),
        "expected diagnostic {expected:?}, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn workflow_step_bounds(workflow: &str, name: &str) -> (usize, usize) {
    let marker = format!("      - name: {name}\n");
    let start = workflow.find(&marker).unwrap();
    let rest_start = start + marker.len();
    let next_step = workflow[rest_start..]
        .find("\n      - name: ")
        .map(|offset| rest_start + offset + 1)
        .unwrap_or(workflow.len());
    let mut next_job = workflow.len();
    let mut offset = rest_start;
    for line in workflow[rest_start..].split_inclusive('\n') {
        if line.starts_with("  ") && !line.starts_with("    ") && line.trim_end().ends_with(':') {
            next_job = offset;
            break;
        }
        offset += line.len();
    }
    let end = next_step.min(next_job);
    (start, end)
}

enum StaticFixtureStep {
    WorkspaceCoverageReceipt,
    ReleaseCandidateVerification,
}

impl StaticFixtureStep {
    fn assert_rejects_ignored_failure(self) {
        let (workflow, step, diagnostic) = match self {
            Self::WorkspaceCoverageReceipt => (
                ".github/workflows/ci.yml",
                "verify workspace package coverage receipt",
                "workspace package coverage receipt failure must fail the quality job",
            ),
            Self::ReleaseCandidateVerification => (
                ".github/workflows/release.yml",
                "Verify manifest, checksums, and archive members",
                "release candidate verification failure must not be ignored",
            ),
        };
        let (_temporary, root) = fixture();
        let path = root.join(workflow);
        let mut source = fs::read_to_string(&path).unwrap();
        let (start, end) = workflow_step_bounds(&source, step);
        let selected = &source[start..end];
        assert_eq!(
            source.matches(&format!("      - name: {step}\n")).count(),
            1
        );
        assert!(
            !selected
                .lines()
                .any(|line| line.starts_with("        continue-on-error:"))
        );
        let step_body = selected.find('\n').expect("fixture step has a body") + start + 1;
        source.insert_str(
            step_body,
            &StaticStepFailurePolicy {
                continue_on_error: true,
            }
            .yaml(),
        );
        fs::write(path, source).unwrap();
        assert_static_policy_rejection(&root, workflow, diagnostic);
    }
}

struct StaticStepFailurePolicy {
    continue_on_error: bool,
}

impl StaticStepFailurePolicy {
    fn yaml(self) -> String {
        format!("        continue-on-error: {}\n", self.continue_on_error)
    }
}

fn swap_adjacent_workflow_steps(workflow: &str, first: &str, second: &str) -> String {
    let (first_start, first_end) = workflow_step_bounds(workflow, first);
    let (second_start, second_end) = workflow_step_bounds(workflow, second);
    assert_eq!(first_end, second_start);
    format!(
        "{}{}{}{}",
        &workflow[..first_start],
        &workflow[second_start..second_end],
        &workflow[first_start..first_end],
        &workflow[second_end..]
    )
}

fn move_workflow_step_before(workflow: &str, moving: &str, destination: &str) -> String {
    let (moving_start, moving_end) = workflow_step_bounds(workflow, moving);
    let moving_block = &workflow[moving_start..moving_end];
    let without_moving = format!("{}{}", &workflow[..moving_start], &workflow[moving_end..]);
    let destination_start = workflow_step_bounds(&without_moving, destination).0;
    format!(
        "{}{}{}",
        &without_moving[..destination_start],
        moving_block,
        &without_moving[destination_start..]
    )
}

#[test]
fn workflow_static_policy_rejects_hosted_report_and_artifact_contract_mutations() {
    for (relative, from, to, expected) in [
        (
            ".github/workflows/ci.yml",
            "name: ci-quality-revision-binding",
            "name: ci-quality-revision-binding-altered",
            "quality revision-binding artifact contract changed",
        ),
        (
            ".github/workflows/ci.yml",
            "target/hosted-runtime-*.json",
            "target/other-runtime-*.json",
            "hosted verification evidence artifact contract changed",
        ),
        (
            ".github/workflows/ci.yml",
            "AI_COCKPIT_VERIFICATION_RECEIPT: ${{ steps.quality_route.outputs.lane == 'active' && 'target/hosted-runtime-verification.json' || '' }}",
            "AI_COCKPIT_VERIFICATION_RECEIPT: ''",
            "repository gates must receive the active hosted verification receipt paths",
        ),
        (
            "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
            "hosted-runtime-verification.json",
            "other-runtime-verification.json",
            "quality source declaration is missing: hosted-runtime-verification.json",
        ),
        (
            "crates/cockpit-cli/src/hosted_runtime_artifacts.rs",
            "formalReceiptDigest",
            "formalReceiptHash",
            "quality source declaration is missing: formalReceiptDigest",
        ),
        (
            "crates/cockpit-cli/src/hosted_worktree_cleanup.rs",
            "source_common != worktree_common",
            "source_common == worktree_common",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            "crates/cockpit-cli/src/workspace_package_runner.rs",
            "hosted_verification_receipt",
            "unbound_verification_receipt",
            "workspace package runner hosted receipt contract changed",
        ),
        (
            "crates/cockpit-cli/src/repository_gate_report.rs",
            "failureRoots",
            "failureRootRemoved",
            "repository gate failure report contract changed",
        ),
        (
            "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
            "hosted-runtime-validation-{name}.json",
            "hosted-runtime-changed-validation-{name}.json",
            "quality source declaration is missing: hosted-runtime-validation-{name}.json",
        ),
        (
            "crates/cockpit-cli/src/hosted_runtime_artifacts.rs",
            "executionRepository",
            "executionRoot",
            "quality source declaration is missing: executionRepository",
        ),
        (
            ".github/workflows/ci.yml",
            "target/governance-integrity-report.json",
            "target/changed-governance-report.json",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            ".github/workflows/ci.yml",
            "if: always() && hashFiles('target/repository-gate-diagnostics/*.log') != ''",
            "if: always()",
            "repository gate diagnostic artifact contract changed",
        ),
        (
            ".github/workflows/ci.yml",
            "target/repository-gates.json",
            "target/changed-repository-gates.json",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            ".github/workflows/ci.yml",
            "      - name: Upload Rust Contract gate receipt",
            "      - name: Upload Rust Contract gate receipt changed",
            "hosted artifact step missing or duplicated: Upload Rust Contract gate receipt",
        ),
        (
            "crates/cockpit-cli/tests/hosted_runtime_artifacts.rs",
            "synthetic_hosted_runner_defers_worktree_for_receipt_consumer",
            "synthetic_hosted_runner_defers_worktree_for_another_consumer",
            "hosted verification deferred-cleanup regression changed",
        ),
        (
            ".github/workflows/ci.yml",
            "CARGO_INCREMENTAL: '0'",
            "CARGO_INCREMENTAL: '0'\n      TASK_CALLER_PY: false",
            "workflow contains an untrusted caller bootstrap field",
        ),
        (
            ".github/workflows/ci.yml",
            "CARGO_PROFILE_TEST_DEBUG: '0'",
            "CARGO_PROFILE_TEST_DEBUG: '0'\n      id-token: write",
            "quality workflow must not request an OIDC token",
        ),
        (
            "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
            "Self::status_allows(&status_after, \"run_verification\")",
            "Self::status_allows(&status_before, \"run_verification\")",
            "quality source declaration is missing: Self::status_allows(&status_after, \"run_verification\")",
        ),
        (
            ".github/workflows/ci.yml",
            "        run: target/release/ai-cockpit __ci-quality-route evaluate-contract",
            "          verification_repository: fixture-directory\n        run: target/release/ai-cockpit __ci-quality-route evaluate-contract",
            "Contract quality gate must not resolve hosted execution state",
        ),
    ] {
        policy_rejects_source_mutation(relative, from, to, expected);
    }
}

#[test]
fn workflow_static_policy_rejects_native_hosted_receipt_gate_mutations() {
    let (_temporary, root) = fixture();
    let manifest_path = root.join("tests/ci/repository_gate_manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("read gate manifest"))
            .expect("parse gate manifest");
    let gates = manifest["gates"].as_array_mut().expect("gate list");
    let gate = gates
        .iter_mut()
        .find(|gate| gate["id"] == "ci_workspace_coverage_receipt_regression")
        .expect("hosted receipt regression gate");
    let command = gate["command"].as_array_mut().expect("gate command");
    let filter = command
        .iter_mut()
        .find(|argument| {
            argument
                .as_str()
                .is_some_and(|value| value.starts_with("workspace_package_runner::"))
        })
        .expect("native hosted receipt test filter");
    *filter = serde_json::Value::String("workspace_package_runner::retired_filter".into());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("serialize mutated gate manifest"),
    )
    .expect("write mutated gate manifest");

    let output = run_policy(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("hosted verification native receipt regression command changed"),
        "{output:?}"
    );
}

#[test]
fn hosted_runtime_regression_manifest_runs_native_rust_integration_tests() {
    let root = project_root();
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    let gate = manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == "ci_hosted_runtime_verification_regression")
        .expect("hosted Runtime regression gate");
    assert_eq!(
        gate["command"],
        serde_json::json!([
            "cargo",
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--test",
            "hosted_runtime_artifacts",
            "--test",
            "hosted_worktree_cleanup"
        ])
    );
    assert!(
        !root
            .join("tests/ci/hosted_runtime_verification_test.sh")
            .exists(),
        "the retired Shell regression remains in the source tree"
    );
}

#[test]
fn workflow_static_policy_rejects_quality_permission_expansion() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    let quality_start = workflow.find("\n  quality:\n").unwrap();
    let permissions = "    permissions:\n      contents: read\n";
    let start = workflow[quality_start..]
        .find(permissions)
        .map(|offset| quality_start + offset)
        .unwrap();
    let changed = format!(
        "{}{}{}",
        &workflow[..start],
        permissions.replace("contents: read", "contents: write"),
        &workflow[start + permissions.len()..]
    );
    fs::write(&workflow_path, changed).unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Linux quality must use read-only contents permissions"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn workflow_static_policy_rejects_reordered_hosted_evidence_steps() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    let changed = swap_adjacent_workflow_steps(
        &workflow,
        "Cleanup hosted Runtime verification worktree",
        "Upload hosted Work Item verification evidence",
    );
    fs::write(&workflow_path, changed).unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("hosted report and artifact steps are out of order"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn workflow_static_policy_rejects_uploads_before_their_report_producers() {
    for (moving, destination, expected) in [
        (
            "Upload quality revision binding",
            "Bind source and tested revisions; validate the shared typed quality route",
            "hosted report and artifact steps are out of order",
        ),
        (
            "upload deterministic gate receipts",
            "run repository gates exactly once",
            "hosted report and artifact steps are out of order",
        ),
        (
            "Upload Rust Contract gate receipt",
            "Evaluate Rust Contract-aware quality gate",
            "hosted report and artifact steps are out of order",
        ),
        (
            "upload workspace package coverage",
            "verify workspace package coverage receipt",
            "hosted report and artifact steps are out of order",
        ),
    ] {
        let (_temporary, root) = fixture();
        let workflow_path = root.join(".github/workflows/ci.yml");
        let workflow = fs::read_to_string(&workflow_path).unwrap();
        let changed = move_workflow_step_before(&workflow, moving, destination);
        fs::write(&workflow_path, changed).unwrap();
        let output = run_policy(&root);
        assert!(!output.status.success(), "{moving}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{moving}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

struct CoverageCheck {
    temporary: TempDir,
    digest: String,
    report: serde_json::Value,
}

impl CoverageCheck {
    fn new(selected: bool) -> Self {
        use cockpit_verification::gate_plan::{GatePlanInput, load_manifest, plan_gate_route};
        use serde_json::json;
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        fs::create_dir(root.join("target")).unwrap();
        let id = if selected {
            "workspace_package_tests"
        } else {
            "another_gate"
        };
        let manifest = load_manifest(&serde_json::to_vec(&json!({
            "schemaVersion": 2,
            "gates": [{"id": id, "minimumProfile": "light", "command": ["git","--version"], "category": "ci"}],
            "pathProfiles": {"light": ["docs/**"], "standard": ["src/**"], "strict": [".github/**"]},
            "releaseOwnedPatterns": ["release/**"],
            "profileOrder": ["light","standard","strict"],
            "stageFloors": {"task":"light","pre_ci":"light","pull_request":"light","merge":"light","release":"strict"},
            "unknownProfile":"strict"
        })).unwrap()).unwrap();
        let route = plan_gate_route(
            &manifest,
            &GatePlanInput {
                stage: "pull_request".into(),
                risk: "normal".into(),
                changed_paths: vec!["docs/readme.md".into()],
                ..GatePlanInput::default()
            },
        )
        .unwrap();
        fs::write(
            root.join("target/quality-route.json"),
            serde_json::to_vec(&route).unwrap(),
        )
        .unwrap();
        Self {
            temporary,
            digest: route.receipt_digest.clone(),
            report: json!({
                "schemaVersion":2, "state":"passed",
                "route":{"receiptDigest": route.receipt_digest},
                "executionOrder": route.execution_order,
                "gates":[{"id": id, "state":"passed"}],
                "launchedGateIds":[id], "reusedGateIds":[]
            }),
        }
    }

    fn receipt(&self) -> PathBuf {
        self.temporary
            .path()
            .join("target/workspace-package-coverage.json")
    }

    fn run(&self) -> (Output, String) {
        let root = self.temporary.path();
        let output = root.join("github-output");
        fs::write(&output, "").unwrap();
        fs::write(
            root.join("target/repository-gates.json"),
            serde_json::to_vec(&self.report).unwrap(),
        )
        .unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__ci-quality-route", "verify-workspace-coverage-receipt"])
            .env("GITHUB_WORKSPACE", root)
            .env("GITHUB_OUTPUT", &output)
            .env("ROUTE_RECEIPT_DIGEST_FROM_PLAN", &self.digest)
            .output()
            .unwrap();
        (result, fs::read_to_string(output).unwrap())
    }
}

#[test]
fn workspace_coverage_check_uses_selected_gate_result_and_bound_receipt() {
    use serde_json::json;
    let absent = CoverageCheck::new(false);
    fs::write(absent.receipt(), "{}").unwrap();
    let (result, output) = absent.run();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(output.trim(), "workspace_coverage_verified=false");

    let mut selected = CoverageCheck::new(true);
    assert!(!selected.run().0.status.success());
    fs::write(selected.receipt(), "{}").unwrap();
    assert!(!selected.run().0.status.success());

    let receipt = serde_json::to_vec(&json!({
        "schemaVersion":1, "state":"passed", "coverage":"development_partial", "complete":false,
        "planned":["example"], "executed":["example"], "omitted":[]
    }))
    .unwrap();
    fs::write(selected.receipt(), &receipt).unwrap();
    selected.report["gates"][0]["workspaceCoverageDigest"] =
        json!(cockpit_core::Digest::sha256_bytes(&receipt).to_string());
    let (result, output) = selected.run();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(output.trim(), "workspace_coverage_verified=true");

    let mut replaced = receipt;
    replaced.push(b' ');
    fs::write(selected.receipt(), replaced).unwrap();
    let (result, output) = selected.run();
    assert!(!result.status.success() && output.is_empty(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("changed after the gate ran"));

    selected.report["state"] = json!("failed");
    selected.report["gates"][0]["state"] = json!("failed");
    let (result, output) = selected.run();
    assert!(!result.status.success() && output.is_empty(), "{result:?}");
    assert!(selected.receipt().is_file());
}

#[cfg(unix)]
#[test]
fn workspace_coverage_check_rejects_a_symlink_even_to_a_regular_receipt() {
    let fixture = CoverageCheck::new(true);
    let path = fixture.receipt();
    fs::write(path.with_file_name("actual.json"), "{}").unwrap();
    std::os::unix::fs::symlink("actual.json", &path).unwrap();
    let (result, output) = fixture.run();
    assert!(!result.status.success() && output.is_empty(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("regular non-symlink file"),
        "{result:?}"
    );
    assert!(fs::symlink_metadata(path).unwrap().is_symlink());
}

#[test]
fn workflow_static_policy_preserves_workspace_coverage_check() {
    let command =
        "run: target/release/ai-cockpit __ci-quality-route verify-workspace-coverage-receipt";
    for (from, to, diagnosis) in [
        (
            command.to_owned(),
            "run: test -f target/workspace-package-coverage.json && test ! -L target/workspace-package-coverage.json".to_owned(),
            "workspace package coverage must use the Rust receipt file check",
        ),
        (
            "id: workspace_coverage\n        env:\n          ROUTE_RECEIPT_DIGEST_FROM_PLAN:".to_owned(),
            "id: workspace_coverage\n        if: false\n        env:\n          ROUTE_RECEIPT_DIGEST_FROM_PLAN:".to_owned(),
            "workspace package coverage must check actual selection after successful execution",
        ),
    ] {
        policy_rejects_source_mutation(".github/workflows/ci.yml", &from, &to, diagnosis);
    }
    StaticFixtureStep::WorkspaceCoverageReceipt.assert_rejects_ignored_failure();
}

#[test]
fn workflow_static_policy_rejects_non_upload_action_for_quality_receipt() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    let (start, end) = workflow_step_bounds(&workflow, "Upload quality revision binding");
    let step = &workflow[start..end];
    let changed_step = step.replace(
        "uses: actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a",
        "uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
    );
    assert_ne!(changed_step, step);
    let changed = format!("{}{}{}", &workflow[..start], changed_step, &workflow[end..]);
    fs::write(&workflow_path, changed).unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("artifact upload action changed"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn workflow_static_policy_rejects_unconditional_hosted_cleanup() {
    policy_rejects_source_mutation(
        ".github/workflows/ci.yml",
        "if: always() && steps.quality_route.outputs.lane == 'active'\n        run: target/release/ai-cockpit __hosted-worktree-cleanup",
        "if: always()\n        run: target/release/ai-cockpit __hosted-worktree-cleanup",
        "hosted worktree cleanup must stay active-lane scoped",
    );
}

#[test]
fn workflow_static_policy_rejects_cancelling_non_pull_request_runs() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    fs::write(
        &workflow_path,
        workflow.replace(
            "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
            "cancel-in-progress: true",
        ),
    )
    .unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("cancel-in-progress must be pull-request-only"),
        "{stderr}"
    );
}

#[test]
fn workflow_static_policy_accepts_the_current_read_only_source_contract() {
    let (_temporary, root) = fixture();
    let output = run_policy(&root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "workflow static policy checks passed\n"
    );
}

#[test]
fn workflow_static_policy_rejects_prechecks_after_build() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    fs::write(
        &workflow_path,
        workflow.replace(
            "cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml -- source-only --repo \"$GITHUB_WORKSPACE\"",
            "echo precheck-missing-from-route",
        ),
    )
    .unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("canonical cheap prechecks must precede cargo build")
    );
}

#[test]
fn workflow_static_policy_rejects_windows_command_coverage_changes() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    fs::write(
        &workflow_path,
        workflow.replace("--run-local-suites'", "--record-success'"),
    )
    .unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(!output.stderr.is_empty());
}

#[test]
fn windows_task_caller_exact_selector_must_match_the_authoritative_gate() {
    let (_temporary, root) = fixture();
    let manifest_path = root.join("tests/ci/repository_gate_manifest.json");
    let canonical = "adapter_and_governance_boundaries::explicit_task_caller_and_resumption_assessment_match_cli_and_mcp";
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains(canonical));
    fs::write(
        &manifest_path,
        manifest.replace(
            canonical,
            "explicit_task_caller_and_resumption_assessment_match_cli_and_mcp",
        ),
    )
    .unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(
            "Windows task caller parity exact selector must match its registered repository gate"
        ),
        "{output:?}"
    );
}

#[test]
fn workflow_static_policy_rejects_fixed_corpus_byte_changes() {
    let (_temporary, root) = fixture();
    let corpus =
        root.join("tests/conformance/fixtures/repository-prompt-injection/repository/material.txt");
    let mut bytes = fs::read(&corpus).unwrap();
    bytes[0] ^= 1;
    fs::write(corpus, bytes).unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("fixed corpus SHA256 mismatch")
    );
}

#[test]
fn workflow_static_policy_rejects_shell_based_development_execution() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let mut workflow = fs::read_to_string(&workflow_path).unwrap();
    let development_start = workflow.find("  development-check:\n").unwrap();
    let route_start = workflow[development_start..]
        .find("  route:\n")
        .map(|offset| development_start + offset)
        .unwrap();
    let development = &workflow[development_start..route_start];
    let run_offset = development.find("        run: >-\n").unwrap() + "        run: >-\n".len();
    workflow.insert_str(development_start + run_offset, "          shell=True\n");
    fs::write(&workflow_path, workflow).unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("shell=True is forbidden in the development route")
    );
}

#[test]
fn workflow_static_policy_rejects_retired_fixed_runtime_comparison() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    fs::write(
        &workflow_path,
        format!("{workflow}\n  historical-compatibility:\n    runs-on: ubuntu-24.04\n    timeout-minutes: 20\n"),
    )
    .unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("retired historical Runtime comparison must not be scheduled")
    );
}

#[test]
fn workflow_static_policy_rejects_serializing_independent_validation_jobs() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    let validation_jobs = [
        "quality",
        "platform-impact",
        "sbom_smoke",
        "windows-runtime-suites",
        "macos-workspace",
        "v1-behavioral-oracle",
    ];

    for name in validation_jobs {
        let expected = match name {
            "quality" => {
                "Linux quality must use one required native runner after route and impact evidence"
            }
            "platform-impact" => "platform planner depends only on the shared route",
            "sbom_smoke" => "Linux SBOM gate requires exactly one needs: [route, platform-impact]",
            name if name.starts_with("macos-workspace") => {
                "Mac role dependency/path-impact gate differs"
            }
            _ => "native validation jobs depend only on route and platform planning",
        };
        for dependency in ["quality", "[route, quality]"] {
            let changed = replace_job_dependency(&workflow, name, dependency);
            fs::write(&workflow_path, changed).unwrap();
            let output = run_policy(&root);
            assert!(
                !output.status.success(),
                "{name} with needs {dependency} must be rejected"
            );
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(expected),
                "{name} with needs {dependency}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn workflow_static_policy_rejects_any_job_waiting_for_quality() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    let changed = workflow.replacen(
        "  dependency_audit:\n",
        "  dependency_audit:\n    needs: quality\n",
        1,
    );
    assert_ne!(changed, workflow);
    fs::write(&workflow_path, changed).unwrap();
    let output = run_policy(&root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("validation jobs must not wait for quality")
    );
}

fn replace_in_mac_job(workflow: &str, from: &str, to: &str) -> String {
    let start = workflow.find("  macos-workspace:\n").unwrap();
    let end = workflow[start..]
        .find("  v1-behavioral-oracle:\n")
        .map(|offset| start + offset)
        .unwrap();
    let mut mac_job = workflow[start..end].to_string();
    assert!(
        mac_job.contains(from),
        "missing Mac workflow fixture fragment: {from}"
    );
    mac_job = mac_job.replacen(from, to, 1);
    format!("{}{}{}", &workflow[..start], mac_job, &workflow[end..])
}

#[test]
fn workflow_static_policy_rejects_changes_to_the_hosted_mac_runner_contract() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    let output = run_policy(&root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let renamed = [
        ("Use canonical Mac test temp", "Prepare temporary area"),
        ("Precompile Mac workspace tests", "Prepare test binaries"),
        (
            "Verify Mac Unix socket scanner fixture",
            "Validate the test binary",
        ),
        (
            "Run exact Mac workspace suite",
            "Execute the workspace suite",
        ),
        (
            "Verify independent Mac CLI cleanup through a live owner",
            "Check independent cleanup",
        ),
    ]
    .into_iter()
    .fold(workflow.clone(), |workflow, (name, equivalent)| {
        replace_in_mac_job(&workflow, name, equivalent)
    });
    let renamed = replace_in_mac_job(
        &renamed,
        "        timeout-minutes: 105",
        "        'timeout-minutes': 105",
    );
    fs::write(&workflow_path, &renamed).unwrap();
    let output = run_policy(&root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&workflow_path).unwrap(), renamed);
    fs::write(&workflow_path, &workflow).unwrap();

    let arm_runner_line = format!(
        "runs-on: {}",
        cockpit_verification::workflow_structure::workflow_profile::PROFILE
            .platform("aarch64-apple-darwin")
            .runner_image
    );
    let mutations = [
        (arm_runner_line.as_str(), "runs-on: self-hosted"),
        (arm_runner_line.as_str(), "runs-on: macos-14"),
        (
            "run: '\"$CI_MAC_REVISION_BINDER\" --mac-workspace'",
            "run: '\"$CI_MAC_REVISION_BINDER\"'",
        ),
        (
            r#""$RUNNER_TEMP/ci-workflow-tools" mac-tools"#,
            r#""$RUNNER_TEMP/ci-workflow-tools" oracle-tools"#,
        ),
        (
            "PR_BASE_SHA: ${{ github.event.pull_request.base.sha }}",
            "PR_BASE_SHA: ${{ github.event.pull_request.head.sha }}",
        ),
        ("timeout-minutes: 150", "timeout-minutes: 149"),
        ("persist-credentials: false", "persist-credentials: true"),
        (
            r#""$RUNNER_TEMP/ci-workflow-tools" mac-precompile"#,
            r#""$RUNNER_TEMP/ci-workflow-tools" skip-mac-precompile"#,
        ),
        ("mac-serial-scanner", "skip-macos-scanner"),
        (
            "GIT_CONFIG_GLOBAL: /dev/null",
            "GIT_CONFIG_GLOBAL: /tmp/unexpected",
        ),
        (
            "      - name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 105\n",
            "      - name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 106\n",
        ),
        ("mac-run-local-roles'\n", "mac-precompile'\n"),
        (
            "name: ci-revision-binding-macos-workspace",
            "name: ci-revision-binding-macos",
        ),
        ("id: mac_revision_binding", "id: mac_revision"),
        (
            "if: always() && steps.mac_revision_binding.outcome == 'success'",
            "if: always() && steps.mac_revision_binding.outcome == 'failure'",
        ),
        ("timeout-minutes: 15", "timeout-minutes: 14"),
    ];

    for (from, to) in mutations {
        let changed = replace_in_mac_job(&workflow, from, to);
        fs::write(&workflow_path, changed).unwrap();
        let output = run_policy(&root);
        assert!(
            !output.status.success(),
            "workflow policy accepted mutation: {from}"
        );
        fs::write(&workflow_path, &workflow).unwrap();
    }
    policy_rejects_source_mutation(
        ".github/workflows/ci.yml",
        "components: rustfmt, clippy, llvm-tools-preview",
        "components: rustfmt, clippy",
        "must install its exact pinned Rust components",
    );
    for (from, to, diagnostic) in [
        (
            "--message-format=json-render-diagnostics",
            "--message-format=human",
            "Mac precompile diagnostics",
        ),
        (
            "retained_owner_cleanup_tests::independent_cli_requests_cleanup_from_real_owner",
            "retained_owner_cleanup_tests::missing_test",
            "Mac independent owner cleanup test",
        ),
        (
            "workspace.join(\"target/debug/ai-cockpit\")",
            "PathBuf::from(\"target/debug/ai-cockpit\")",
            "Mac owner cleanup executable binding",
        ),
    ] {
        policy_rejects_source_mutation("tests/ci/workflow-tools.rs", from, to, diagnostic);
    }
}

#[cfg(unix)]
fn workflow_step_run_body(workflow: &str, name: &str) -> String {
    let lines = workflow.lines().collect::<Vec<_>>();
    let marker = format!("- name: {name}");
    let start = lines
        .iter()
        .position(|line| line.trim() == marker)
        .expect("workflow step");
    let indentation = lines[start].len() - lines[start].trim_start().len();
    let end = (start + 1..lines.len())
        .find(|index| {
            let line = lines[*index];
            line.len() - line.trim_start().len() == indentation
                && line.trim_start().starts_with("- name:")
        })
        .unwrap_or(lines.len());
    let step = &lines[start..end];
    let run_index = step
        .iter()
        .position(|line| line.trim() == "run: |")
        .expect("step run block");
    let run_indentation = step[run_index].len() - step[run_index].trim_start().len();
    let body = step[run_index + 1..]
        .iter()
        .map(|line| {
            if line.trim().is_empty() {
                ""
            } else {
                line.get(run_indentation..).expect("run indentation")
            }
        })
        .collect::<Vec<_>>();
    body.join("\n")
}

#[cfg(unix)]
#[test]
fn hosted_bootstrap_without_trusted_configuration_rejects_before_protected_launch() {
    let (_temporary, root) = fixture();
    let workflow = fs::read_to_string(root.join(".github/workflows/ci.yml"))
        .expect("CI workflow fixture")
        .replace("\r\n", "\n");
    let bootstrap = workflow_step_run_body(
        &workflow,
        "Block hosted Work Item verification pending trusted bootstrap",
    );
    assert_eq!(
        bootstrap.trim(),
        r#"exec target/release/ai-cockpit __hosted-task-authorization-bootstrap "$GITHUB_WORKSPACE" "$ROUTE_CONTRACT_PATH""#
    );
    let (start, end) = workflow_step_bounds(
        &workflow,
        "Block hosted Work Item verification pending trusted bootstrap",
    );
    let bootstrap_step = &workflow[start..end];
    assert!(
        bootstrap_step
            .lines()
            .any(|line| { line.trim() == "id: hosted_task_authorization_bootstrap" })
    );
    assert!(
        bootstrap_step
            .lines()
            .any(|line| { line.trim() == "if: steps.quality_route.outputs.lane == 'active'" })
    );
    let (start, end) = workflow_step_bounds(
        &workflow,
        "Run admitted hosted Work Item verification with the candidate Runtime",
    );
    assert!(workflow[start..end].lines().any(|line| {
        line.trim()
            == "if: steps.quality_route.outputs.lane == 'active' && steps.hosted_task_authorization_bootstrap.outcome == 'success'"
    }));

    let temporary = tempfile::Builder::new()
        .prefix("hosted bootstrap ")
        .tempdir()
        .expect("bootstrap fixture");
    fs::create_dir_all(temporary.path().join("target/release")).unwrap();
    let executable = temporary.path().join("target/release/ai-cockpit");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ai-cockpit"), &executable).unwrap();
    let contract_path = temporary.path().join("contract.json");
    let marker = temporary.path().join("protected-command-started");
    let protected_probe = native_fixture::compile(
        temporary.path(),
        "protected-command-probe",
        include_str!("support/gate_process_fixture.rs"),
    );
    let launch_protected_probe = || {
        let output = Command::new(&protected_probe)
            .arg("count")
            .arg(&marker)
            .current_dir(temporary.path())
            .output()
            .expect("launch the protected native probe");
        assert!(output.status.success(), "{output:?}");
    };
    launch_protected_probe();
    assert_eq!(fs::read_to_string(&marker).unwrap(), "1");
    fs::remove_file(&marker).unwrap();
    let cases = [
        (
            r#"{"schemaVersion":1,"governanceProfile":{"taskAuthorization":{}}}"#,
            "Contract does not require bounded task authorization",
        ),
        (
            r#"{"schemaVersion":1}"#,
            "Contract has no taskAuthorization policy",
        ),
        (
            r#"{"schemaVersion":1,"requiredRuntimeCapabilities":["bounded-task-authorization"],"governanceProfile":{"taskAuthorization":{"allowedActions":["run_verification"]}}}"#,
            "this source distribution has no trusted hosted caller provider",
        ),
    ];
    for (contract, diagnostic) in cases {
        fs::write(&contract_path, contract).expect("synthetic Contract");
        let output = Command::new(&executable)
            .arg("__hosted-task-authorization-bootstrap")
            .arg(temporary.path())
            .arg(&contract_path)
            .current_dir(temporary.path())
            .output()
            .expect("run isolated native bootstrap step");
        if output.status.success() {
            launch_protected_probe();
        }
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(combined.contains("task_authorization_bootstrap_blocked"));
        assert!(combined.contains(diagnostic), "{combined}");
        assert!(!marker.exists(), "protected command must not launch");
    }
}

#[test]
fn workflow_static_policy_rejects_missing_windows_clippy_component() {
    let (_temporary, root) = fixture();
    let workflow_path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&workflow_path).unwrap();
    for replacement in [
        "          components: rustfmt\n",
        "          components: clippy\n",
    ] {
        let changed = workflow.replacen("          components: clippy, rustfmt\n", replacement, 1);
        assert_ne!(changed, workflow);
        fs::write(&workflow_path, changed).unwrap();
        let output = run_policy(&root);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(
                "Windows suite must install the Clippy and Rustfmt components before local parallelism"
            ),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn replace_job_fragment(workflow: &str, name: &str, from: &str, to: &str) -> String {
    let marker = format!("  {name}:\n");
    let start = workflow.find(&marker).unwrap();
    let body_start = start + marker.len();
    let mut end = workflow.len();
    let mut offset = body_start;
    for line in workflow[body_start..].split_inclusive('\n') {
        if line.starts_with("  ") && !line.starts_with("    ") && line.trim_end().ends_with(':') {
            end = offset;
            break;
        }
        offset += line.len();
    }
    let block = &workflow[start..end];
    assert!(block.contains(from), "missing {name} fragment: {from}");
    let changed = block.replacen(from, to, 1);
    format!("{}{}{}", &workflow[..start], changed, &workflow[end..])
}

#[test]
fn workflow_static_policy_rejects_green_platform_plan_without_evidence() {
    let (_temporary, root) = fixture();
    let path = root.join(".github/workflows/ci.yml");
    let workflow = fs::read_to_string(&path).unwrap();
    for (from, to) in [
        (
            "        id: select",
            "        id: select\n        continue-on-error: true",
        ),
        (
            "--reject-missing-platform-impact",
            "--select-platform-impact",
        ),
        (
            "          path: target/ci-platform-selection.json\n          if-no-files-found: error",
            "          path: target/ci-platform-selection.json\n          if-no-files-found: warn",
        ),
    ] {
        let mutated = replace_job_fragment(&workflow, "platform-impact", from, to);
        fs::write(&path, mutated).unwrap();
        let output = run_policy(&root);
        assert!(!output.status.success(), "{from}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("must not appear verified"),
            "{from}: {output:?}"
        );
    }
}

#[test]
fn workflow_static_policy_rejects_native_platform_jobs_without_full_fallback() {
    for name in ["windows-runtime-suites", "v1-behavioral-oracle"] {
        let (_temporary, root) = fixture();
        let workflow_path = root.join(".github/workflows/ci.yml");
        let workflow = fs::read_to_string(&workflow_path).unwrap();
        let changed = replace_job_fragment(
            &workflow,
            name,
            "needs.platform-impact.result != 'success' || ",
            "",
        );
        fs::write(&workflow_path, changed).unwrap();
        let output = run_policy(&root);
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("verified platform guard with full fallback"),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn hosted_ordinary_workflow_keeps_retired_modes_unavailable_and_quality_steps_unique() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let orchestrator =
        std::fs::read_to_string(root.join("crates/cockpit-cli/src/hosted_runtime_orchestrator.rs"))
            .unwrap();
    assert!(orchestrator.contains("__hosted-runtime-verification"));
    assert!(
        !root
            .join("tests/ci/run_hosted_runtime_verification.sh")
            .exists()
    );

    let workflow = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
    let jobs = workflow.split_once("\njobs:\n").unwrap().1;
    let job = |name: &str| {
        let marker = format!("  {name}:");
        let mut lines = jobs.lines().skip_while(move |line| *line != marker);
        lines.next().unwrap_or_else(|| panic!("missing job {name}"));
        lines
            .take_while(|line| !line.starts_with("  ") || line.starts_with("   "))
            .collect::<Vec<_>>()
    };
    assert!(!jobs.lines().any(|line| line == "  native-source:"));
    for retired in [
        "AI_COCKPIT_NATIVE_SOURCE_ENABLED",
        "--native-source",
        "--bind-native-source",
        "native_evidence_upload",
        "native_portable_path",
        "native_record_hex",
    ] {
        assert!(!workflow.contains(retired), "{retired}");
    }
    let quality = job("quality");
    let header = quality
        .iter()
        .copied()
        .take_while(|line| *line != "    steps:")
        .collect::<Vec<_>>();
    assert_eq!(
        header
            .iter()
            .filter_map(|line| line.strip_prefix("    needs: "))
            .collect::<Vec<_>>(),
        ["[route, platform-impact]"]
    );
    assert!(
        header.contains(&"    if: always() && !cancelled() && needs.route.result == 'success'")
    );
    for step in [
        "Run admitted hosted Work Item verification with the candidate Runtime",
        "run repository gates exactly once",
        "verify workspace package coverage receipt",
    ] {
        assert_eq!(
            quality
                .iter()
                .filter(|line| line.strip_prefix("      - name: ") == Some(step))
                .count(),
            1,
            "{step}"
        );
    }
    assert!(job("windows-runtime-suites").contains(&"    runs-on: windows-2025"));
    assert!(workflow.contains(r#""$RUNNER_TEMP/ci-workflow-tools" hosted-verification"#));
}

#[test]
fn release_platforms_and_aggregation_checkout_the_preflight_source() {
    let workflow =
        normalized_workflow_fixture(&project_root().join(".github/workflows/release.yml"));
    let pinned = "ref: ${{ needs.release_preflight.outputs.source_revision }}";
    for (header, next) in [
        ("\n  build:\n", "\n  source_quality:\n"),
        ("\n  aggregate:\n", "\n  release_policy:\n"),
    ] {
        let job = workflow
            .split_once(header)
            .and_then(|(_, rest)| rest.split_once(next))
            .map(|(job, _)| job)
            .unwrap();
        let checkout = job
            .split_once("actions/checkout@")
            .and_then(|(_, rest)| rest.split_once("          persist-credentials: false"))
            .map(|(checkout, _)| checkout)
            .unwrap();
        assert!(
            checkout.contains(pinned),
            "{header} must use the verified source"
        );
        assert!(
            !checkout.contains("github.event.inputs.to_tag"),
            "{header} must not reread the tag for source selection"
        );
    }
    let (_, build) = workflow.split_once("\n  build:\n").unwrap();
    let (build, _) = build.split_once("\n  source_quality:\n").unwrap();
    let before = build.find("verify-build-source\n").unwrap();
    let compile = build
        .find("cargo build --locked --release --package cockpit-cli")
        .unwrap();
    let sbom = build.find("bind-build-sbom --target").unwrap();
    let seal = build.find("verify-build-source --target").unwrap();
    let upload = build.find("name: ai-cockpit-${{ matrix.target }}").unwrap();
    assert!(before < compile && compile < sbom && sbom < seal && seal < upload);
    let (_, aggregate) = workflow.split_once("\n  aggregate:\n").unwrap();
    let (aggregate, _) = aggregate.split_once("\n  release_policy:\n").unwrap();
    assert!(aggregate.contains("!dist/build-source-*.json"));
    for job in [build, aggregate] {
        assert!(job.contains("VERIFIED_RELEASE_SOURCE_REVISION: ${{ needs.release_preflight.outputs.source_revision }}"));
        assert!(job.contains(
            "VERIFIED_RELEASE_SOURCE_TREE: ${{ needs.release_preflight.outputs.source_tree }}"
        ));
    }
}

#[test]
fn release_matrix_checks_the_existing_supported_targets() {
    let directory = tempfile::tempdir().unwrap();
    let workflow = directory.path().join(".github/workflows/release.yml");
    fs::create_dir_all(workflow.parent().unwrap()).unwrap();
    let original =
        normalized_workflow_fixture(&project_root().join(".github/workflows/release.yml"));
    let (before_smoke, smoke) = original.split_once("\n  smoke_homebrew:\n").unwrap();
    let missing_smoke_target = format!(
        "{before_smoke}\n  smoke_homebrew:\n{}",
        smoke.replacen(
            "target: aarch64-apple-darwin",
            "target: test-placeholder",
            1
        )
    );
    assert_ne!(missing_smoke_target, original);
    let wrong_default = original.replacen("default: x86_64-unknown-linux-gnu", "default: all", 1);
    let wrong_binding = original.replacen(
        "TARGET: ${{ github.event.inputs.target || 'x86_64-unknown-linux-gnu' }}",
        "TARGET: ${{ github.event.inputs.target || 'aarch64-unknown-linux-gnu' }}",
        1,
    );
    assert_ne!(wrong_default, original);
    assert_ne!(wrong_binding, original);
    let duplicate_binding = original.replacen(
        "          TARGET: ${{ github.event.inputs.target || 'x86_64-unknown-linux-gnu' }}",
        "          TARGET: ${{ github.event.inputs.target || 'x86_64-unknown-linux-gnu' }}\n          TARGET: aarch64-unknown-linux-gnu",
        1,
    );
    assert_ne!(duplicate_binding, original);
    for (text, status, diagnostic) in [
        (
            wrong_default,
            1,
            "release gate policy failure: manual upgrade target must default to x86_64-unknown-linux-gnu",
        ),
        (
            wrong_binding,
            1,
            "release gate policy failure: adopter_acceptance must bind the manual upgrade target exactly once using its default",
        ),
        (
            duplicate_binding,
            1,
            "release gate policy failure: adopter_acceptance must bind the manual upgrade target exactly once using its default",
        ),
        (
            missing_smoke_target,
            1,
            format!("release gate policy failure: smoke_homebrew must bind one aarch64-apple-darwin lane to {} and macos-arm64", cockpit_verification::workflow_structure::workflow_profile::PROFILE.platform("aarch64-apple-darwin").runner_image).as_str(),
        ),
        (original.clone(), 0, ""),
        (
            original.replace("tools/cockpit-release.sha256", "tools/unverified.sha256"),
            1,
            "release gate policy failure: each native build must validate and seal its own verified helper",
        ),
        (
            original.replace("target: aarch64-apple-darwin", "target: test-placeholder"),
            1,
            "release gate policy failure: official release matrix must include exactly one target: aarch64-apple-darwin",
        ),
        (
            original.replace(
                "os: ubuntu-24.04-arm\n            target: aarch64-unknown-linux-gnu",
                "os: ubuntu-24.04\n            target: aarch64-unknown-linux-gnu",
            ),
            1,
            "release gate policy failure: official release matrix must bind aarch64-unknown-linux-gnu to ubuntu-24.04-arm and tar.gz",
        ),
        (
            original.replace(
                "target: x86_64-pc-windows-msvc\n            archive: zip",
                "target: x86_64-pc-windows-msvc\n            archive: tar.gz",
            ),
            1,
            "release gate policy failure: official release matrix must bind x86_64-pc-windows-msvc to windows-2025 and zip",
        ),
        (
            original.replace(
                "helper_artifact: macos-x86_64",
                "helper_artifact: macos-arm64",
            ),
            1,
            format!("release gate policy failure: build must bind one aarch64-apple-darwin lane to {} and macos-arm64", cockpit_verification::workflow_structure::workflow_profile::PROFILE.platform("aarch64-apple-darwin").runner_image).as_str(),
        ),
    ] {
        fs::write(&workflow, text).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workflow-source-facts", "--repo"])
            .arg(directory.path())
            .arg("release-matrix")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).trim_end(),
            diagnostic
        );
    }
}

#[test]
fn current_gate_precheck_accepts_source_without_a_legacy_runner_file() {
    let (_temporary, root) = fixture();
    assert!(!root.join("tests/ci/run_repository_gates.py").exists());
    let output = run_policy(&root);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn rust_route_diagnostics_are_required_before_source_policy() {
    let (_temporary, root) = fixture();
    let output = run_policy(&root);
    assert!(output.status.success(), "{output:?}");
    let path = root.join("crates/cockpit-cli/src/local_repository_gates/hosted.rs");
    let original = fs::read_to_string(&path).unwrap();
    let changed = original.replacen("match prepare(", "match prepare_other(", 1);
    assert_ne!(original, changed);
    fs::write(path, changed).unwrap();
    let output = run_policy(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("validate the route before source policy")
    );
}

#[test]
fn hosted_runner_declaration_belongs_to_the_protected_step() {
    let (_temporary, root) = fixture();
    let path = root.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&path).unwrap();
    let (start, end) = workflow_step_bounds(
        &original,
        "Run admitted hosted Work Item verification with the candidate Runtime",
    );
    let protected = &original[start..end];
    let declaration = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER:";
    assert!(protected.contains(declaration));
    assert!(original[end..].contains(declaration));
    let changed = protected.replace(declaration, "UNUSED_CARGO_RUNNER:");
    fs::write(
        path,
        format!("{}{}{}", &original[..start], changed, &original[end..]),
    )
    .unwrap();
    let output = run_policy(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("hosted verifier Cargo runner declaration changed")
    );
}

#[test]
fn workflow_static_policy_rejects_redirected_hosted_cleanup_receipt() {
    policy_rejects_source_mutation(
        ".github/workflows/ci.yml",
        "target/hosted-runtime-worktree-cleanup.json",
        "target/unbound-cleanup.json",
        "hosted worktree cleanup must use the repository-bound Runtime and receipt",
    );
}

#[test]
fn workflow_static_policy_rejects_route_controller_source_drift() {
    for (from, to) in [
        (
            "ref: ${{ github.workflow_sha }}
          path: target/route-controller-source",
            "ref: ${{ github.sha }}
          path: target/route-controller-source",
        ),
        (
            "if: steps.route_controller_source.outputs.commit == github.workflow_sha",
            "if: true",
        ),
        (
            "$GITHUB_WORKSPACE/target/route-controller-source/tests/ci/gate-plan-artifact/Cargo.toml",
            "$GITHUB_WORKSPACE/tests/ci/gate-plan-artifact/Cargo.toml",
        ),
    ] {
        policy_rejects_source_mutation(
            ".github/workflows/ci.yml",
            from,
            to,
            "route controller must compile the workflow checkout",
        );
    }
}

#[test]
fn release_verify_stage_keeps_the_workflow_bound_rust_driver_and_propagates_failure() {
    let (_temporary, root) = fixture();
    let relative = ".github/workflows/release.yml";
    let path = root.join(relative);
    let mut source = fs::read_to_string(&path).unwrap();
    let (start, end) =
        workflow_step_bounds(&source, "Verify manifest, checksums, and archive members");
    let original = &source[start..end];
    let replacement = original.replace(
        "RELEASE_VERIFY_WORKFLOW_CHECKOUT: ${{ needs.release_preflight.outputs.staged_driver_workflow_revision }}",
        "RELEASE_VERIFY_WORKFLOW_CHECKOUT: ${{ github.workflow_sha }}",
    );
    assert_ne!(original, replacement);
    source.replace_range(start..end, &replacement);
    fs::write(path, source).unwrap();
    assert_static_policy_rejection(
        &root,
        relative,
        "release candidate verification must use the workflow-bound Rust driver",
    );
    StaticFixtureStep::ReleaseCandidateVerification.assert_rejects_ignored_failure();
}
