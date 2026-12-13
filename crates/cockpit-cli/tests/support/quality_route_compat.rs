use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[path = "../../src/ci_quality_route/dispatch.rs"]
mod native_dispatch;

fn native_hosted_bindings() {
    use native_dispatch::{
        contract_gate_command, hosted_gate_command, hosted_verification_repository,
    };

    let repo = Path::new("fixture-repo");
    let runtime = repo.join("target/release/ai-cockpit");
    let checker = repo.join("target/release/cockpit-runtime-shadow-policy");
    let contract = repo.join(".ai/work-items/active/example.json");
    let resolve = |_: &Path, _: &Path| panic!("not an admitted active route");
    assert!(hosted_verification_repository(repo, "ordinary", true, resolve).is_err());
    let ordinary = hosted_verification_repository(repo, "ordinary", false, resolve).unwrap();
    let args = |command: &Command| {
        command
            .get_args()
            .map(|arg| arg.to_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let command = hosted_gate_command(repo, &runtime, &ordinary, &checker, "digest", false);
    let ordinary_args = args(&command);
    assert_eq!(command.get_program(), runtime.as_os_str());
    assert_eq!(command.get_current_dir(), Some(repo));
    assert_eq!(
        &ordinary_args[..3],
        ["__repository-gate-execute", "--hosted-session", "--repo"]
    );
    for (option, value) in [
        ("--manifest", "tests/ci/repository_gate_manifest.json"),
        ("--route-receipt", "target/quality-route.json"),
        ("--report", "target/repository-gates.json"),
    ] {
        assert!(ordinary_args.windows(2).any(|pair| pair == [option, value]));
    }
    assert!(
        !ordinary_args
            .iter()
            .any(|arg| arg == "--contract-gate-report")
    );
    let attached = hosted_gate_command(repo, &runtime, &ordinary, &checker, "digest", true);
    let mut expected = ordinary_args;
    expected.extend(
        [
            "--contract-gate-report",
            "target/rust-contract-quality-gate.json",
        ]
        .map(str::to_owned),
    );
    assert_eq!(args(&attached), expected);

    let typed_gate = contract_gate_command(&runtime, repo, &contract, "pull_request", "base");
    let typed_args = args(&typed_gate);
    assert_eq!(typed_gate.get_program(), runtime.as_os_str());
    assert_eq!(typed_args[0], "gate");
    assert!(
        typed_args
            .windows(2)
            .any(|pair| pair == ["--runner", "hosted"])
    );
    assert!(
        typed_args.ends_with(&[
            "--report".to_owned(),
            repo.join("target/rust-contract-quality-gate.json")
                .to_str()
                .unwrap()
                .to_owned()
        ])
    );
}

fn workflow_sources(root: &Path) {
    let ci_workflow = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
    let release_workflow = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let resolver =
        fs::read_to_string(root.join("crates/cockpit-cli/src/work_item_selection.rs")).unwrap();
    let release_resolver =
        fs::read_to_string(root.join("crates/cockpit-cli/src/work_item_selection/release.rs"))
            .unwrap();
    let route_dispatch = ci_workflow
        .split_once("name: Execute the dynamic quality route")
        .unwrap()
        .1
        .split_once("\n      - name:")
        .unwrap()
        .0;

    assert!(route_dispatch.contains(r#""$ROUTE_SELECTOR_CONTROL" execute-route"#));
    assert!(!route_dispatch.contains("tests/ci/quality_route.py"));
    let ci_route =
        fs::read_to_string(root.join("crates/cockpit-cli/src/ci_quality_route.rs")).unwrap();
    let dispatch =
        fs::read_to_string(root.join("crates/cockpit-cli/src/ci_quality_route/dispatch.rs"))
            .unwrap();
    native_hosted_bindings();
    assert!(dispatch.contains("--route-receipt"));
    assert!(ci_workflow.contains("tests/ci/repository_gate_manifest.json"));
    assert!(!ci_workflow.contains("--command"));
    assert!(ci_workflow.contains("PR_HEAD_REF"));
    assert!(ci_workflow.contains("PR_URL"));
    assert!(ci_workflow.contains("CI_QUALITY_EVENT_PATH: ${{ github.event_path }}"));
    assert!(ci_workflow.contains("PR_HEAD_SHA: ${{ github.event.pull_request.head.sha }}"));
    assert!(ci_workflow.contains("PR_BASE_SHA: ${{ github.event.pull_request.base.sha }}"));
    assert!(ci_workflow.contains(r#"exec "$CI_QUALITY_REVISION_BINDER" --quality"#));
    assert!(ci_workflow.contains(
        "CI_QUALITY_REVISION_BINDER: ${{ steps.quality_tools.outputs.revision_binder }}"
    ));
    assert!(!ci_workflow.contains("testedParents[0] -ne $expectedBase"));
    assert!(ci_workflow.contains("--test revision_binding"));
    assert!(ci_workflow.contains("windows-ci-build/debug/cockpit-ci-revision-binding.exe"));
    assert!(ci_workflow.contains("${{ steps.route_selector.outputs.controller }}"));
    let selector =
        fs::read_to_string(root.join("tests/ci/gate-plan-artifact/src/select_route.rs")).unwrap();
    assert!(selector.contains("__resolve-work-item"));
    assert!(resolver.contains("resourceContext"));
    assert!(resolver.contains("work_item_contract_ambiguous"));
    assert!(release_resolver.contains("work_item_id_required"));
    assert!(!ci_workflow.contains("EVENT_BEFORE"));
    assert!(ci_workflow.contains("  push:\n    branches:\n      - main"));
    let release_route = fs::read_to_string(
        root.join("crates/cockpit-cli/src/release_plan_resolution/preflight.rs"),
    )
    .unwrap();
    assert!(release_route.contains(r#""--stage", "release""#));
    assert!(!release_route.contains(r#""--profile""#));
    assert!(ci_workflow.contains("target/quality-route.json"));
    assert!(ci_workflow.contains("gate"));
    assert!(ci_workflow.contains("__ci-quality-route evaluate-contract"));
    assert!(dispatch.contains(r#""--runner", "hosted""#));
    assert!(ci_workflow.contains("target/rust-contract-quality-gate.json"));
    assert!(dispatch.contains("--contract-gate-report"));
    let gate_step = ci_workflow
        .split_once("name: run repository gates exactly once")
        .unwrap()
        .1
        .split_once("\n      - name:")
        .unwrap()
        .0;
    assert_eq!(
        gate_step
            .matches("target/release/ai-cockpit __ci-quality-route run-hosted-gates")
            .count(),
        1
    );
    assert!(dispatch.contains(r#"["--route-receipt", "target/quality-route.json"]"#));
    assert!(dispatch.contains(r#".arg("--contract-gate-report")"#));
    assert!(dispatch.contains(r#".arg("target/rust-contract-quality-gate.json")"#));
    assert!(dispatch.contains("if has_contract"));
    assert!(!gate_step.contains("run_repository_gates.py"));
    assert!(release_workflow.contains("target/release-quality-route.json"));
    assert!(
        release_workflow
            .contains("target/release/ai-cockpit __release-source-quality-preflight plan-route")
    );
    assert!(!release_workflow.contains("python3 tests/ci/quality_route.py"));
    assert!(release_workflow.contains("release_input_preflight:"));
    assert!(release_workflow.contains("work_item_id:"));
    assert!(release_workflow.contains("contract_path:"));
    assert!(release_workflow.contains("release-input-preflight"));
    let release_preflight =
        fs::read_to_string(root.join("tests/ci/gate-plan-artifact/src/release_preflight.rs"))
            .unwrap();
    assert!(
        release_workflow
            .contains("--bin cockpit-ci-verify-release-helper -- resolve-release-work-item")
    );
    assert!(release_preflight.contains("__resolve-work-item"));
    assert!(release_resolver.contains("work_item_id_required"));
    assert!(resolver.contains(
        "no active or exact archived Contract is explicitly bound to this event identity"
    ));
    assert!(release_workflow.contains("dispatch-staged upgrade resolve-pair"));
    let staged_pair = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/staged_attempt_artifact.rs"),
    )
    .unwrap();
    assert!(staged_pair.contains("manual to_tag does not match staged candidate identity"));
    assert!(ci_workflow.contains("name: workspace-package-coverage"));
    assert!(ci_workflow.contains(
        "name: Bind source and tested revisions; validate the shared typed quality route"
    ));
    assert!(!ci_workflow.contains("steps.quality_route.outputs.profile"));
    assert!(!ci_workflow.contains("ROUTE_PROFILE:"));
    assert!(ci_workflow.contains("if: steps.quality_route.outputs.contract_path != ''"));
    assert!(
        ci_workflow.contains("if: always() && steps.quality_route.outputs.contract_path != ''")
    );
    let hosted_step = ci_workflow
        .split_once("name: Run admitted hosted Work Item verification with the candidate Runtime")
        .unwrap()
        .1
        .split_once("name: Evaluate Rust Contract-aware quality gate")
        .unwrap()
        .0;
    assert!(hosted_step.contains("if: steps.quality_route.outputs.lane == 'active'"));
    assert!(!hosted_step.contains("if: steps.quality_route.outputs.contract_path != ''"));
    assert!(ci_workflow.contains("if: always() && steps.quality_route.outputs.lane == 'active'"));
    assert!(!ci_workflow.contains("name: Plan the initial typed repository quality route"));
    assert!(!ci_workflow.contains("name: Finalize the typed repository quality route"));
    assert!(!ci_workflow.contains("target/quality-route-initial.json"));
    assert!(ci_workflow.contains("name: verify workspace package coverage receipt"));
    assert!(
        ci_workflow
            .contains("if: steps.workspace_coverage.outputs.workspace_coverage_verified == 'true'")
    );
    let bound_route = ci_workflow
        .find("name: Bind source and tested revisions; validate the shared typed quality route")
        .expect("name: Bind source and tested revisions; validate the shared typed quality route");
    let digest_verification = ci_workflow
        .find("name: Verify the route plan is stable across jobs")
        .expect("name: Verify the route plan is stable across jobs");
    let runtime_shadow = ci_workflow
        .find("name: verify immutable Runtime shadow")
        .expect("name: verify immutable Runtime shadow");
    let rust_gate = ci_workflow
        .find("name: Evaluate Rust Contract-aware quality gate")
        .expect("name: Evaluate Rust Contract-aware quality gate");
    let gate_execution = ci_workflow
        .find("name: run repository gates exactly once")
        .expect("name: run repository gates exactly once");
    assert!(
        bound_route < digest_verification
            && digest_verification < runtime_shadow
            && runtime_shadow < rust_gate
            && rust_gate < gate_execution
    );
    assert!(ci_workflow.contains("target/release/ai-cockpit"));
    assert!(!ci_workflow.contains("--rust-bin target/ai-cockpit"));
    assert!(!route_dispatch.contains("target/ai-cockpit gate-plan"));
    assert!(ci_workflow.contains("name: ci-gate-plan-tool"));
    let artifact_start = ci_workflow
        .find("name: Record the runtime shadow policy checksum")
        .expect("name: Record the runtime shadow policy checksum");
    let upload_start = ci_workflow
        .find("name: Upload the shared Rust gate-plan tool")
        .expect("name: Upload the shared Rust gate-plan tool");
    let extract_start = ci_workflow
        .find("name: Extract the exact shared gate-plan files")
        .expect("name: Extract the exact shared gate-plan files");
    assert!(
        artifact_start < upload_start
            && upload_start < extract_start
            && extract_start < bound_route
    );
    let artifact_upload = &ci_workflow[upload_start..extract_start];
    assert!(artifact_upload.contains("target/release/cockpit-runtime-shadow-policy\n"));
    assert!(artifact_upload.contains("target/release/cockpit-runtime-shadow-policy.sha256\n"));
    assert!(artifact_upload.contains("digest-mismatch: error"));
    let artifact_extract = &ci_workflow[extract_start..bound_route];
    assert!(artifact_extract.contains("id: quality_tools"));
    assert!(artifact_upload.contains("ref: ${{ github.workflow_sha }}"));
    assert!(artifact_upload.contains("target/quality-workflow-source/tests/ci/workflow-tools.rs"));
    assert!(artifact_extract.contains(r#""$RUNNER_TEMP/ci-workflow-tools" quality-tools"#));
    let native = fs::read_to_string(root.join("tests/ci/workflow-tools.rs")).unwrap();
    assert!(native.contains("&[\"cockpit-gate-plan-artifact\", \"cockpit-ci-revision-binding\"]"));
    assert!(ci_route.contains("target/release/cockpit-runtime-shadow-policy.sha256"));
    assert!(dispatch.contains(".arg(\"--runtime-shadow-policy-bin\")"));
    let planning_step = release_workflow
        .split_once("name: Plan the full release quality route")
        .unwrap()
        .1
        .split_once("\n      - ")
        .unwrap()
        .0;
    assert!(
        planning_step.contains(
            "RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}"
        )
    );
    assert!(planning_step.lines().any(|line| line.trim_start()
        == "run: target/release/ai-cockpit __release-source-quality-preflight plan-route"));
    let native_release_planner = release_route
        .split_once("fn gate_plan(")
        .unwrap()
        .1
        .split_once("\nfn status_code(")
        .unwrap()
        .0;
    assert!(native_release_planner.contains("Command::new(std::env::current_exe()?)"));
    assert!(native_release_planner.contains(r#".arg("gate-plan")"#));
    assert!(native_release_planner.contains(r#".arg(source.join(MANIFEST))"#));
}

fn manifest_and_classification(manifest_path: &Path, workspace: &Path) {
    use cockpit_verification::gate_plan::{
        GatePlanInput, list_gate_profile, load_manifest, plan_gate_route, plan_legacy_gate_route,
    };

    let manifest_bytes = fs::read(manifest_path).unwrap();
    let manifest: Value = serde_json::from_slice(&manifest_bytes).unwrap();
    let loaded = load_manifest(&manifest_bytes).unwrap();
    let pre_push = loaded
        .pre_push_regressions
        .iter()
        .find(|check| check.id == "ci_registered_quality_route_pre_push")
        .expect("hosted routing must also have a pre-push regression");
    assert_eq!(
        pre_push.arguments(),
        [
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "gate_plan",
            "--",
            "--exact",
            "registered_quality_route_regression",
        ]
    );
    assert!(
        pre_push
            .impact_inputs
            .iter()
            .any(|input| input == "crates/cockpit-cli/src/ci_quality_route/**")
    );
    assert!(pre_push.impact_inputs.iter().all(|input| input != "**"));
    let selected = |path| {
        pre_push.impact_inputs.iter().any(|input| {
            cockpit_core::authorized_scope::path_membership(input, path).proven() != Some(false)
        })
    };
    for path in [
        "rust-toolchain.toml",
        "tests/ci/workflow-tools.rs",
        "tests/ci/workflow-tools/mac_parallel.rs",
        "tests/ci/workflow-tools/mac_rust_tools.rs",
    ] {
        assert!(selected(path), "unselected: {path}");
    }
    for path in [
        "rust-toolchain.toml.example",
        "tests/ci/workflow-tools-other/unrelated.rs",
        "docs/reference/platform-installation.md",
    ] {
        assert!(!selected(path), "unexpected: {path}");
    }
    assert_eq!(manifest["schemaVersion"], 3);
    assert!(manifest.get("profileOrder").is_none());
    let malformed = workspace.join("invalid-manifest.json");
    for (change, expected) in [
        ("covers", "non-empty list"),
        ("order", "gate ids must be sorted and unique"),
        ("duplicate", "gate ids must be sorted and unique"),
        ("cycle", "acyclic"),
    ] {
        let mut candidate = manifest.clone();
        let gates = candidate["gates"].as_array_mut().unwrap();
        match change {
            "covers" => gates[0]["covers"] = json!([]),
            "order" => gates.swap(0, 1),
            "duplicate" => {
                let mut duplicate = gates[0].clone();
                duplicate["command"] = json!(["true"]);
                gates.insert(1, duplicate);
            }
            "cycle" => {
                let (first, second) = (gates[0]["id"].clone(), gates[1]["id"].clone());
                gates[0]["dependsOn"] = json!([second]);
                gates[1]["dependsOn"] = json!([first]);
            }
            _ => unreachable!(),
        }
        fs::write(&malformed, serde_json::to_vec(&candidate).unwrap()).unwrap();
        let error = load_manifest(&fs::read(&malformed).unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.to_lowercase().contains(expected), "{change}: {error}");
        if matches!(change, "order" | "duplicate") {
            assert!(
                error.ends_with("gate IDs must be sorted and unique"),
                "{error}"
            );
        }
    }
    let historical_manifest = json!({
        "schemaVersion": 2,
        "profileOrder": ["light", "standard", "strict"],
        "unknownProfile": "strict",
        "pathProfiles": {
            "light": ["docs/**", "README*", "LICENSE"],
            "standard": ["crates/**", "examples/**", "tests/**"],
            "strict": [".ai/**", ".gitattributes", ".github/**", ".gitignore", "AGENTS.md", "Cargo.lock", "Cargo.toml", "tests/ci/**", "tests/release/**"]
        },
        "stageFloors": {"merge": "strict", "pre_ci": "light", "pull_request": "light", "release": "strict", "task": "light"},
        "releaseOwnedPatterns": [".gitattributes", ".github/workflows/release.yml", "Cargo.lock", "tests/release/**"],
        "gates": [
            {"category": "fixture", "id": "legacy_docs", "command": ["git", "--version"], "minimumProfile": "light"},
            {"category": "fixture", "id": "legacy_release", "command": ["git", "status"], "minimumProfile": "strict"}
        ]
    });
    let historical_bytes = serde_json::to_vec(&historical_manifest).unwrap();
    let historical_manifest = load_manifest(&historical_bytes).unwrap();
    let input = |paths: &[&str], risk: &str, stage: &str| GatePlanInput {
        base_revision: "a".repeat(40),
        head_revision: "b".repeat(40),
        stage: stage.into(),
        risk: risk.into(),
        changed_paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        manifest_digest: cockpit_core::Digest::sha256_bytes(&historical_bytes).to_string(),
        ..GatePlanInput::default()
    };
    for (paths, risk, stage, expected) in [
        (
            &["docs/release/distribution.md"][..],
            "normal",
            "pull_request",
            "light",
        ),
        (
            &["crates/cockpit-cli/src/main.rs"],
            "normal",
            "pull_request",
            "standard",
        ),
        (
            &[".github/workflows/release.yml"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["tests/release/fixtures/manifest-valid.json"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["docs/release/distribution.md", "Cargo.lock"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["unclassified/new-surface.xyz"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["docs/release/distribution.md"],
            "high",
            "pull_request",
            "strict",
        ),
        (
            &["docs/release/distribution.md"],
            "normal",
            "release",
            "strict",
        ),
        (
            &[
                "docs/work-items/WI-865.md",
                ".ai/project/profile-policy.json",
            ],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["docs/work-items/WI-865.md", ".ai/evidence/reuse/index.json"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &[".ai/work-items/active/WI-865.contract.json"],
            "normal",
            "pull_request",
            "strict",
        ),
    ] {
        let input = input(paths, risk, stage);
        assert_eq!(
            plan_gate_route(&historical_manifest, &input)
                .unwrap()
                .selected_profile,
            expected,
            "{paths:?}"
        );
        if risk == "normal" {
            let historical = plan_legacy_gate_route(&historical_manifest, &input)
                .unwrap()
                .unwrap();
            assert_eq!(historical.selected_profile, expected, "{paths:?}");
        }
    }
    let generated = [
        "docs/work-items/WI-865-closed-work-item-docs-promotion.md",
        ".ai/work-items/active/WI-865-closed-work-item-docs-promotion.contract.json",
        ".ai/evidence/WI-865-closed-work-item-docs-promotion.verification.json",
        ".ai/decisions/observer-snapshot.json",
    ];
    let input = input(&generated, "normal", "pull_request");
    let legacy = plan_legacy_gate_route(&historical_manifest, &input)
        .unwrap()
        .unwrap();
    assert_eq!(legacy.selected_profile, "light");
    assert!(
        legacy
            .path_decisions
            .iter()
            .all(|row| row.profile == "light")
    );
    let current = plan_gate_route(&historical_manifest, &input).unwrap();
    let (_, gates, order) = list_gate_profile(&historical_manifest, "strict").unwrap();
    assert_eq!(current.selected_profile, "strict");
    assert_eq!(current.required_gate_ids, gates);
    assert_eq!(current.execution_order, order);
}

fn current_receipts(manifest_path: &Path, repository: &Path) {
    let git = |args: &[&str]| super::git(repository, args);
    git(&["init", "-q"]);
    git(&["config", "user.name", "Quality Route Fixture"]);
    git(&["config", "user.email", "route@example.invalid"]);
    fs::create_dir(repository.join("docs")).unwrap();
    fs::write(repository.join("docs/readme.md"), "before\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(repository.join("docs/readme.md"), "after\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "head"]);
    let head = git(&["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(repository.join(".git/info/exclude"), "/target/\n").unwrap();
    let target = repository.join("target");
    fs::create_dir(&target).unwrap();
    let native_manifest = target.join("quality-manifest.json");
    fs::copy(manifest_path, &native_manifest).unwrap();
    let native_receipt = target.join("quality-route.json");
    let native_route = |verify: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["gate-plan", "--repo"])
            .arg(repository)
            .arg("--manifest")
            .arg(&native_manifest)
            .arg("--receipt")
            .arg(&native_receipt)
            .env_remove("AI_COCKPIT_RETURN_VALIDATED_GATE_PLAN");
        if verify {
            command.arg("--validate-receipt");
        } else {
            command.args(["--base", &base, "--head", &head, "--stage", "pull_request"]);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let ordinary = native_route(false);
    assert_eq!(ordinary["schemaVersion"], 2);
    assert!(ordinary.get("selectedProfile").is_none());
    assert!(ordinary.get("requestedProfile").is_none());
    assert_eq!(ordinary["changedPaths"], json!(["docs/readme.md"]));
    let manifest_digest = cockpit_core::Digest::sha256_bytes(&fs::read(&native_manifest).unwrap());
    assert_eq!(ordinary["manifestDigest"], manifest_digest.to_string());
    assert_eq!(native_route(true), ordinary);
    fs::create_dir_all(repository.join(".ai/evidence/reuse")).unwrap();
    fs::write(repository.join(".ai/evidence/reuse/index.json"), "{}\n").unwrap();
    let refreshed = native_route(false);
    assert_eq!(refreshed["schemaVersion"], 2);
    assert!(refreshed.get("selectedProfile").is_none());
    assert_ne!(refreshed["receiptDigest"], ordinary["receiptDigest"]);
    assert!(
        refreshed["changedPaths"]
            .as_array()
            .unwrap()
            .contains(&json!(".ai/evidence/reuse/index.json"))
    );
    assert_eq!(native_route(true), refreshed);
}

pub(super) fn run(root: &Path) {
    let root = root.canonicalize().unwrap();
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    let temp = tempfile::tempdir().unwrap();
    let repository = temp.path().join("repository");
    fs::create_dir(&repository).unwrap();
    manifest_and_classification(&manifest, temp.path());
    current_receipts(&manifest, &repository);
    workflow_sources(&root);
}
