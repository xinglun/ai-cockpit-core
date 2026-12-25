#[path = "support/native_fixture.rs"]
mod native_fixture;

#[path = "support/legacy_initialized_merge.rs"]
mod legacy_initialized_merge;

#[path = "support/legacy_manifest_process.rs"]
mod legacy_manifest_process;

#[cfg(target_os = "linux")]
#[path = "support/cross_wi_acceptance_fixture.rs"]
mod cross_wi_acceptance_fixture;

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const CONTRACT: &str = ".ai/work-items/active/WI-CI-FIX.contract.json";

struct Fixture {
    directory: tempfile::TempDir,
    repository: PathBuf,
    #[cfg(target_os = "linux")]
    source: PathBuf,
    base: String,
    head: String,
}

fn run(command: &mut Command) -> Output {
    command.output().expect("run fixture command")
}

fn checked(command: &mut Command) -> Output {
    let output = run(command);
    assert!(output.status.success(), "{output:?}");
    output
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let repository = directory.path().join("repo");
        fs::create_dir_all(repository.join("docs")).unwrap();
        let git = |args: &[&str]| {
            let output = checked(Command::new("git").current_dir(&repository).args(args));
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Gate Runner Test"]);
        git(&["config", "user.email", "gate@example.invalid"]);
        let doc = repository.join("docs/readme.md");
        fs::write(&doc, "before\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "base"]);
        let base = git(&["rev-parse", "HEAD"]);
        fs::write(doc, "after\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "head"]);
        let head = git(&["rev-parse", "HEAD"]);
        fs::write(repository.join(".git/info/exclude"), "/target/\n").unwrap();
        Self {
            directory,
            repository,
            base,
            head,
            #[cfg(target_os = "linux")]
            source: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ci"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn gate_process(&self) -> PathBuf {
        native_fixture::compile(
            self.directory.path(),
            "gate-process",
            include_str!("support/gate_process_fixture.rs"),
        )
    }

    fn manifest(&self, name: &str, gates: Value) -> PathBuf {
        let path = self.repository.join("target").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_json(
            &path,
            &json!({
                "schemaVersion": 2, "profileOrder": ["light", "standard", "strict"],
                "unknownProfile": "strict",
                "pathProfiles": {"light": ["docs/**"], "standard": ["src/**"], "strict": [".github/**"]},
                "releaseOwnedPatterns": ["release/**"],
                "stageFloors": {"task": "light", "pre_ci": "light", "pull_request": "light", "merge": "strict", "release": "strict"},
                "gates": gates,
            }),
        );
        path
    }

    fn repository_manifest(&self, name: &str, gates: Value) -> PathBuf {
        let directory = self.repository.join("tests/ci");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join(name);
        write_json(
            &path,
            &json!({
                "schemaVersion": 2, "profileOrder": ["light", "standard", "strict"],
                "unknownProfile": "strict",
                "pathProfiles": {"light": ["docs/**"], "standard": ["src/**"], "strict": [".github/**"]},
                "releaseOwnedPatterns": ["release/**"],
                "stageFloors": {"task": "light", "pre_ci": "light", "pull_request": "light", "merge": "strict", "release": "strict"},
                "gates": gates,
            }),
        );
        path
    }

    fn route(&self, manifest: &Path, report: &str, contract: Option<&str>) -> PathBuf {
        self.plan_stage(manifest, report, "pull_request", contract)
    }

    fn plan_stage(
        &self,
        manifest: &Path,
        report: &str,
        stage: &str,
        contract: Option<&str>,
    ) -> PathBuf {
        let path = self.repository.join("target").join(report);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["gate-plan", "--repo"])
            .arg(&self.repository)
            .arg("--manifest")
            .arg(manifest)
            .args(["--base", &self.base, "--head", &self.head, "--stage", stage])
            .arg("--receipt")
            .arg(&path);
        if let Some(contract) = contract {
            command.args(["--contract", contract]);
        }
        checked(&mut command);
        path
    }

    #[cfg(target_os = "linux")]
    fn hosted_runner(&self, manifest: &Path, route: &Path, report: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["__repository-gate-execute", "--hosted-session", "--repo"])
            .arg(&self.repository)
            .arg("--manifest")
            .arg(manifest)
            .arg("--route-receipt")
            .arg(route)
            .arg("--report")
            .arg(report)
            .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
            .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
            .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION");
        command
    }

    fn register_ordinary_pr_manifest(&mut self, manifest: &Path) {
        let mut definition = read_json(manifest);
        definition["stageFloors"]["merge"] = definition["stageFloors"]["pull_request"].clone();
        write_json(manifest, &definition);
        let git = |args: &[&str]| {
            let output = checked(Command::new("git").current_dir(&self.repository).args(args));
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["add", "tests/ci/repository_gate_manifest.json"]);
        git(&["commit", "-qm", "register ordinary fixture gates"]);
        self.head = git(&["rev-parse", "HEAD"]);
    }

    #[cfg(target_os = "linux")]
    fn ordinary_pr_execution_route(&self, _manifest: &Path, pr_route: &Path) -> PathBuf {
        pr_route.to_path_buf()
    }

    #[cfg(not(target_os = "linux"))]
    fn ordinary_pr_execution_route(&self, manifest: &Path, pr_route: &Path) -> PathBuf {
        let local_route = self.plan_stage(manifest, "local-ordinary-route.json", "merge", None);
        let pr = read_json(pr_route);
        let local = read_json(&local_route);
        assert_eq!(pr["stage"], "pull_request");
        assert_eq!(local["stage"], "merge");
        for field in [
            "baseRevision",
            "headRevision",
            "changedPaths",
            "manifestDigest",
            "contractPath",
            "contractDigest",
            "selectedProfile",
            "requiredGateIds",
            "executionOrder",
        ] {
            assert_eq!(
                pr[field], local[field],
                "ordinary fixture route differs on {field}"
            );
        }
        local_route
    }

    fn local_merge_runner(&self, manifest: &Path, route: &Path, report: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["local-gates", "--repo"])
            .arg(&self.repository)
            .arg("--manifest")
            .arg(manifest)
            .args(["--base", &self.base, "--stage", "merge", "--route-receipt"])
            .arg(route)
            .arg("--report")
            .arg(report)
            .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
            .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
            .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION");
        command
    }

    fn execute_ordinary_pr(&self, manifest: &Path, route: &Path, report: &Path) -> Output {
        #[cfg(target_os = "linux")]
        {
            run(&mut self.hosted_runner(manifest, route, report))
        }
        #[cfg(not(target_os = "linux"))]
        {
            run(self
                .local_merge_runner(manifest, route, report)
                .args(["--timeout-seconds", "30"]))
        }
    }
}

fn assert_ordinary_pr_result(route: &Path, report: &Path) {
    let passed = read_json(report);
    assert_eq!(passed["state"], "passed");
    assert_eq!(
        passed["route"]["receiptDigest"],
        read_json(route)["receiptDigest"]
    );
    assert_eq!(passed["launchedGateIds"], json!(["fixture_true"]));
    assert_eq!(passed["gates"].as_array().unwrap().len(), 1);
    assert_eq!(passed["gates"][0]["id"], "fixture_true");
}

#[test]
#[ignore = "subprocess fixture"]
fn manifest_ordinary_pr_gate() {
    let execution_stage = if cfg!(target_os = "linux") {
        "pull_request"
    } else {
        "merge"
    };
    assert_eq!(env::var("AI_COCKPIT_GATE_STAGE").unwrap(), execution_stage);
    assert_eq!(env::var("AI_COCKPIT_GATE_ID").unwrap(), "fixture_true");
    fs::write("target/ordinary-pr.observed", b"fixture_true").unwrap();
}

