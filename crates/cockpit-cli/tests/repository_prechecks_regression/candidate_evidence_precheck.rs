use super::{git, repository};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const WORKFLOW: &str = ".github/workflows/ci.yml";

fn head(root: &std::path::Path) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout).unwrap().trim().into()
}

#[test]
fn real_candidate_preflight_reports_all_selected_ids_without_executing_extra_gates() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    repository(&root);
    for (path, bytes) in [
        (
            MANIFEST,
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        ),
        (
            WORKFLOW,
            include_bytes!("../../../../.github/workflows/ci.yml").as_slice(),
        ),
        (
            ".github/workflows/release.yml",
            include_bytes!("../../../../.github/workflows/release.yml").as_slice(),
        ),
        (
            ".github/workflows/workflow-observation.yml",
            include_bytes!("../../../../.github/workflows/workflow-observation.yml").as_slice(),
        ),
        (
            ".github/workflows/verification-ci.yml",
            include_bytes!("../../../../.github/workflows/verification-ci.yml").as_slice(),
        ),
        (
            ".github/actions/dependency-audit/action.yml",
            include_bytes!("../../../../.github/actions/dependency-audit/action.yml").as_slice(),
        ),
        (
            ".github/actions/hci-formal/action.yml",
            include_bytes!("../../../../.github/actions/hci-formal/action.yml").as_slice(),
        ),
        (
            cockpit_verification::workflow_structure::EXECUTION_INVENTORY_PATH,
            include_bytes!("../../../../tests/ci/workflow-execution-inventory.json").as_slice(),
        ),
        (
            "rust-toolchain.toml",
            include_bytes!("../../../../rust-toolchain.toml").as_slice(),
        ),
        (".gitignore", b"/target/\n".as_slice()),
        (
            "Cargo.toml",
            b"[package]\nname='diagnostic-fixture'\nversion='0.1.0'\nedition='2024'\n".as_slice(),
        ),
        (
            "Cargo.lock",
            b"version = 4\n\n[[package]]\nname = \"diagnostic-fixture\"\nversion = \"0.1.0\"\n"
                .as_slice(),
        ),
        (
            "src/lib.rs",
            b"pub fn deliberately_unformatted( ) {}\n".as_slice(),
        ),
        ("crates/cockpit-cli/Cargo.toml", b"".as_slice()),
        ("crates/cockpit-verification/Cargo.toml", b"".as_slice()),
    ] {
        let target = root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
    const RELEASE_VERIFICATION: &str = ".github/workflows/release-verification.yml";
    let inventory: Value = serde_json::from_slice(
        &fs::read(root.join(cockpit_verification::workflow_structure::EXECUTION_INVENTORY_PATH))
            .unwrap(),
    )
    .unwrap();
    let path_prefix = format!("{RELEASE_VERIFICATION}:");
    let omitted_entries = inventory
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entry"].as_str().unwrap())
        .filter(|entry| entry.starts_with(&path_prefix))
        .map(|entry| format!("stale workflow execution registration: {entry}"))
        .collect::<BTreeSet<_>>();
    assert!(!omitted_entries.is_empty());
    let manifest = cockpit_verification::gate_plan::load_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let refused = cockpit_verification::workflow_structure::validate_workflow_execution_inventory(
        &root, &manifest,
    )
    .unwrap_err();
    assert_eq!(
        refused.lines().map(str::to_owned).collect::<BTreeSet<_>>(),
        omitted_entries
    );
    fs::write(
        root.join(RELEASE_VERIFICATION),
        include_bytes!("../../../../.github/workflows/release-verification.yml"),
    )
    .unwrap();
    let path = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_proofs.rs";
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(
        target,
        include_bytes!(
            "../../../../tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_proofs.rs"
        ),
    )
    .unwrap();
    let path = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_ci_proofs.rs";
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(
        target,
        include_bytes!(
            "../../../../tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_ci_proofs.rs"
        ),
    )
    .unwrap();
    let path = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_negative_registry.rs";
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, include_bytes!("../../../../tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_negative_registry.rs")).unwrap();
    let path = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_bound_files.rs";
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, include_bytes!("../../../../tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_bound_files.rs")).unwrap();
    let path = "crates/cockpit-cli/tests/formal/parallel_candidate_impact_report.rs";
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(
        target,
        include_bytes!(
            "../../../../crates/cockpit-cli/tests/formal/parallel_candidate_impact_report.rs"
        ),
    )
    .unwrap();
    let path = "crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs";
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(
        target,
        include_bytes!(
            "../../../../crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs"
        ),
    )
    .unwrap();
    git(&root, &["add", "."]);
    git(
        &root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "baseline inputs",
        ],
    );
    let base = head(&root);
    let prior = fs::read_to_string(root.join(WORKFLOW)).unwrap();
    let changed = prior.replacen("name: ai-cockpit quality", "name: Changed fixture", 1);
    assert_ne!(prior, changed);
    fs::write(root.join(WORKFLOW), changed).unwrap();
    let cargo_manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        format!("{cargo_manifest}\n[package.metadata]\nselected = true\n"),
    )
    .unwrap();
    git(&root, &["add", WORKFLOW, "Cargo.toml"]);
    git(
        &root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "workflow change",
        ],
    );
    let candidate = head(&root);
    let short = |head: &str, extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(&root)
            .arg("__source-repository-prechecks")
            .arg("--repo")
            .arg(&root)
            .args([
                "--candidate-base",
                &base,
                "--expected-head",
                head,
                "--candidate-cargo",
            ])
            .arg(root.join("cargo-must-not-start"))
            .args(["--plan-only", "--static-plan-only"])
            .args(extra)
            .output()
            .unwrap()
    };
    let plan = short(&candidate, &[]);
    assert!(plan.status.success(), "{plan:?}");
    let stdout = String::from_utf8_lossy(&plan.stdout);
    let raw = stdout
        .lines()
        .find_map(|line| line.strip_prefix("candidate pre-CI plan (not evidence): "))
        .unwrap();
    let plan: Value = serde_json::from_str(raw).unwrap();
    assert_eq!(plan["headRevision"], candidate);
    assert_eq!(plan["authorizesHandoff"], false);
    assert_eq!(plan["locallyVerifiedGateIds"], serde_json::json!([]));
    assert!(!stdout.contains("verified evidence"));
    assert!(!short(&base, &[]).status.success());
    assert!(
        !short(&candidate, &["--diagnose-from", "workspace_clippy"])
            .status
            .success()
    );

    const PROOF: &str = "crates/cockpit-cli/tests/formal/parallel_candidate_impact_report.rs";
    const POSITIVE_FN: &str =
        "fn candidate_preflight_requires_full_execution_and_exact_complete_evidence(";
    const NEGATIVE_FN: &str = "fn a_descriptive_plan_cannot_authorize_even_with_no_pending_checks(";
    for (path, removed, replacement, diagnostic) in [
        (
            MANIFEST,
            "\"repository_precheck::candidate_effects::tests::candidate_completion_distinguishes_local_from_pending_native_evidence\",",
            "",
            "missing formal preflight native selector",
        ),
        (
            "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_bound_files.rs",
            "\"crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs\",",
            "",
            "missing commit-bound formal preflight source or root",
        ),
        (
            "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_negative_registry.rs",
            "negativeDescriptiveCandidatePreflightHandoff",
            "",
            "missing exact formal preflight registration: negativeDescriptiveCandidatePreflightHandoff",
        ),
        (
            "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_negative_registry.rs",
            "negativeUnboundHostedCandidatePlan",
            "",
            "missing exact formal preflight registration: negativeUnboundHostedCandidatePlan",
        ),
        (
            PROOF,
            "fn hosted_candidate_plan_requires_a_bound_route(",
            "fn unrelated_hosted_plan_proof(",
            "missing or ineligible formal preflight positive function",
        ),
        (PROOF, "", "", "missing regular formal preflight input"),
        (
            PROOF,
            POSITIVE_FN,
            "fn unrelated_positive(",
            "missing or ineligible formal preflight positive function",
        ),
        (
            PROOF,
            POSITIVE_FN,
            concat!(
                "#[cfg(cockpit_verus_short_candidate_preflight_negative)]
    ",
                "fn candidate_preflight_requires_full_execution_and_exact_complete_evidence("
            ),
            "missing or ineligible formal preflight positive function",
        ),
        (
            PROOF,
            NEGATIVE_FN,
            "fn unrelated_negative(",
            "missing or ineligible formal preflight negative function",
        ),
    ] {
        let original = fs::read_to_string(root.join(path)).unwrap();
        if removed.is_empty() {
            fs::remove_file(root.join(path)).unwrap();
        } else {
            assert!(original.contains(removed));
            fs::write(root.join(path), original.replacen(removed, replacement, 1)).unwrap();
        }
        git(&root, &["add", path]);
        git(
            &root,
            &[
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "remove independent evidence",
            ],
        );
        let blocked = short(&head(&root), &[]);
        let stdout = String::from_utf8_lossy(&blocked.stdout);
        let stderr = String::from_utf8_lossy(&blocked.stderr);
        assert!(
            !blocked.status.success() && stderr.contains(diagnostic),
            "{stderr}"
        );
        assert!(
            !stdout.contains("plan (not evidence)") && !stdout.contains("gate passed:"),
            "{stdout}"
        );
        git(&root, &["reset", "--hard", &candidate]);
    }

    let actual = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(&root)
        .arg("__source-repository-prechecks")
        .arg("--repo")
        .arg(&root)
        .args(["--candidate-base", &base, "--expected-head", &candidate])
        .arg("--candidate-cargo")
        .arg(root.join("intentional-missing-cargo"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(actual.stdout).unwrap();
    let stderr = String::from_utf8(actual.stderr).unwrap();
    assert!(!actual.status.success(), "{stdout}");
    assert!(stderr.contains("resolve selected host Cargo"), "{stderr}");
    assert!(!stdout.contains("candidate gate passed:"), "{stdout}");
    let raw = stdout
        .lines()
        .find_map(|line| line.strip_prefix("candidate pre-CI selected evidence: "))
        .expect("no actual candidate evidence projection");
    let report: Value = serde_json::from_str(raw).unwrap();
    assert_eq!(report["baseRevision"], base);
    assert_eq!(report["headRevision"], candidate);
    let behavior = report["requiredBehaviorEvidence"]
        .as_array()
        .expect("candidate preflight must disclose affected executable regressions");
    assert!(
        behavior.iter().any(|row| {
            row["checkId"] == "ci_native_task_parity"
                && row["testTarget"] == "contract_amendment_processes"
                && row["matchedInputs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == WORKFLOW)
                && row["state"] == "pending_execution"
        }),
        "{behavior:?}"
    );
    assert_eq!(report["behaviorEvidenceState"], "pending");

    let diagnose = |id: &str, hosted: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        if hosted {
            command.env("GITHUB_ACTIONS", "true");
        } else {
            command.env_remove("GITHUB_ACTIONS");
        }
        command
            .current_dir(&root)
            .arg("__source-repository-prechecks")
            .arg("--repo")
            .arg(&root)
            .args(["--candidate-base", &base, "--expected-head", &candidate])
            .args(["--candidate-cargo", env!("CARGO"), "--diagnose-from", id])
            .output()
            .unwrap()
    };
    let hosted = diagnose("not-an-executable-check", true);
    assert!(!hosted.status.success());
    let hosted_stderr = String::from_utf8_lossy(&hosted.stderr);
    assert!(
        hosted_stderr.contains("candidate diagnostic continuation is local only"),
        "{hosted_stderr}"
    );

    let unknown = diagnose("not-an-executable-check", false);
    assert!(!unknown.status.success());
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("diagnostic check is not executable"),
        "{}",
        String::from_utf8_lossy(&unknown.stderr)
    );

    let suffix = diagnose("workspace_clippy", false);
    let suffix_stdout = String::from_utf8_lossy(&suffix.stdout);
    let suffix_stderr = String::from_utf8_lossy(&suffix.stderr);
    assert!(!suffix.status.success(), "{suffix_stdout}\n{suffix_stderr}");
    assert!(
        suffix_stdout
            .contains("candidate diagnostic pending (not executed): ci_dependency_direction"),
        "{suffix_stderr}"
    );
    assert!(
        suffix_stderr.contains("required candidate check workspace_format did not pass"),
        "{suffix_stderr}"
    );
    assert!(
        suffix_stdout.contains("candidate diagnostic executed successfully: workspace_clippy"),
        "{suffix_stdout}\n{suffix_stderr}"
    );
    assert!(!suffix_stdout.contains("candidate pre-CI verified evidence:"));
    assert!(!suffix_stdout.contains("candidate gate passed:"));

    let expected: Value = serde_json::from_slice(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let fallback = expected["prePushRegressions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "cli_workspace_fallback_native_isolation_pre_push")
        .expect("native isolation pre-push registration");
    assert!(
        fallback["impactInputs"].as_array().unwrap().iter().any(|path| {
            path == "crates/cockpit-cli/src/local_repository_gates/workspace_isolated_materialization/fork_join.rs"
        }),
        "a nested-only fixture change must select the diagnostic target: {fallback}"
    );
    let expected = expected["gates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gate| gate["id"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    let pending = report["pendingGateIds"].as_array().unwrap();
    let actual = pending
        .iter()
        .map(|gate| gate.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, expected);
    assert_eq!(pending.len(), expected.len());
    assert!(actual.contains("conformance_cross_wi_coordination_processes"));
    assert!(
        report["locallyVerifiedGateIds"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let prior = fs::read(root.join(MANIFEST)).unwrap();
    for change in ["unsorted", "wrong-selector"] {
        let mut changed: Value = serde_json::from_slice(&prior).unwrap();
        let gates = changed["gates"].as_array_mut().unwrap();
        if change == "unsorted" {
            gates.swap(0, 1);
        } else {
            let gate = gates
                .iter_mut()
                .find(|gate| gate["id"] == "ci_workflow_acceptance_wiring_fixtures")
                .unwrap();
            *gate["command"].as_array_mut().unwrap().last_mut().unwrap() =
                serde_json::json!("not_an_actual_selector");
        }
        fs::write(root.join(MANIFEST), serde_json::to_vec(&changed).unwrap()).unwrap();
        git(&root, &["add", MANIFEST]);
        git(
            &root,
            &["-c", "commit.gpgsign=false", "commit", "-qm", change],
        );
        let result = short(&head(&root), &[]);
        assert!(!result.status.success(), "{result:?}");
        assert!(!String::from_utf8_lossy(&result.stdout).contains("plan (not evidence)"));
    }
    fixed_workflows_follow_committed_registration_changes(&root, &base);
}

fn fixed_workflows_follow_committed_registration_changes(root: &std::path::Path, start: &str) {
    use cockpit_verification::gate_plan::{
        NativeExecutionHost, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest,
    };
    use sha2::{Digest, Sha256};
    use std::io::Read;

    const RETIREMENTS: &str = "tests/ci/retired_features.json";
    const RETIRED: &str = "synthetic_retired_preflight_fixture";
    const SUCCESSOR: &str = "ci_workflow_acceptance_wiring_fixtures";
    const REPORT: &str = "candidate pre-CI plan (not evidence): ";
    let trusted = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let native_index = trusted
        .pre_push_regressions
        .iter()
        .position(|row| {
            row.native_platform.is_some()
                && !row.exact_tests.is_empty()
                && !row.can_execute_on(NativeExecutionHost::current())
        })
        .expect("at least one real registered foreign-host exact native check");
    let registered = &trusted.pre_push_regressions[native_index];
    let runtime = std::path::Path::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .canonicalize()
        .unwrap();
    let digest = || {
        let mut hash = Sha256::new();
        let mut file = fs::File::open(&runtime).unwrap();
        let mut buffer = [0_u8; 8192];
        loop {
            let count = file.read(&mut buffer).unwrap();
            if count == 0 {
                return hash.finalize();
            }
            hash.update(&buffer[..count]);
        }
    };
    let runtime_fingerprint = digest();
    let commit_manifest = |bytes: &[u8], message: &str| {
        fs::write(root.join(MANIFEST), bytes).unwrap();
        git(root, &["add", MANIFEST]);
        git(
            root,
            &["-c", "commit.gpgsign=false", "commit", "-qm", message],
        );
        head(root)
    };
    let planner = |base: &str, candidate: &str| {
        Command::new(&runtime)
            .current_dir(root)
            .args(["__source-repository-prechecks", "--repo"])
            .arg(root)
            .args([
                "--candidate-base",
                base,
                "--expected-head",
                candidate,
                "--candidate-cargo",
            ])
            .arg(root.join("cargo-must-not-start"))
            .args(["--plan-only", "--static-plan-only"])
            .output()
            .unwrap()
    };
    for (operation, delta) in [
        ("add", [1, 0, 0, 0]),
        ("modify", [0, 1, 0, 0]),
        ("delete", [0, 0, 1, 1]),
    ] {
        git(root, &["checkout", "-q", "--detach", start]);
        fs::write(
            root.join(RETIREMENTS),
            serde_json::to_vec(&serde_json::json!({
                "schemaVersion": 1,
                "features": [{
                    "id": "synthetic-retired-fixture",
                    "replacement": "existing local behavior verification",
                    "regressionGateIds": [SUCCESSOR],
                    "surfaces": [{"path": "src/lib.rs", "retiredText": "retired-fixture-marker"}],
                    "history": [],
                }],
                "preparedObligationRetirements": [{
                    "kind": "pre_push",
                    "retiredId": RETIRED,
                    "featureId": "synthetic-retired-fixture",
                    "successorGateId": SUCCESSOR,
                }],
            }))
            .unwrap(),
        )
        .unwrap();
        git(root, &["add", RETIREMENTS]);
        git(
            root,
            &[
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "trusted prepared retirement fixture",
            ],
        );
        let seed = head(root);
        let mut stale = trusted.clone();
        match operation {
            "add" => {
                stale.pre_push_regressions.remove(native_index);
            }
            "modify" => {
                stale.pre_push_regressions[native_index]
                    .reason
                    .push_str(" (previous fixture registration)");
            }
            "delete" => {
                let mut previous = registered.clone();
                previous.id = RETIRED.into();
                stale.pre_push_regressions.push(previous);
            }
            _ => unreachable!(),
        }
        let stale_manifest = serde_json::to_vec(&stale).unwrap();
        assert_ne!(load_manifest(&stale_manifest).unwrap(), trusted);
        let base = commit_manifest(&stale_manifest, "prior registration");
        let refused = planner(&seed, &base);
        assert!(!refused.status.success(), "{operation}: {refused:?}");
        assert!(
            String::from_utf8_lossy(&refused.stderr)
                .contains("candidate evidence inventory differs from its trusted registration"),
            "{operation}: {refused:?}"
        );
        assert!(!String::from_utf8_lossy(&refused.stdout).contains(REPORT));

        let candidate = commit_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST, operation);
        assert_ne!(candidate, base);
        let changed = Command::new("git")
            .current_dir(root)
            .args(["diff", "--name-only", &base, &candidate, "--"])
            .output()
            .unwrap();
        assert!(changed.status.success());
        assert_eq!(String::from_utf8(changed.stdout).unwrap().trim(), MANIFEST);
        assert!(fs::read(root.join(MANIFEST)).unwrap() == REGISTERED_REPOSITORY_GATE_MANIFEST);
        let result = planner(&base, &candidate);
        assert!(result.status.success(), "{operation}: {result:?}");
        let stdout = String::from_utf8(result.stdout).unwrap();
        let raw = stdout
            .lines()
            .filter_map(|line| line.strip_prefix(REPORT))
            .collect::<Vec<_>>();
        let [json] = raw.as_slice() else {
            panic!("{operation}: missing or duplicate preflight plan");
        };
        let plan: Value = serde_json::from_str(json).unwrap();
        assert_eq!(plan["headRevision"], candidate);
        assert_eq!(plan["baseRevision"], base);
        assert_eq!(plan["authorizesHandoff"], false);
        assert_eq!(plan["locallyVerifiedGateIds"], serde_json::json!([]));
        for (key, count) in [
            "added",
            "registrationChanged",
            "removed",
            "retirementChecksPending",
        ]
        .into_iter()
        .zip(delta)
        {
            assert_eq!(plan["twoTreeObligationDelta"][key], count, "{operation}");
        }
        let rows = plan["requiredBehaviorEvidence"].as_array().unwrap();
        assert!(rows.iter().all(|row| row["checkId"] != RETIRED));
        assert!(plan["selectorInventory"].get(RETIRED).is_none());
        let actual = rows
            .iter()
            .filter(|row| row["checkId"] == registered.id)
            .collect::<Vec<_>>();
        let [foreign] = actual.as_slice() else {
            panic!("{operation}: missing or duplicate native registration");
        };
        assert_eq!(foreign["state"], "pending_required_native_host");
        assert_eq!(
            foreign["exactTests"],
            serde_json::json!(registered.exact_tests)
        );
        assert_eq!(
            foreign["plannedCargoArguments"],
            serde_json::json!(registered.arguments())
        );
        assert_eq!(foreign["matchedInputs"], serde_json::json!([MANIFEST]));
        assert!(plan["selectorInventory"].get(&registered.id).is_none());
        if operation == "delete" {
            assert!(
                rows.iter()
                    .any(|row| row["checkId"] == SUCCESSOR && row["state"] == "pending_execution")
            );
        }
    }
    git(root, &["checkout", "-q", "--detach", start]);
    assert_eq!(digest(), runtime_fingerprint);
}

#[test]
fn unregistered_behavior_input_blocks_real_candidate_handoff_before_running_cargo() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    repository(&root);
    for (path, bytes) in [
        (
            MANIFEST,
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        ),
        (WORKFLOW, b"name: Fixture\njobs: {}\n".as_slice()),
        ("crates/cockpit-cli/Cargo.toml", b"".as_slice()),
        ("crates/cockpit-verification/Cargo.toml", b"".as_slice()),
    ] {
        let target = root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
    git(&root, &["add", "."]);
    git(
        &root,
        &["-c", "commit.gpgsign=false", "commit", "-qm", "baseline"],
    );
    let base = head(&root);
    fs::write(root.join("Makefile"), "check:\n\tprintf test\n").unwrap();
    git(&root, &["add", "Makefile"]);
    git(
        &root,
        &["-c", "commit.gpgsign=false", "commit", "-qm", "new entry"],
    );
    let candidate = head(&root);
    let blocked_plan = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(&root)
        .arg("__source-repository-prechecks")
        .arg("--repo")
        .arg(&root)
        .args([
            "--candidate-base",
            &base,
            "--expected-head",
            &candidate,
            "--candidate-cargo",
        ])
        .arg(root.join("must-not-run"))
        .args(["--plan-only", "--static-plan-only"])
        .output()
        .unwrap();
    let plan_error = String::from_utf8_lossy(&blocked_plan.stderr);
    assert!(!blocked_plan.status.success());
    assert!(
        plan_error.contains("Makefile") && plan_error.contains("map the affected inputs"),
        "{plan_error}"
    );
    assert!(!String::from_utf8_lossy(&blocked_plan.stdout).contains("plan (not evidence)"));
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(&root)
        .arg("__source-repository-prechecks")
        .arg("--repo")
        .arg(&root)
        .args(["--candidate-base", &base, "--expected-head", &candidate])
        .arg("--candidate-cargo")
        .arg(root.join("must-not-run"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(!result.status.success(), "{stdout}");
    assert!(
        stderr.contains("candidate behavior evidence pending") && stderr.contains("Makefile"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("resolve selected host Cargo") && !stdout.contains("gate passed:"),
        "{stdout} {stderr}"
    );
    let line = stdout
        .lines()
        .find_map(|line| line.strip_prefix("candidate pre-CI selected evidence: "))
        .unwrap();
    let report: Value = serde_json::from_str(line).unwrap();
    assert_eq!(report["headRevision"], candidate);
    assert_eq!(report["behaviorEvidenceState"], "pending");
    assert_eq!(
        report["unmappedBehaviorInputs"],
        serde_json::json!(["Makefile"])
    );
}

#[test]
fn committed_source_policy_runs_before_candidate_selection_and_cargo() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    repository(&root);
    for (path, bytes) in [
        (
            WORKFLOW,
            b"name: source policy fixture\njobs: {}\n".as_slice(),
        ),
        (MANIFEST, b"{\"gates\":[],\"schemaVersion\":0}\n".as_slice()),
        ("crates/cockpit-cli/Cargo.toml", b"".as_slice()),
        ("crates/cockpit-verification/Cargo.toml", b"".as_slice()),
        ("src/policy_probe.rs", b"pub fn accepted() {}\n".as_slice()),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    let commit = |message| {
        git(&root, &["add", "."]);
        git(
            &root,
            &["-c", "commit.gpgsign=false", "commit", "-qm", message],
        );
        head(&root)
    };
    let base = commit("source policy fixture");
    let invoke = |candidate: &str| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(&root)
            .args(["__source-repository-prechecks", "--repo"])
            .arg(&root)
            .args(["--candidate-base", &base, "--expected-head", candidate])
            .arg("--candidate-cargo")
            .arg(root.join("cargo-must-not-start"))
            .env("RUSTFLAGS", "-D warnings")
            .env("RUSTDOCFLAGS", "-D warnings")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTDOCFLAGS")
            .output()
            .unwrap()
    };
    let positive = invoke(&base);
    let positive_out = String::from_utf8(positive.stdout).unwrap();
    let positive_err = String::from_utf8(positive.stderr).unwrap();
    assert_eq!(positive.status.code(), Some(1), "{positive_err}");
    assert!(
        positive_out.contains(&format!(
            "candidate committed source policy passed: {base}..{base}"
        )),
        "{positive_out} {positive_err}"
    );
    assert!(!positive_out.contains("candidate pre-CI verified evidence:"));
    assert!(
        positive_err.contains("unsupported gate manifest schemaVersion"),
        "{positive_err}"
    );
    assert!(!positive_err.contains("resolve selected host Cargo"));

    let blocked_path = "src/policy_probe.rs";
    fs::write(
        root.join(blocked_path),
        concat!(
            "pub fn marker() { let _ = std::process::Command",
            "::new(\"bash\").status(); }\n"
        ),
    )
    .unwrap();
    let blocked_head = commit("committed interpreter marker");
    let blocked = invoke(&blocked_head);
    let blocked_out = String::from_utf8(blocked.stdout).unwrap();
    let blocked_err = String::from_utf8(blocked.stderr).unwrap();
    assert_eq!(blocked.status.code(), Some(1), "{blocked_err}");
    assert!(
        blocked_err.contains("committed first-party source policy rejected or unavailable")
            && blocked_err.contains("first-party interpreter launch detected")
            && blocked_err.contains(blocked_path),
        "{blocked_out} {blocked_err}"
    );
    assert!(!blocked_err.contains("resolve selected host Cargo"));
    assert!(!blocked_out.contains("candidate committed source policy passed"));
    assert!(!blocked_out.contains("candidate pre-CI selected evidence"));
    assert!(!blocked_out.contains("candidate gate passed"));
}