fn check_selected_ordinary_pr_fixture() {
    let mut fixture = Fixture::new();
    let command = ordinary_manifest_command("manifest_ordinary_pr_gate");
    let gates = json!([{
        "category": "fixture", "command": command, "id": "fixture_true", "minimumProfile": "light"
    }]);
    let selected = fixture.manifest("manifest.json", gates.clone());
    let registered = fixture.repository_manifest("repository_gate_manifest.json", gates);
    fixture.register_ordinary_pr_manifest(&registered);
    fs::copy(&registered, &selected).unwrap();
    let selected_bytes = fs::read(&selected).unwrap();
    let git = |args: &[&str]| {
        let output = checked(
            Command::new("git")
                .current_dir(&fixture.repository)
                .args(args),
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    fixture.base = fixture.head.clone();
    fs::write(fixture.repository.join("docs/readme.md"), "ordinary PR\n").unwrap();
    git(&["add", "docs/readme.md"]);
    git(&["commit", "-qm", "update fixture documentation"]);
    fixture.head = git(&["rev-parse", "HEAD"]);

    let route = fixture.route(&selected, "route.json", None);
    let plan = read_json(&route);
    assert_eq!(plan["stage"], "pull_request");
    assert_eq!(plan["changedPaths"], json!(["docs/readme.md"]));
    assert_eq!(
        plan["manifestDigest"],
        cockpit_core::Digest::sha256_bytes(&selected_bytes).to_string()
    );
    let report = fixture.repository.join("target/ordinary-pr-report.json");
    let execution_route = fixture.ordinary_pr_execution_route(&registered, &route);
    let output = fixture.execute_ordinary_pr(&registered, &execution_route, &report);
    assert!(output.status.success(), "{output:?}");
    assert_ordinary_pr_result(&execution_route, &report);
    assert_eq!(read_json(&report)["gates"][0]["command"], command);
    assert_eq!(
        fs::read(fixture.repository.join("target/ordinary-pr.observed")).unwrap(),
        b"fixture_true"
    );

    let changed_manifest = fixture.repository.join("target/revised-manifest.json");
    let mut revised = read_json(&selected);
    revised["gates"][0]["covers"] = json!(["revised-ordinary-check"]);
    write_json(&changed_manifest, &revised);
    let other_pr = fixture.route(&changed_manifest, "revised-pr.json", None);
    let other = fixture.ordinary_pr_execution_route(&changed_manifest, &other_pr);
    fs::remove_file(fixture.repository.join("target/ordinary-pr.observed")).unwrap();
    let rejected_report = fixture
        .repository
        .join("target/mismatched-manifest-report.json");
    let output = fixture.execute_ordinary_pr(&registered, &other, &rejected_report);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let rejected = read_json(&rejected_report);
    assert_eq!(rejected["failurePhase"], "preflight");
    assert_eq!(rejected["launchedGateIds"], json!([]));
    assert!(
        !fixture
            .repository
            .join("target/ordinary-pr.observed")
            .exists()
    );
}

#[test]
#[ignore = "subprocess fixture"]
fn manifest_pr_precheck_fails() {
    std::process::exit(23);
}

#[test]
#[ignore = "subprocess fixture"]
fn manifest_pr_dependent_started() {
    fs::write("target/expensive-launched", b"").unwrap();
}

#[test]
fn legacy_preflight_binds_routes_and_blocks_invalid_inputs_before_launch() {
    check_selected_ordinary_pr_fixture();
    let mut stale_fixture = Fixture::new();
    let registered = stale_fixture.repository_manifest("repository_gate_manifest.json", json!([{
        "category": "fixture", "command": ["true"], "id": "fixture_true", "minimumProfile": "light"
    }]));
    stale_fixture.register_ordinary_pr_manifest(&registered);
    let stale_route = stale_fixture.route(&registered, "stale-route.json", None);
    let stale_execution_route =
        stale_fixture.ordinary_pr_execution_route(&registered, &stale_route);
    fs::write(
        stale_fixture.repository.join("docs/new-note.md"),
        "new document\n",
    )
    .unwrap();
    let stale_report = stale_fixture
        .repository
        .join("target/stale-route-report.json");
    let output =
        stale_fixture.execute_ordinary_pr(&registered, &stale_execution_route, &stale_report);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stale = read_json(&stale_report);
    assert_eq!(stale["failurePhase"], "preflight");
    assert_eq!(stale["launchedGateIds"], json!([]));
    let changed_checkout_diagnostic = if cfg!(target_os = "linux") {
        "does not match current repository facts"
    } else {
        "requires a clean committed worktree"
    };
    let stale_diagnostic = if cfg!(target_os = "linux") {
        &stale["failureMessage"]
    } else {
        &stale["failureRoots"][0]["detail"]
    };
    assert!(
        stale_diagnostic
            .as_str()
            .is_some_and(|message| message.contains(changed_checkout_diagnostic)),
        "{stale}"
    );

    let mut barrier_fixture = Fixture::new();
    let marker = barrier_fixture.repository.join("target/expensive-launched");
    let barrier = barrier_fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category": "ci", "id": "ci_repository_prechecks", "minimumProfile": "light",
             "command": ordinary_manifest_command("manifest_pr_precheck_fails")},
            {"category": "workspace", "id": "workspace_expensive", "minimumProfile": "light",
             "dependsOn": ["ci_repository_prechecks"],
             "command": ordinary_manifest_command("manifest_pr_dependent_started")},
        ]),
    );
    barrier_fixture.register_ordinary_pr_manifest(&barrier);
    let barrier_route = barrier_fixture.route(&barrier, "barrier-route.json", None);
    let barrier_execution_route =
        barrier_fixture.ordinary_pr_execution_route(&barrier, &barrier_route);
    let barrier_report = barrier_fixture
        .repository
        .join("target/barrier-report.json");
    write_json(
        &barrier_report,
        &json!({"state":"passed", "launchedGateIds":["workspace_expensive"]}),
    );
    let output =
        barrier_fixture.execute_ordinary_pr(&barrier, &barrier_execution_route, &barrier_report);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let blocked = read_json(&barrier_report);
    let executed_plan = read_json(&barrier_execution_route);
    assert_eq!(
        blocked["route"]["receiptDigest"],
        executed_plan["receiptDigest"]
    );
    assert_eq!(blocked["executionOrder"], executed_plan["executionOrder"]);
    assert_eq!(
        blocked["launchedGateIds"],
        json!(["ci_repository_prechecks"])
    );
    assert_eq!(blocked["state"], "failed");
    assert_eq!(blocked["gates"][0]["exitCode"], 23);
    assert_eq!(blocked["gates"][1]["state"], "blocked");
    assert_eq!(
        blocked["gates"][1]["blockedBy"],
        json!(["ci_repository_prechecks"])
    );
    assert!(!marker.exists());
}

#[test]
fn gate_plan_runner_binds_generated_contract_reports_and_rejects_missing_evidence() {
    for required_evidence in [None, Some("verification")] {
        let fixture = Fixture::new();
        let manifest = fixture.repository_manifest(
            "repository_gate_manifest.json",
            json!([{"category":"fixture", "id":"fixture_true", "minimumProfile":"light", "command":["true"]}]),
        );
        fs::write(fixture.repository.join(".git/info/exclude"), "/target/\n").unwrap();
        let git = |arguments: &[&str]| {
            checked(
                Command::new("git")
                    .current_dir(&fixture.repository)
                    .args(arguments),
            )
        };
        git(&["add", "tests/ci/repository_gate_manifest.json"]);
        git(&["commit", "-qm", "bind fixture manifest"]);
        let base = String::from_utf8(git(&["rev-parse", "HEAD"]).stdout).unwrap();
        let base = base.trim();
        let runtime = Path::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        let command = |operation: &str| {
            let mut command = Command::new(runtime);
            command
                .arg(operation)
                .arg("--repo")
                .arg(&fixture.repository);
            command
        };
        checked(&mut command("attach"));
        let mut start = command("start");
        start.args([
            "--deliverable",
            "repository_work",
            "--id",
            "WI-CI-FIX",
            "--intent",
            "validate the repository gate route",
            "--goal",
            "use the bound quality report",
            "--scope",
            "docs/**",
            "--out-of-scope",
            "target/**",
            "--authority",
            "authorized",
            "--acceptance",
            "the route keeps the Contract report and its digest",
        ]);
        if let Some(evidence) = required_evidence {
            start.args(["--required-evidence", evidence]);
        }
        checked(&mut start);
        let contract = fixture.repository.join(CONTRACT);
        let summary = contract.with_file_name("WI-CI-FIX.summary.json");
        assert_eq!(read_json(&summary)["state"], "implementation_active");

        let target = fixture.repository.join("target");
        fs::create_dir_all(&target).unwrap();
        let route = target.join("contract-route.json");
        checked(
            command("gate-plan")
                .arg("--manifest")
                .arg(&manifest)
                .args(["--base", base, "--head", base, "--stage", "pull_request"])
                .arg("--contract")
                .arg(&contract)
                .arg("--receipt")
                .arg(&route),
        );
        let contract_report = target.join("contract-gate.json");
        let gate = run(command("gate")
            .arg("--contract")
            .arg(&contract)
            .args([
                "--stage",
                "pull_request",
                "--runner",
                "hosted",
                "--base-revision",
                base,
            ])
            .arg("--report")
            .arg(&contract_report));
        let gate_report = read_json(&contract_report);
        let route_receipt = read_json(&route);
        assert_eq!(gate_report["workItemId"], "WI-CI-FIX");
        assert_eq!(
            gate_report["contractFileDigest"],
            route_receipt["contractDigest"]
        );
        if required_evidence.is_some() {
            assert_eq!(gate.status.code(), Some(1), "{gate:?}");
            assert_eq!(gate_report["state"], "blocked");
            assert_eq!(gate_report["unknowns"][0], "required_evidence_missing");
        } else {
            assert!(gate.status.success(), "{gate:?}");
            assert_eq!(gate_report["state"], "passed");
        }

        #[cfg(target_os = "linux")]
        {
            let native_report = target.join("native-repository-gates.json");
            let native = |supplied_report: Option<&Path>| {
                let mut command = fixture.hosted_runner(&manifest, &route, &native_report);
                if let Some(path) = supplied_report {
                    command.arg("--contract-gate-report").arg(path);
                }
                run(&mut command)
            };
            let missing = native(None);
            assert_eq!(missing.status.code(), Some(1), "{missing:?}");
            let rejected = read_json(&native_report);
            assert_eq!(rejected["failurePhase"], "preflight");
            assert_eq!(rejected["launchedGateIds"], json!([]));
            assert!(
                rejected["failureMessage"]
                    .as_str()
                    .unwrap()
                    .contains("requires its matching Contract gate report")
            );

            let output = native(Some(&contract_report));
            let report = read_json(&native_report);
            if required_evidence.is_some() {
                assert_eq!(output.status.code(), Some(1), "{output:?}");
                assert_eq!(report["failurePhase"], "preflight");
                assert_eq!(report["launchedGateIds"], json!([]));
                assert!(
                    report["failureMessage"]
                        .as_str()
                        .unwrap()
                        .contains("Contract gate did not produce a green passing decision")
                );
            } else {
                assert!(output.status.success(), "{output:?}");
                assert_eq!(report["state"], "passed");
                assert_eq!(report["launchedGateIds"], json!(["fixture_true"]));
                assert_eq!(
                    report["route"]["receiptDigest"],
                    route_receipt["receiptDigest"]
                );
                assert_eq!(report["route"]["contractGateState"], gate_report["state"]);
                assert_eq!(
                    report["route"]["contractGateReportDigest"],
                    cockpit_core::Digest::sha256_bytes(&fs::read(&contract_report).unwrap())
                        .to_string()
                );
            }
        }
    }
}

#[path = "support/managed_native_release_admission.rs"]
mod managed_native_release_admission;

#[test]
fn managed_native_release_admission_binds_actual_contract_and_common_source() {
    managed_native_release_admission::run_managed_native_release_admission();
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_documentation_applicability_executes_only_selected_gates() {
    let fixture = Fixture::new();
    let promotion = "docs_closed_work_item_promotion";
    let acceptance = "docs_acceptance";
    let status = "docs_work_item_status_consistency";
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category":"docs", "id":acceptance, "minimumProfile":"light", "dependsOn":[promotion],
             "command":ordinary_manifest_command("manifest_docs_acceptance")},
            {"category":"docs", "id":promotion, "minimumProfile":"light",
             "command":ordinary_manifest_command("manifest_docs_promotion")},
            {"category":"docs", "id":status, "minimumProfile":"light",
             "command":ordinary_manifest_command("manifest_docs_status")},
        ]),
    );
    let run_stage = |stage, label| {
        let route = fixture.plan_stage(&manifest, &format!("{label}-route.json"), stage, None);
        let path = fixture
            .repository
            .join(format!("target/{label}-report.json"));
        let output = run(&mut fixture.hosted_runner(&manifest, &route, &path));
        assert!(output.status.success(), "{output:?}");
        let report = read_json(&path);
        let launched = report["launchedGateIds"].as_array().unwrap();
        for id in [acceptance, promotion, status] {
            let observation = fixture
                .repository
                .join("target")
                .join(format!("{id}.observed"));
            if launched.contains(&json!(id)) {
                assert_eq!(fs::read_to_string(&observation).unwrap(), stage);
                fs::remove_file(observation).unwrap();
            } else {
                assert!(!observation.exists());
            }
        }
        report
    };
    let gate = |report: &Value, id| {
        report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap()
            .clone()
    };
    for (stage, label) in [("pull_request", "pr"), ("merge", "unattached")] {
        let report = run_stage(stage, label);
        assert_eq!(report["state"], "passed");
        assert_eq!(report["launchedGateIds"], json!([acceptance]));
        assert_eq!(gate(&report, acceptance)["state"], "passed");
        for id in [promotion, status] {
            let row = gate(&report, id);
            assert_eq!(row["state"], "not_applicable");
            if stage == "merge" {
                assert_eq!(
                    row["notApplicableReason"],
                    "unattached_source_no_terminal_records"
                );
            }
        }
    }
    let partial = fixture.repository.join(".ai/partial-state");
    fs::create_dir_all(partial.parent().unwrap()).unwrap();
    fs::write(partial, "unknown").unwrap();
    let report = run_stage("merge", "partial-local-state");
    assert_eq!(report["state"], "passed");
    let launches = report["launchedGateIds"].as_array().unwrap();
    assert_eq!(launches.len(), 3);
    for id in [acceptance, promotion, status] {
        assert!(launches.contains(&json!(id)));
        assert_eq!(gate(&report, id)["state"], "passed");
    }
}

#[test]
fn registered_gate_diagnostics_preserve_launch_and_warning_behavior() {
    let fixture = Fixture::new();
    let child = fixture.gate_process();
    let diagnostic = "complete successful child diagnostic";
    let nonexec = fixture.path("non-executable-gate.sh");
    fs::write(&nonexec, "#!/usr/bin/env bash\nexit 0\n").unwrap();
    for (label, command, expected_exit) in [
        (
            "compiler",
            json!([child, "stdout", "warning: actual compiler diagnostic"]),
            1,
        ),
        (
            "node",
            json!([
                child,
                "stdout",
                "(node:42) [DEP0005] DeprecationWarning: Buffer()"
            ]),
            1,
        ),
        (
            "quoted",
            json!([child, "stdout", r#"{"fixture":"warning: quoted data"}"#]),
            0,
        ),
        ("stderr", json!([child, "stderr", diagnostic]), 0),
        ("missing-command", json!(["tests/missing-gate"]), 1),
        ("nonexec", json!([nonexec]), 1),
    ] {
        let id = if label == "missing-command" {
            "fixture_missing"
        } else if label == "nonexec" {
            "fixture_nonexec"
        } else {
            "fixture_warning_boundary"
        };
        let manifest = fixture.repository_manifest(
            "repository_gate_manifest.json",
            json!([{
                "category":"fixture", "id":id, "minimumProfile":"light", "command":command,
                "impactInputs":["**"],
            }]),
        );
        let report_path = fixture
            .repository
            .join(format!("target/{label}-report.json"));
        #[cfg(target_os = "linux")]
        let output = {
            let route = fixture.route(&manifest, &format!("{label}-route.json"), None);
            run(&mut fixture.hosted_runner(&manifest, &route, &report_path))
        };
        #[cfg(not(target_os = "linux"))]
        let output = {
            checked(
                Command::new("git")
                    .current_dir(&fixture.repository)
                    .args(["add", "--"])
                    .arg("tests/ci/repository_gate_manifest.json"),
            );
            checked(Command::new("git").current_dir(&fixture.repository).args([
                "commit",
                "-qm",
                "register diagnostic fixture gate",
            ]));
            run(Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .args(["local-gates", "--repo"])
                .arg(&fixture.repository)
                .arg("--manifest")
                .arg(&manifest)
                .args(["--base", &fixture.base, "--stage", "pre_ci"])
                .args(["--timeout-seconds", "30", "--report"])
                .arg(&report_path))
        };
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "{label}: {output:?}"
        );
        let report = read_json(&report_path);
        if label == "nonexec" {
            assert_eq!(report["state"], "failed", "{report}");
            assert_eq!(report["failurePhase"], "preflight", "{report}");
            assert_eq!(report["launchedGateIds"], json!([]), "{report}");
            assert_eq!(report["gates"], json!([]), "{report}");
            assert!(
                format!("{report} {output:?}").contains("retired shell gate entry"),
                "{report} {output:?}"
            );
            continue;
        }
        let state = if expected_exit == 0 {
            "passed"
        } else {
            "failed"
        };
        assert_eq!(report["state"], state, "{label}");
        assert_eq!(report["gates"][0]["state"], state, "{label}");
        assert_eq!(report["launchedGateIds"], json!([id]), "{label}");
        if label != "missing-command" {
            assert_eq!(report["gates"][0]["exitCode"], expected_exit, "{label}");
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if label == "quoted" {
            assert!(String::from_utf8_lossy(&output.stdout).contains("warning: quoted data"));
        } else if label == "stderr" {
            assert!(stderr.contains(diagnostic), "{output:?}");
        } else if label == "missing-command" {
            assert!(!stderr.contains("Traceback"), "{output:?}");
            assert!(report["gates"][0]["launchError"].is_string(), "{report}");
            assert_eq!(
                report["gates"][0]["failureCode"],
                format!("gate_launch_failed:{id}")
            );
            assert!(report["gates"][0]["exitCode"].is_null(), "{report}");
        } else if expected_exit != 0 {
            assert_eq!(
                report["gates"][0]["failureCode"],
                "quality_gate_failed:fixture_warning_boundary"
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_structured_diagnostics_are_persisted_and_failure_roots_are_deduplicated() {
    let fixture = Fixture::new();
    let child = fixture.gate_process();
    let run_fixture = |label, gates| {
        let manifest = fixture.repository_manifest("repository_gate_manifest.json", gates);
        let route = fixture.route(&manifest, &format!("{label}-route.json"), None);
        let path = fixture
            .repository
            .join(format!("target/{label}-report.json"));
        let output = run(&mut fixture.hosted_runner(&manifest, &route, &path));
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        let report = read_json(&path);
        assert_eq!(
            report["route"]["receiptDigest"],
            read_json(&route)["receiptDigest"]
        );
        assert_eq!(report["executionOrder"], report["launchedGateIds"]);
        report
    };
    let diagnostic =
        json!({"actual":"bad", "expected":"ok", "field":"state", "file":"docs/index.md"});
    let report = run_fixture(
        "structured",
        json!([{
            "category": "fixture", "id": "fixture_structured_failure", "minimumProfile": "light",
            "command": [child, "failure", "7", json!({"diagnostic":diagnostic, "state":"failed"}).to_string(), "40000"]
        }]),
    );
    let gate = &report["gates"][0];
    assert_eq!(
        gate["failureCode"],
        "quality_gate_failed:fixture_structured_failure"
    );
    assert_eq!(gate["diagnostic"], diagnostic);
    assert_eq!(gate["diagnosticTruncated"], true);
    assert!(
        gate["diagnosticDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    let path = gate["diagnosticPath"].as_str().unwrap();
    assert!(
        fs::read_to_string(fixture.repository.join(path))
            .unwrap()
            .contains("[diagnostic truncated]")
    );
    assert_eq!(report["failureRoots"][0]["diagnosticPath"], path);

    let gates: Vec<_> = ["alpha", "beta"].into_iter().map(|suffix| json!({
        "category":"fixture", "id": format!("fixture_stale_{suffix}"), "minimumProfile":"light",
        "command":[child, "failure", "1", format!("lifecycle_transition_stale {suffix}")],
    })).collect();
    let report = run_fixture("shared-failure", json!(gates));
    let roots = report["failureRoots"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["code"], "lifecycle_transition_stale");
    let rows = report["gates"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for suffix in ["alpha", "beta"] {
        let id = format!("fixture_stale_{suffix}");
        let gate = rows.iter().find(|gate| gate["id"] == id).unwrap();
        assert_eq!(gate["failureCode"], "lifecycle_transition_stale");
        let path = gate["diagnosticPath"].as_str().unwrap();
        assert!(
            fs::read_to_string(fixture.repository.join(path))
                .unwrap()
                .contains(suffix)
        );
    }
    assert_ne!(rows[0]["diagnosticPath"], rows[1]["diagnosticPath"]);
    assert_ne!(rows[0]["diagnosticDigest"], rows[1]["diagnosticDigest"]);

    let report = run_fixture(
        "reference-diagnostics",
        json!([
            {"category":"fixture", "id":"conformance_reference_file_inventory", "minimumProfile":"light",
             "command":[child, "failure", "1", "reference inventory mismatch"]},
            {"category":"fixture", "id":"workspace_package_tests", "minimumProfile":"light",
             "command":[child, "failure", "1", "test oversized_reference_inventory_uses_its_strict_conformance_gate ... FAILED"]},
        ]),
    );
    for (id, code) in [
        (
            "workspace_package_tests",
            "quality_gate_failed:workspace_package_tests",
        ),
        (
            "conformance_reference_file_inventory",
            "reference_inventory_mismatch",
        ),
    ] {
        let result = report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap();
        assert_eq!(result["state"], "failed");
        assert_eq!(result["exitCode"], 1);
        assert_eq!(result["failureCode"], code);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_acceptance_output_persists_complete_output_and_rejects_truncation() {
    const GATE: &str = "conformance_cross_wi_coordination_processes";
    let payload =
        serde_json::to_string(&cross_wi_acceptance_fixture::complete_report()).unwrap() + "\n";
    for truncated in [false, true] {
        let fixture = Fixture::new();
        let child = fixture.gate_process();
        let command = if truncated {
            json!([child, "oversize", "33000"])
        } else {
            json!([child, "bytes", &payload])
        };
        let manifest = fixture.repository_manifest(
            "repository_gate_manifest.json",
            json!([{
                "category": "fixture", "id": GATE, "minimumProfile": "light", "command": command
            }]),
        );
        let route = fixture.route(&manifest, "acceptance-route.json", None);
        let report_path = fixture.repository.join("target/acceptance-report.json");
        let output = run(&mut fixture.hosted_runner(&manifest, &route, &report_path));
        let report = read_json(&report_path);
        assert_eq!(report["launchedGateIds"], json!([GATE]));
        let [gate] = report["gates"].as_array().unwrap().as_slice() else {
            panic!("expected a single acceptance gate: {report}");
        };
        if truncated {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert_eq!(report["state"], "failed");
            assert_eq!(gate["state"], "failed");
            assert_eq!(gate["failureCode"], "acceptance_evidence_truncated");
        } else {
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            assert_eq!(report["state"], "passed");
            assert_eq!(gate["state"], "passed");
            assert_eq!(gate["acceptanceEvidenceTruncated"], false);
            let path = gate["acceptanceEvidencePath"].as_str().unwrap();
            let persisted = fs::read_to_string(fixture.repository.join(path)).unwrap();
            assert_eq!(persisted.replace("\r\n", "\n"), payload);
            assert_eq!(
                gate["acceptanceEvidenceDigest"],
                cockpit_core::Digest::sha256_bytes(payload.as_bytes()).to_string()
            );
            let receipt = read_json(
                &fixture
                    .repository
                    .join(format!("target/repository-gate-receipts/{GATE}.json")),
            );
            assert_eq!(
                receipt["acceptanceEvidencePath"],
                gate["acceptanceEvidencePath"]
            );
            assert_eq!(
                receipt["acceptanceEvidenceDigest"],
                gate["acceptanceEvidenceDigest"]
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_portable_dependency_order_keeps_failed_prerequisite_ahead_of_blocked_dependent() {
    let fixture = Fixture::new();
    let marker = fixture.repository.join("target/dependent-started");
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category":"fixture", "id":"fixture_a_dependent", "minimumProfile":"light",
             "dependsOn":["fixture_b_failure"],
             "command":ordinary_manifest_command("manifest_dependency_started")},
            {"category":"fixture", "id":"fixture_b_failure", "minimumProfile":"light",
             "command":ordinary_manifest_command("manifest_prerequisite_failed")},
        ]),
    );
    fs::write(fixture.repository.join(".git/info/exclude"), "/target/\n").unwrap();
    let route = fixture.plan_stage(&manifest, "dependency-route.json", "pull_request", None);
    let report_path = fixture.repository.join("target/dependency-report.json");
    let output = run(&mut fixture.hosted_runner(&manifest, &route, &report_path));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = read_json(&report_path);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["launchedGateIds"], json!(["fixture_b_failure"]));
    let [first, second] = report["gates"].as_array().unwrap().as_slice() else {
        panic!("expected the prerequisite and dependent: {report}");
    };
    assert_eq!(first["id"], "fixture_b_failure");
    assert_eq!(first["state"], "failed");
    assert_eq!(first["exitCode"], 1);
    assert_eq!(second["id"], "fixture_a_dependent");
    assert_eq!(second["state"], "blocked");
    assert_eq!(second["blockedBy"], json!(["fixture_b_failure"]));
    assert_eq!(second["failureCode"], "prerequisite_failed");
    assert!(!marker.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_manifest_retry_reruns_all_gates_with_portable_commands() {
    let fixture = Fixture::new();
    let count = fixture.repository.join("target/first-gate-attempts");
    let repair = fixture.repository.join("target/repair-ready");
    let dependent = fixture.repository.join("target/dependent-ran");
    let ids = [
        "fixture_a_prior_pass",
        "fixture_b_repairable",
        "fixture_c_dependent",
    ];
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category":"fixture", "minimumProfile":"light", "id":ids[0],
             "command":ordinary_manifest_command("manifest_retry_count_attempt")},
            {"category":"fixture", "minimumProfile":"light", "id":ids[1], "dependsOn":[ids[0]],
             "command":ordinary_manifest_command("manifest_retry_check_repair")},
            {"category":"fixture", "minimumProfile":"light", "id":ids[2], "dependsOn":[ids[1]],
             "command":ordinary_manifest_command("manifest_retry_record_dependent")},
        ]),
    );
    fs::write(fixture.repository.join(".git/info/exclude"), "/target/\n").unwrap();
    let route = fixture.plan_stage(&manifest, "retry-route.json", "pull_request", None);
    let execute = |report: &Path| run(&mut fixture.hosted_runner(&manifest, &route, report));

    let first_path = fixture.repository.join("target/first-report.json");
    let first = execute(&first_path);
    assert_eq!(first.status.code(), Some(1), "{first:?}");
    let first_report = read_json(&first_path);
    assert_eq!(first_report["state"], "failed");
    assert_eq!(first_report["executionOrder"], json!(ids));
    assert_eq!(
        first_report["route"]["receiptDigest"],
        read_json(&route)["receiptDigest"]
    );
    assert_eq!(first_report["launchedGateIds"], json!(ids[..2]));
    for (gate, expected) in first_report["gates"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["passed", "failed", "blocked"])
    {
        assert_eq!(gate["state"], expected);
    }
    assert_eq!(first_report["gates"].as_array().unwrap().len(), ids.len());
    assert_eq!(first_report["gates"][2]["blockedBy"], json!([ids[1]]));
    assert_eq!(fs::read(&count).unwrap(), b"x");
    assert!(!dependent.exists());

    fs::write(repair, b"ready").unwrap();
    let second_path = fixture.repository.join("target/second-report.json");
    let second = execute(&second_path);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    let second_report = read_json(&second_path);
    assert_eq!(second_report["state"], "passed");
    assert_eq!(
        second_report["executionOrder"],
        first_report["executionOrder"]
    );
    assert_eq!(second_report["reusedGateIds"], json!([]));
    assert_eq!(second_report["launchedGateIds"], json!(ids));
    assert_eq!(
        second_report["route"]["receiptDigest"],
        read_json(&route)["receiptDigest"]
    );
    assert_eq!(fs::read(count).unwrap(), b"xx");
    assert!(dependent.is_file());
}

fn ordinary_manifest_command(test: &str) -> Value {
    json!([env::current_exe().unwrap(), "--exact", test, "--ignored"])
}

#[cfg(target_os = "linux")]
fn observe_docs_gate(id: &str, stages: &[&str]) {
    assert_eq!(env::var("AI_COCKPIT_GATE_ID").unwrap(), id);
    let stage = env::var("AI_COCKPIT_GATE_STAGE").unwrap();
    assert!(stages.contains(&stage.as_str()));
    fs::write(Path::new("target").join(format!("{id}.observed")), stage).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_docs_acceptance() {
    observe_docs_gate("docs_acceptance", &["pull_request", "merge"]);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_docs_promotion() {
    observe_docs_gate("docs_closed_work_item_promotion", &["merge"]);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_docs_status() {
    observe_docs_gate("docs_work_item_status_consistency", &["merge"]);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_dependency_started() {
    assert_eq!(
        env::var("AI_COCKPIT_GATE_ID").unwrap(),
        "fixture_a_dependent"
    );
    fs::write("target/dependent-started", b"").unwrap();
    std::process::exit(99);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_prerequisite_failed() {
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_retry_count_attempt() {
    use std::io::Write;

    assert_eq!(
        env::var("AI_COCKPIT_GATE_ID").unwrap(),
        "fixture_a_prior_pass"
    );
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("target/first-gate-attempts")
        .unwrap()
        .write_all(b"x")
        .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_retry_check_repair() {
    if !Path::new("target/repair-ready").is_file() {
        std::process::exit(1);
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess fixture"]
fn manifest_retry_record_dependent() {
    assert_eq!(
        env::var("AI_COCKPIT_GATE_ID").unwrap(),
        "fixture_c_dependent"
    );
    fs::write("target/dependent-ran", b"").unwrap();
}

#[test]
#[ignore = "subprocess fixture"]
fn report_profile_prerequisite_exit() {
    std::process::exit(99);
}

#[test]
fn registered_profile_escalation_orders_and_blocks_dependents() {
    let mut fixture = Fixture::new();
    let failing = "fixture_a_dependent";
    let blocked = "fixture_b_failure";
    let executable = env::current_exe().expect("profile fixture executable");
    let manifest = fixture.repository_manifest("repository_gate_manifest.json", json!([
        {"category":"fixture", "id":failing, "minimumProfile":"strict", "command":[executable,"--exact","report_profile_prerequisite_exit","--ignored"]},
        {"category":"fixture", "id":blocked, "minimumProfile":"standard", "command":[executable,"--help"], "dependsOn":[failing]},
    ]));
    let mut definition = read_json(&manifest);
    definition["stageFloors"]["merge"] = json!("standard");
    definition["stageFloors"]["pull_request"] = json!("standard");
    write_json(&manifest, &definition);
    let git = |args: &[&str]| {
        checked(
            Command::new("git")
                .current_dir(&fixture.repository)
                .args(args),
        )
    };
    git(&["add", "tests/ci/repository_gate_manifest.json"]);
    git(&["commit", "-qm", "register profile escalation gates"]);
    fixture.base = String::from_utf8(git(&["rev-parse", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_owned();
    fs::write(
        fixture.repository.join("docs/readme.md"),
        "profile fixture\n",
    )
    .unwrap();
    git(&["add", "docs/readme.md"]);
    git(&["commit", "-qm", "change only fixture documentation"]);
    fixture.head = String::from_utf8(git(&["rev-parse", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_owned();

    let target = fixture.repository.join("target");
    fs::create_dir_all(&target).unwrap();
    #[cfg(target_os = "linux")]
    let stages = ["pull_request", "merge", "release"];
    #[cfg(not(target_os = "linux"))]
    let stages = ["merge"];
    for stage in stages {
        let route = target.join(format!("{stage}-profile-route.json"));
        let plan_command = || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            command
                .args(["gate-plan", "--repo"])
                .arg(&fixture.repository)
                .arg("--manifest")
                .arg(&manifest)
                .args([
                    "--base",
                    &fixture.base,
                    "--head",
                    &fixture.head,
                    "--stage",
                    stage,
                    "--risk",
                    "normal",
                    "--receipt",
                ])
                .arg(&route);
            command
        };
        let automatic = if stage == "release" {
            "strict"
        } else {
            "standard"
        };
        checked(&mut plan_command());
        let plan = read_json(&route);
        assert_eq!(plan["automaticProfile"], automatic);
        assert!(plan["requestedProfile"].is_null());
        assert_eq!(plan["selectedProfile"], "strict");
        if automatic == "standard" {
            assert!(
                plan["reasons"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("dependency closure requires at least strict"))
            );
        }
        assert_eq!(plan["executionOrder"], json!([failing, blocked]));

        let run_route = |report: &Path| {
            #[cfg(target_os = "linux")]
            let output = run(&mut fixture.hosted_runner(&manifest, &route, report));
            #[cfg(not(target_os = "linux"))]
            let output = run(Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .args(["local-gates", "--repo"])
                .arg(&fixture.repository)
                .arg("--manifest")
                .arg(&manifest)
                .args([
                    "--base",
                    &fixture.base,
                    "--stage",
                    "merge",
                    "--route-receipt",
                ])
                .arg(&route)
                .arg("--report")
                .arg(report)
                .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
                .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
                .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION"));
            output
        };
        let report_path = target.join(format!("{stage}-profile-report.json"));
        let output = run_route(&report_path);
        assert_eq!(output.status.code(), Some(1), "{stage}: {output:?}");
        let report = read_json(&report_path);
        assert_eq!(report["route"]["selectedProfile"], "strict");
        assert_eq!(report["route"]["receiptDigest"], plan["receiptDigest"]);
        assert_eq!(report["executionOrder"], plan["executionOrder"]);
        assert_eq!(report["state"], "failed");
        assert_eq!(report["launchedGateIds"], json!([failing]));
        assert_eq!(report["gates"][0]["id"], failing);
        assert_eq!(report["gates"][0]["state"], "failed");
        assert_eq!(report["gates"][0]["exitCode"], 99);
        assert_eq!(report["gates"][1]["id"], blocked);
        assert_eq!(report["gates"][1]["state"], "blocked");
        assert_eq!(report["gates"][1]["blockedBy"], json!([failing]));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn registered_hosted_runner_validates_manifest_and_preserves_diagnostics() {
    let fixture = Fixture::new();
    let gate_process = fixture.gate_process();
    let first_marker = "first fixture marker";
    let second_marker = "second fixture marker";
    let first_command = json!([gate_process, "stdout", first_marker]);
    let second_command = json!([gate_process, "stdout", second_marker]);
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category":"fixture", "id":"fixture_a_first", "minimumProfile":"light",
             "command":first_command, "covers":["ordinary-check"]},
            {"category":"fixture", "id":"fixture_b_second", "minimumProfile":"light",
             "command":second_command, "dependsOn":["fixture_a_first"]},
        ]),
    );
    let route = fixture.route(&manifest, "inventory-route.json", None);
    let planned = read_json(&route);
    let report_path = fixture.repository.join("target/inventory-report.json");
    let provider_checkout = tempfile::tempdir().unwrap();
    let output = run(fixture
        .hosted_runner(&manifest, &route, &report_path)
        .env("GITHUB_ACTIONS", "true")
        .env("GITHUB_WORKSPACE", provider_checkout.path()));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.find(first_marker).unwrap() < stdout.find(second_marker).unwrap());
    let report = read_json(&report_path);
    assert_eq!(report["state"], "passed");
    for key in [
        "receiptDigest",
        "manifestDigest",
        "requiredGateIds",
        "executionOrder",
    ] {
        assert_eq!(report["route"][key], planned[key], "{key}: {report}");
    }
    assert_eq!(
        report["launchedGateIds"],
        json!(["fixture_a_first", "fixture_b_second"])
    );
    assert_eq!(report["gates"][0]["covers"], json!(["ordinary-check"]));
    assert_eq!(report["gates"][0]["command"], first_command);
    assert_eq!(report["gates"][1]["command"], second_command);
    for gate in report["gates"].as_array().unwrap() {
        assert_eq!(gate["state"], "passed");
        assert_eq!(gate["exitCode"], 0);
    }

    let bound_report = fixture.repository.join("target/bound-provider-report.json");
    let bound = run(fixture
        .hosted_runner(&manifest, &route, &bound_report)
        .env("GITHUB_ACTIONS", "true")
        .env("GITHUB_WORKSPACE", &fixture.repository));
    assert_eq!(bound.status.code(), Some(1), "{bound:?}");
    let bound_report = read_json(&bound_report);
    assert_eq!(bound_report["failurePhase"], "preflight");
    assert_eq!(bound_report["launchedGateIds"], json!([]));
    assert!(
        bound_report["failureMessage"]
            .as_str()
            .unwrap()
            .contains("missing formal preflight native selector")
    );

    let mut invalid = read_json(&manifest);
    invalid["schemaVersion"] = json!(3);
    write_json(&manifest, &invalid);
    let report_path = fixture
        .repository
        .join("target/invalid-inventory-report.json");
    let output = run(&mut fixture.hosted_runner(&manifest, &route, &report_path));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = read_json(&report_path);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(
        report["failureRoots"][0]["code"],
        "gate_runner_preflight_failed"
    );
    assert!(
        report["failureMessage"]
            .as_str()
            .unwrap()
            .contains("gate manifest schema is invalid")
    );
    assert_eq!(report["gates"], json!([]));
    assert_eq!(report["launchedGateIds"], json!([]));
}

#[cfg(target_os = "linux")]
#[test]
fn registered_hosted_workspace_gate_binds_the_configured_current_runtime() {
    let mut fixture = Fixture::new();
    let production = read_json(&fixture.source.join("repository_gate_manifest.json"));
    let package_gate = production["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == "workspace_package_tests")
        .expect("registered workspace package gate");
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category":"fixture", "id":"ci_repository_prechecks", "minimumProfile":"light",
             "command":ordinary_manifest_command("manifest_pr_precheck_fails")},
            {"category":"workspace", "id":"workspace_package_tests", "minimumProfile":"light",
             "command":package_gate["command"], "dependsOn":["ci_repository_prechecks"]},
        ]),
    );
    fixture.register_ordinary_pr_manifest(&manifest);
    let route = fixture.route(&manifest, "workspace-runtime-route.json", None);
    let report_path = fixture
        .repository
        .join("target/workspace-runtime-report.json");

    let output = run(fixture
        .hosted_runner(&manifest, &route, &report_path)
        .env("AI_COCKPIT_RUNTIME_BIN", env!("CARGO_BIN_EXE_ai-cockpit")));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = read_json(&report_path);
    assert_eq!(
        report["executionOrder"],
        json!(["ci_repository_prechecks", "workspace_package_tests"])
    );
    assert_eq!(
        report["launchedGateIds"],
        json!(["ci_repository_prechecks"])
    );
    assert_eq!(report["gates"][0]["exitCode"], 23);
    assert_eq!(report["gates"][1]["state"], "blocked");

    let missing = fixture.repository.join("target/missing-runtime");
    let different = env::current_exe().expect("test harness path");
    for unavailable in [missing, different] {
        let output = run(fixture
            .hosted_runner(&manifest, &route, &report_path)
            .env("AI_COCKPIT_RUNTIME_BIN", unavailable));
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let rejected = read_json(&report_path);
        assert_eq!(rejected["failurePhase"], "preflight");
        assert_eq!(rejected["launchedGateIds"], json!([]));
        assert!(
            rejected["failureMessage"]
                .as_str()
                .unwrap()
                .contains("requires the same trusted hosted Runtime"),
            "{rejected}"
        );
    }
}

#[test]
fn legacy_shared_manifest_source_assertions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    let command = |mode: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .current_dir(&root)
            .args(["__repository-gate-inventory", mode])
            .arg("--manifest")
            .arg(&manifest);
        command
    };
    checked(
        command("source-assertions")
            .arg("--coordination-listing")
            .arg("--production-registration-repo")
            .arg(&root),
    );
    checked(command("coverage").arg("--repo").arg(&root));
}

#[test]
fn registered_inventory_reports_exact_commands_without_launching_them() {
    let fixture = Fixture::new();
    let command = ordinary_manifest_command("manifest_pr_dependent_started");
    let marker = fixture.repository.join("target/expensive-launched");
    let manifest = fixture.manifest(
        "inventory.json",
        json!([
            {"category":"fixture", "id":"a", "minimumProfile":"light", "command":command, "dependsOn":["b"]},
            {"category":"fixture", "id":"b", "minimumProfile":"standard", "command":["false"]},
            {"category":"fixture", "id":"c", "minimumProfile":"strict", "command":["git","--version"]},
        ]),
    );
    let manifest_bytes = fs::read(&manifest).unwrap();
    let inventory = |manifest: &Path, report: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .current_dir(&fixture.repository)
            .args(["__repository-gate-inventory", "--manifest"])
            .arg(manifest)
            .arg("--report")
            .arg(report);
        command
    };
    let report_path = fixture.path("full-inventory.json");
    for obsolete in ["light", "standard", "strict"] {
        let rejected = inventory(&manifest, &report_path)
            .args(["--profile", obsolete])
            .output()
            .unwrap();
        assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
        assert!(!report_path.exists());
        assert!(!marker.exists());
    }
    let output = inventory(&manifest, &report_path).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let report = read_json(&report_path);
    assert_eq!(report["state"], "listed");
    assert_eq!(report["schemaVersion"], 2);
    assert_eq!(
        report["route"]["manifestDigest"],
        cockpit_core::Digest::sha256_bytes(&manifest_bytes).to_string(),
    );
    assert_eq!(report["gates"][1]["command"], command);
    assert!(!marker.exists(), "inventory launched a command");
    assert!(report["route"].get("selectedProfile").is_none());
    assert_eq!(report["route"]["requiredGateIds"], json!(["a", "b", "c"]));
    assert_eq!(report["executionOrder"], json!(["b", "a", "c"]));
    let listed_ids: Vec<_> = report["gates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gate| gate["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed_ids, ["b", "a", "c"]);
    assert!(
        report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|gate| gate["state"] == "listed")
    );

    let mut invalid = read_json(&manifest);
    invalid["gates"][0]["command"] = json!([""]);
    write_json(&manifest, &invalid);
    let report = fixture.path("invalid-inventory.json");
    let output = inventory(&manifest, &report).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr: Value = serde_json::from_slice(&output.stderr).expect("structured inventory error");
    assert_eq!(stderr["state"], "failed");
    assert_eq!(stderr["failureCode"], "gate_runner_preflight_failed");
    assert_eq!(
        stderr["remediation"],
        "repair the route, manifest, Contract, or bound evidence before rerunning"
    );
    let failure_report = read_json(&report);
    assert!(!marker.exists());
    assert_eq!(failure_report["state"], "failed");
    assert_eq!(failure_report["failurePhase"], "preflight");
    assert_eq!(
        failure_report["failureRoots"][0]["code"],
        "gate_runner_preflight_failed"
    );
}

#[test]
fn current_gate_plan_binds_active_and_archived_contract_facts() {
    let fixture = Fixture::new();
    let manifest = fixture.repository_manifest("repository_gate_manifest.json", json!([
        {"category":"fixture", "id":"fixture_true", "minimumProfile":"light", "command":["true"]}
    ]));
    let contract = fixture.repository.join(CONTRACT);
    fs::create_dir_all(contract.parent().unwrap()).unwrap();
    write_json(
        &contract,
        &json!({"risk":"low","baseRevision":fixture.base}),
    );
    let summary = contract.with_file_name("WI-CI-FIX.summary.json");
    write_json(
        &summary,
        &json!({"state":"checkpointed","checkpointCount":1}),
    );
    let active_route = fixture.route(&manifest, "active-contract-route.json", Some(CONTRACT));
    let active = read_json(&active_route);
    assert_eq!(active["contractPath"], CONTRACT);
    assert_eq!(
        active["contractDigest"],
        cockpit_core::Digest::sha256_bytes(&fs::read(&contract).unwrap()).to_string()
    );
    assert_eq!(active["risk"], "low");

    #[cfg(target_os = "linux")]
    {
        let release_route = fixture.plan_stage(
            &manifest,
            "bound-release-route.json",
            "release",
            Some(CONTRACT),
        );
        let report_path = fixture.repository.join("target/bound-release-report.json");
        let missing = fixture.repository.join("target/missing-contract-gate.json");
        for report in [None, Some(missing.as_path())] {
            let mut command = fixture.hosted_runner(&manifest, &release_route, &report_path);
            if let Some(path) = report {
                command.arg("--contract-gate-report").arg(path);
            }
            let output = run(&mut command);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            let rejected = read_json(&report_path);
            assert_eq!(rejected["failurePhase"], "preflight");
            assert_eq!(rejected["launchedGateIds"], json!([]));
        }
    }

    let validate = |receipt: &Path| {
        run(Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["gate-plan", "--repo"])
            .arg(&fixture.repository)
            .arg("--manifest")
            .arg(&manifest)
            .arg("--receipt")
            .arg(receipt)
            .arg("--validate-receipt")
            .env_remove("AI_COCKPIT_RETURN_VALIDATED_GATE_PLAN"))
    };
    let output = validate(&active_route);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        active
    );
    let active_bytes = fs::read(&active_route).unwrap();
    for summary_bytes in [
        b"{".as_slice(),
        br#"{"state":"checkpointed","checkpointCount":0}"#.as_slice(),
    ] {
        fs::write(&summary, summary_bytes).unwrap();
        let output = validate(&active_route);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("\"failureCode\":\"lifecycle_transition_invalid\""),
            "{stderr}"
        );
        assert_eq!(fs::read(&active_route).unwrap(), active_bytes);
    }

    let archived = ".ai/work-items/archive/WI-CI-FIX.contract.json";
    let archived_path = fixture.repository.join(archived);
    fs::create_dir_all(archived_path.parent().unwrap()).unwrap();
    fs::rename(&contract, &archived_path).unwrap();
    fs::remove_file(summary).unwrap();
    let archive_receipt = fixture.route(&manifest, "archived-contract-route.json", Some(archived));
    let archive = read_json(&archive_receipt);
    assert_eq!(archive["contractPath"], archived);
    assert_eq!(archive["contractDigest"], active["contractDigest"]);
    assert_eq!(archive["risk"], "low");
    let output = validate(&archive_receipt);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        archive
    );
}

#[cfg(target_os = "linux")]
#[test]
fn gate_plan_distinguishes_missing_summary_from_failed_lookup() {
    let fixture = Fixture::new();
    let contract = fixture.repository.join("docs/standalone.contract.json");
    write_json(&contract, &json!({"risk":"normal"}));
    let manifest = fixture.repository_manifest(
        "summary-read-manifest.json",
        json!([{"category":"fixture", "id":"fixture_true", "minimumProfile":"light", "command":["true"]}]),
    );
    let target = fixture.repository.join("target");
    fs::create_dir(&target).unwrap();
    let plan = |name| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["gate-plan", "--repo"])
            .arg(&fixture.repository)
            .arg("--manifest")
            .arg(&manifest)
            .args([
                "--base",
                &fixture.base,
                "--head",
                &fixture.head,
                "--stage",
                "task",
            ])
            .arg("--contract")
            .arg(&contract)
            .arg("--receipt")
            .arg(target.join(name))
            .output()
            .expect("plan standalone route")
    };
    let output = plan("missing-summary.json");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        read_json(&target.join("missing-summary.json"))["contractPath"],
        "docs/standalone.contract.json"
    );

    let active = fixture.repository.join(".ai/work-items/active");
    fs::create_dir_all(active.parent().unwrap()).unwrap();
    fs::write(&active, b"incomplete directory layout").unwrap();
    let output = plan("unavailable-summary.json");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("\"failureCode\":\"lifecycle_transition_invalid\""),
        "{stderr}"
    );
    assert!(
        stderr.contains("unable to inspect active lifecycle Summary"),
        "{stderr}"
    );
    assert!(!target.join("unavailable-summary.json").exists());
}

#[test]
fn registered_runner_preserves_unicode_route_and_manifest_bytes() {
    let mut fixture = Fixture::new();
    let manifest = fixture.repository_manifest("repository_gate_manifest.json", json!([
        {"category":"fixture", "id":"fixture_source", "minimumProfile":"standard", "command":["git","version"], "dependsOn":["fixture_true"], "impactInputs":["src/**"]},
        {"category":"fixture", "id":"fixture_true", "minimumProfile":"light", "command":["git","--version"], "impactInputs":["docs/**"]}
    ]));
    let mut bytes = fs::read(&manifest).unwrap();
    bytes.extend(std::iter::repeat_n(b' ', 32 * 1024));
    fs::write(&manifest, &bytes).unwrap();
    let unicode_path = "docs/設計.md";
    let git = |args: &[&str]| {
        checked(
            Command::new("git")
                .current_dir(&fixture.repository)
                .args(args),
        )
    };
    git(&["add", "tests/ci/repository_gate_manifest.json"]);
    git(&["commit", "-qm", "register Unicode fixture manifest"]);
    let revision = || {
        String::from_utf8(git(&["rev-parse", "HEAD"]).stdout)
            .unwrap()
            .trim()
            .to_owned()
    };
    fixture.base = revision();
    fs::write(fixture.repository.join(unicode_path), "documentation\n").unwrap();
    git(&["add", "--", unicode_path]);
    git(&["commit", "-qm", "record Unicode document path"]);
    fixture.head = revision();

    #[cfg(target_os = "linux")]
    let stage = "pull_request";
    #[cfg(not(target_os = "linux"))]
    let stage = "pre_ci";
    let route = fixture.plan_stage(&manifest, "unicode-route.json", stage, None);
    let planned = read_json(&route);
    assert_eq!(planned["selectedProfile"], "light");
    assert_eq!(planned["changedPaths"][0], unicode_path);
    assert_eq!(
        planned["manifestDigest"],
        cockpit_core::Digest::sha256_bytes(&bytes).to_string()
    );

    let report_path = fixture.repository.join("target/unicode-report.json");
    #[cfg(target_os = "linux")]
    let output = run(&mut fixture.hosted_runner(&manifest, &route, &report_path));
    #[cfg(not(target_os = "linux"))]
    let output = run(Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["local-gates", "--repo"])
        .arg(&fixture.repository)
        .arg("--manifest")
        .arg(&manifest)
        .args(["--base", &fixture.base, "--stage", stage, "--report"])
        .arg(&report_path));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("git version"),
        "{output:?}"
    );
    let report = read_json(&report_path);
    assert_eq!(report["route"]["manifestDigest"], planned["manifestDigest"]);
    assert_eq!(report["route"]["receiptDigest"], planned["receiptDigest"]);
    assert_eq!(report["launchedGateIds"], json!(["fixture_true"]));
    assert_eq!(report["gates"][0]["state"], "passed");
    assert_eq!(report["gates"][0]["exitCode"], 0);
}

#[test]
fn registered_runner_rejects_an_external_copy_of_the_manifest() {
    let mut fixture = Fixture::new();
    let manifest = fixture.repository_manifest("repository_gate_manifest.json", json!([
        {"category":"fixture", "id":"fixture_source", "minimumProfile":"standard", "command":["git","--version"], "dependsOn":["fixture_true"]},
        {"category":"fixture", "id":"fixture_true", "minimumProfile":"light", "command":ordinary_manifest_command("manifest_ordinary_pr_gate")}
    ]));
    fixture.register_ordinary_pr_manifest(&manifest);
    let mut bytes = fs::read(&manifest).unwrap();
    bytes.extend(std::iter::repeat_n(b' ', 32 * 1024));
    fs::write(&manifest, &bytes).unwrap();
    fs::write(fixture.repository.join("docs/設計.md"), "documentation\n").unwrap();
    checked(Command::new("git").current_dir(&fixture.repository).args([
        "add",
        "docs",
        "tests/ci/repository_gate_manifest.json",
    ]));
    checked(Command::new("git").current_dir(&fixture.repository).args([
        "commit",
        "-qm",
        "bind exact manifest and documentation bytes",
    ]));
    fixture.head = String::from_utf8(
        checked(
            Command::new("git")
                .current_dir(&fixture.repository)
                .args(["rev-parse", "HEAD"]),
        )
        .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let pr_route = fixture.route(&manifest, "current-route.json", None);
    let route = fixture.ordinary_pr_execution_route(&manifest, &pr_route);
    assert_eq!(
        read_json(&route)["manifestDigest"],
        cockpit_core::Digest::sha256_bytes(&bytes).to_string()
    );

    let report_path = fixture
        .repository
        .join("target/outside-manifest-report.json");
    let outside = fixture.path("outside-gates.json");
    fs::write(&outside, bytes).unwrap();
    let output = fixture.execute_ordinary_pr(&outside, &route, &report_path);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let rejected = read_json(&report_path);
    assert_eq!(rejected["failurePhase"], "preflight");
    assert_eq!(rejected["launchedGateIds"], json!([]));
    let diagnostic = if cfg!(target_os = "linux") {
        &rejected["failureMessage"]
    } else {
        &rejected["failureRoots"][0]["detail"]
    };
    assert!(
        diagnostic.as_str().unwrap().contains("gate manifest"),
        "{rejected}"
    );
    assert!(
        !fixture
            .repository
            .join("target/ordinary-pr.observed")
            .exists()
    );
}
