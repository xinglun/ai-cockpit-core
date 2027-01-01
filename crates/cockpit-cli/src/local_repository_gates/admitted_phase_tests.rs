use super::*;

#[test]
fn actual_evaluator_keeps_admitted_branch_raw_and_never_launches_with_missing_or_red_prefix() {
    use std::cell::Cell;

    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().canonicalize().unwrap();
    let tested_revision = "12".repeat(20);
    let prepared = registered_fixture(repo.clone(), tested_revision.clone());
    let calls = Cell::new(0);
    let launcher = |_: &Prepared, gate: &GateDefinition, _: Option<Instant>, _: Option<&Path>| {
        calls.set(calls.get() + 1);
        let (program, arguments) = gate.command.split_first().unwrap();
        let output = Command::new(program)
            .args(arguments)
            .current_dir(&repo)
            .output()?;
        assert!(output.stdout.starts_with(b"git version "));
        Ok(GateExecution {
            exit_code: output.status.code(),
            timed_out: false,
            cleanup_uncertain: false,
            interrupted: false,
            stdout: String::from_utf8(output.stdout)?,
            stderr: String::from_utf8(output.stderr)?,
        })
    };
    let ids = ["ordinary_phase_fixture", "ordinary_phase_after_fixture"].map(str::to_owned);
    let run = |prefix: &BTreeMap<String, Value>, phase_ids, deadline| {
        execute_admitted(
            &prepared,
            Some(AdmittedPhaseEvaluation {
                exact_route_digest: &prepared.route.receipt_digest,
                exact_manifest_digest: &prepared.route.manifest_digest,
                tested_revision: &tested_revision,
                order: phase_ids,
                prefix_terminals: prefix,
                remaining_deadline: deadline,
            }),
            launcher,
        )
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut prefix = BTreeMap::new();
    assert!(run(&prefix, &ids, deadline).is_err());
    for id in [
        "ci_repository_prechecks",
        "docs_governance_integrity",
        "workspace_clippy",
        "workspace_format",
    ] {
        prefix.insert(id.into(), json!({"id":id,"state":"passed","exitCode":0}));
    }
    prefix.get_mut("docs_governance_integrity").unwrap()["state"] = json!("failed");
    assert!(run(&prefix, &ids, deadline).is_err());
    assert_eq!(calls.get(), 0);
    prefix.get_mut("docs_governance_integrity").unwrap()["state"] = json!("passed");
    assert_eq!(
        run(&prefix, &ids, Instant::now()).unwrap().0["complete"],
        false
    );
    assert_eq!(calls.get(), 0);
    let (raw, interrupted) = run(&prefix, &ids, deadline).unwrap();
    assert!(!interrupted);
    assert_eq!(raw["kind"], "ordinary_gate_phase_observation");
    assert_eq!(raw["complete"], true);
    assert_eq!(raw["gates"][0]["state"], "passed");
    assert_eq!(raw["launchedGateIds"], json!(ids));
    assert_eq!(calls.get(), 2);
    let deadline = Instant::now() + Duration::from_millis(200);
    let (late, _) = execute_admitted(
        &prepared,
        Some(AdmittedPhaseEvaluation {
            exact_route_digest: &prepared.route.receipt_digest,
            exact_manifest_digest: &prepared.route.manifest_digest,
            tested_revision: &tested_revision,
            order: &ids,
            prefix_terminals: &prefix,
            remaining_deadline: deadline,
        }),
        |prepared, gate, bound, report| {
            assert_eq!(bound, Some(deadline));
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            launcher(prepared, gate, bound, report)
        },
    )
    .unwrap();
    assert_eq!(late["complete"], false);
    assert_eq!(late["gates"][0]["state"], "failed");
    assert_eq!(late["gates"][0]["timedOut"], true);
    assert_eq!(late["launchedGateIds"], json!([ids[0]]));
    assert_eq!(calls.get(), 3);
    assert!(!prepared.report_path.exists());
}

#[test]
fn private_workspace_coverage_never_uses_the_canonical_report() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("target");
    fs::create_dir(&target).unwrap();
    let canonical = target.join("workspace-package-coverage.json");
    let staged = target.join("staged.json");
    let mut value = json!({
        "schemaVersion":1, "state":"passed", "complete":true, "coverage":"workspace_complete",
        "planned":["sample"], "executed":["sample"], "omitted":[]
    });
    fs::write(&canonical, serde_json::to_vec(&value).unwrap()).unwrap();
    use crate::workspace_package_runner::passed_workspace_coverage_digest_at;
    assert!(passed_workspace_coverage_digest_at(&root, &staged, true).is_err());
    value["complete"] = json!(false);
    value["coverage"] = json!("development_partial");
    fs::write(&staged, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(passed_workspace_coverage_digest_at(&root, &staged, true).is_err());
    value["complete"] = json!(true);
    value["coverage"] = json!("workspace_complete");
    let bytes = serde_json::to_vec(&value).unwrap();
    fs::write(&staged, &bytes).unwrap();
    assert_eq!(
        passed_workspace_coverage_digest_at(&root, &staged, true).unwrap(),
        format!("sha256:{:x}", Sha256::digest(&bytes))
    );
    let live = crate::workspace_package_runner::read_workspace_coverage_at(&root, &staged, true)
        .expect("capture exact private bytes while owner still holds the path");
    fs::remove_file(&staged).unwrap();
    assert_eq!(live.bytes, bytes);
    assert!(live.matches_digest(&live.digest));
    assert!(!live.matches_digest("sha256:not-the-owned-result"));
}

pub(super) fn registered_fixture(repo: PathBuf, tested_revision: String) -> Prepared {
    use cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let mut manifest: GateManifest =
        serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let order = [
        "ci_repository_prechecks",
        "docs_governance_integrity",
        "workspace_clippy",
        "workspace_format",
        "workspace_package_tests",
        "ordinary_phase_fixture",
        "ordinary_phase_after_fixture",
    ]
    .map(str::to_owned)
    .to_vec();
    manifest.gates.retain(|gate| order.contains(&gate.id));
    manifest.gates.push(
        serde_json::from_value(json!({
            "id":"ordinary_phase_fixture","category":"verification","command":["git","--version"],
            "dependsOn":["workspace_format"]
        }))
        .unwrap(),
    );
    manifest.gates.push(
        serde_json::from_value(json!({
            "id":"ordinary_phase_after_fixture","category":"verification","command":["git","--version"],
            "dependsOn":["ordinary_phase_fixture"]
        }))
        .unwrap(),
    );
    let mut wire_manifest = serde_json::to_value(&manifest).unwrap();
    for gate in wire_manifest["gates"].as_array_mut().unwrap() {
        let wire_fields = gate.as_object_mut().unwrap();
        for optional_list in ["covers", "impactInputs"] {
            if wire_fields.get(optional_list).is_some_and(Value::is_null) {
                wire_fields.remove(optional_list);
            }
        }
    }
    let manifest_bytes = serde_json::to_vec(&wire_manifest).unwrap();
    assert_eq!(
        crate::repository_gate_inventory::parse_manifest(&manifest_bytes).unwrap(),
        manifest,
    );
    let manifest_digest = format!("sha256:{:x}", Sha256::digest(&manifest_bytes));
    let route = GatePlan {
        schema_version: 1,
        kind: "gate-plan".into(),
        base_revision: "34".repeat(20),
        head_revision: tested_revision.clone(),
        stage: "pull_request".into(),
        risk: String::new(),
        requested_risk: String::new(),
        requested_profile: None,
        manifest_digest,
        changed_paths: vec![],
        contract_path: None,
        contract_digest: None,
        automatic_profile: String::new(),
        path_decisions: vec![],
        reasons: vec![],
        required_gate_ids: order.clone(),
        execution_order: order.clone(),
        selected_profile: String::new(),
        receipt_digest: format!("sha256:{}", "1".repeat(64)),
    };
    Prepared {
        repository: repo.clone(),
        manifest_path: repo.join("manifest.json"),
        manifest_bytes,
        manifest,
        route_path: repo.join("route.json"),
        route,
        development: None,
        route_binding: json!({}),
        execution_order: order,
        report_path: repo.join("must-not-publish.json"),
        artifact_root: repo.join("artifact"),
        binary: std::env::current_exe().unwrap(),
        #[cfg(target_os = "linux")]
        initial_hosted_impact: None,
        execution: Execution::Local {
            run_directory: repo.clone(),
            timeout: Duration::from_secs(5),
        },
    }
}

#[cfg(unix)]
mod prerequisite_report_witness {
    use super::*;
    use cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    use std::os::unix::fs::PermissionsExt;

    const RUNNER: &str = "workspace_package_tests";
    const PRECHECKS: &str = "ci_repository_prechecks";
    const DOCS: &str = "docs_governance_integrity";
    const CASES: [(&str, &str); 6] = [
        ("ci_hci_human_takeover_outcome", PRECHECKS),
        ("ci_hci_published_predecessor_exit", PRECHECKS),
        ("ci_hci_work_item_retry_summary", PRECHECKS),
        ("ci_hci_workspace_timeout_cli", PRECHECKS),
        ("ci_retired_feature_policy_regression", PRECHECKS),
        ("release_adopter_receipt_schema", DOCS),
    ];
    const REGISTERED_ORDER: [&str; 5] = [
        PRECHECKS,
        DOCS,
        "workspace_clippy",
        "workspace_format",
        RUNNER,
    ];

    #[derive(Clone, Copy)]
    enum Outcome {
        Pass,
        Fail,
        LaunchError,
        Interrupted,
        CleanupUncertain,
    }

    #[test]
    #[ignore = "synthetic local report writer process helper"]
    fn witness_report_writer() {
        assert_eq!(crate::repository_gate_report::run(|_| Ok(Vec::new())), 0);
    }

    fn witness(stage: &str) -> (tempfile::TempDir, Prepared) {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().canonicalize().unwrap();
        let mut prepared = registered_fixture(repo.clone(), "12".repeat(20));
        let registered: GateManifest =
            serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        prepared.manifest.gates.extend(
            registered
                .gates
                .into_iter()
                .filter(|gate| CASES.iter().any(|(case, _)| gate.id == *case)),
        );
        prepared.execution_order = REGISTERED_ORDER.map(str::to_owned).to_vec();
        prepared.route.stage = stage.into();
        prepared.route_binding = super::super::base_route_binding(&prepared.route);
        prepared.report_path = repo.join("report.json");
        prepared.artifact_root = repo.join("target/artifact");
        let helper = format!(
            "{}::witness_report_writer",
            module_path!().split_once("::").unwrap().1
        );
        let binary = repo.join("synthetic-runtime.sh");
        fs::write(
            &binary,
            format!(
                "#!/bin/sh\ncase \"$1\" in\n__repository-gate-report) exec '{}' '{helper}' --exact --ignored --nocapture ;;\nimpact-plan) echo 'synthetic impact rejection' >&2; exit 1 ;;\n*) exit 2 ;;\nesac\n",
                std::env::current_exe().unwrap().display()
            ),
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        prepared.binary = binary;
        (temp, prepared)
    }

    fn development(prepared: &mut Prepared) {
        let receipt = serde_json::from_value(json!({
            "schemaVersion":1, "kind":"synthetic", "routeReceiptDigest":prepared.route.receipt_digest,
            "manifestDigest":prepared.route.manifest_digest, "baseRevision":prepared.route.base_revision,
            "headRevision":prepared.route.head_revision, "changedPaths":[], "finalCandidate":false,
            "mode":"full", "selectedGateIds":prepared.execution_order,
            "executionOrder":prepared.execution_order, "reason":"synthetic", "receiptDigest":"synthetic"
        }))
        .unwrap();
        prepared.development = Some(super::super::DevelopmentDispatch {
            path: prepared.repository.join("impact.json"),
            receipt,
        });
    }

    fn gate_mut<'a>(prepared: &'a mut Prepared, id: &str) -> &'a mut GateDefinition {
        prepared
            .manifest
            .gates
            .iter_mut()
            .find(|gate| gate.id == id)
            .unwrap()
    }

    fn launch(outcome: Outcome) -> Result<GateExecution> {
        if matches!(outcome, Outcome::LaunchError) {
            anyhow::bail!("synthetic launch error");
        }
        Ok(GateExecution {
            exit_code: Some(i32::from(matches!(outcome, Outcome::Fail))),
            timed_out: false,
            cleanup_uncertain: matches!(outcome, Outcome::CleanupUncertain),
            interrupted: matches!(outcome, Outcome::Interrupted),
            stdout: String::new(),
            stderr: String::new(),
        })
    }

    fn evaluate(prepared: &Prepared, target: &str, outcome: Outcome) -> Value {
        execute_admitted(prepared, None, |_, gate, _, _| {
            launch(if gate.id == target {
                outcome
            } else {
                Outcome::Pass
            })
        })
        .unwrap()
        .0
    }

    fn row<'a>(report: &'a Value, id: &str) -> Option<&'a Value> {
        report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
    }

    fn expected(
        prechecks: std::result::Result<&str, &str>,
        docs: std::result::Result<&str, &str>,
    ) -> Value {
        Value::Array(
            CASES
                .iter()
                .map(|(case, prerequisite)| {
                    let fact = if *prerequisite == PRECHECKS {
                        prechecks
                    } else {
                        docs
                    };
                    json!({
                        "gateId": case,
                        "prerequisite": prerequisite,
                        "observation": if fact.is_ok() { "observed" } else { "not_run" },
                        "reason": fact.err(),
                        "prerequisiteState": fact.unwrap_or("unknown"),
                    })
                })
                .collect(),
        )
    }

    fn uniform(reason: &str) -> Value {
        expected(Err(reason), Err(reason))
    }

    #[test]
    fn development_final_revalidation_keeps_observed_row_in_failed_report() {
        let (_temp, mut prepared) = witness("pull_request");
        development(&mut prepared);
        let report = evaluate(&prepared, "", Outcome::Pass);
        let runner = row(&report, RUNNER).unwrap();
        assert_eq!(
            runner["prerequisiteObservations"],
            expected(Ok("passed"), Ok("passed"))
        );
        assert_eq!(runner["state"], "passed");
        assert_eq!(runner["exitCode"], 0);
        assert_eq!(
            runner["dependsOn"],
            json!(["workspace_clippy", "workspace_format"])
        );
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failurePhase"], "execution");
        assert_eq!(report["launchedGateIds"], json!(REGISTERED_ORDER));
        assert_eq!(report["executionOrder"], json!(REGISTERED_ORDER));
        assert!(report.get("impactHandoff").is_none());
        let roots = report["failureRoots"].as_array().unwrap();
        assert_eq!(roots.len(), 1, "{roots:?}");
        assert_eq!(roots[0]["code"], "impact_snapshot_stale");
        assert_eq!(roots[0]["gateId"], "execution");
        assert_eq!(
            roots[0]["remediation"],
            "restore a stable checkout and plan a new impact route before rerunning"
        );
        assert!(
            roots[0]["detail"]
                .as_str()
                .unwrap()
                .contains("synthetic impact rejection")
        );
    }

    #[test]
    fn merge_final_revalidation_never_reports_an_observed_runner_row() {
        let (_temp, mut prepared) = witness("merge");
        let repo = prepared.repository.clone();
        for arguments in [
            vec!["init", "--quiet"],
            vec![
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "fixture",
            ],
        ] {
            assert!(
                Command::new("git")
                    .args(arguments)
                    .current_dir(&repo)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        prepared.route_binding = super::super::base_route_binding(&prepared.route);
        let report = evaluate(&prepared, "", Outcome::Pass);
        let runner = row(&report, RUNNER).unwrap();
        assert_eq!(
            runner["prerequisiteObservations"],
            uniform("route_without_closure_check")
        );
        assert_eq!(runner["state"], "passed");
        assert_eq!(runner["exitCode"], 0);
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failurePhase"], "execution");
        assert_eq!(report["launchedGateIds"], json!(REGISTERED_ORDER));
        assert!(report.get("impactHandoff").is_none());
        let roots = report["failureRoots"].as_array().unwrap();
        assert_eq!(roots.len(), 1, "{roots:?}");
        assert_eq!(roots[0]["code"], "merge_snapshot_stale");
        assert_eq!(roots[0]["gateId"], "execution");
        assert_eq!(
            roots[0]["remediation"],
            "restore a stable checkout and plan a new merge route before rerunning"
        );
        assert!(
            roots[0]["detail"]
                .as_str()
                .unwrap()
                .contains("merge route receipt does not match the current HEAD"),
            "{roots:?}"
        );
    }

    #[test]
    fn recorded_prerequisite_states_are_projected_without_changing_the_run() {
        for (outcome, state) in [(Outcome::Fail, "failed"), (Outcome::LaunchError, "failed")] {
            let (_temp, mut prepared) = witness("pull_request");
            development(&mut prepared);
            gate_mut(&mut prepared, RUNNER).depends_on.clear();
            let report = evaluate(&prepared, PRECHECKS, outcome);
            assert_eq!(row(&report, PRECHECKS).unwrap()["state"], state);
            assert_eq!(row(&report, DOCS).unwrap()["state"], "blocked");
            let runner = row(&report, RUNNER).unwrap();
            assert_eq!(
                runner["prerequisiteObservations"],
                expected(Ok(state), Ok("blocked"))
            );
            assert_eq!(runner["state"], "passed");
            assert_eq!(report["launchedGateIds"], json!([PRECHECKS, RUNNER]));
            assert_eq!(report["state"], "failed");
        }

        let (_temp, mut prepared) = witness("pull_request");
        development(&mut prepared);
        gate_mut(&mut prepared, RUNNER).depends_on.clear();
        prepared.execution_order.retain(|id| id != PRECHECKS);
        let report = evaluate(&prepared, "", Outcome::Pass);
        assert_eq!(
            row(&report, RUNNER).unwrap()["prerequisiteObservations"],
            expected(Err("prerequisite_result_absent"), Ok("passed"))
        );
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn platform_pending_prerequisite_is_projected_as_recorded() {
        let (_temp, mut prepared) = witness("pre_ci");
        development(&mut prepared);
        gate_mut(&mut prepared, RUNNER).depends_on.clear();
        gate_mut(&mut prepared, PRECHECKS).command = [
            "cargo",
            "test",
            "-p",
            "cockpit-cli",
            "--test",
            "governance_integrity_fixture_tool",
            "--",
            "--native-event-metadata-regression",
        ]
        .map(str::to_owned)
        .to_vec();
        let report = evaluate(&prepared, "", Outcome::Pass);
        assert_eq!(
            row(&report, RUNNER).unwrap()["prerequisiteObservations"],
            expected(Ok("not_applicable"), Ok("blocked"))
        );
        assert_eq!(report["launchedGateIds"], json!([RUNNER]));
    }

    #[test]
    fn undispatched_or_unlaunched_runner_is_not_run() {
        let (_temp, mut prepared) = witness("pull_request");
        development(&mut prepared);
        let report = evaluate(&prepared, PRECHECKS, Outcome::Fail);
        let runner = row(&report, RUNNER).unwrap();
        assert_eq!(runner["state"], "blocked");
        assert_eq!(runner["failureCode"], "prerequisite_failed");
        assert_eq!(
            runner["prerequisiteObservations"],
            uniform("runner_not_dispatched")
        );
        assert_eq!(report["launchedGateIds"], json!([PRECHECKS]));

        let (_temp, mut prepared) = witness("pull_request");
        development(&mut prepared);
        let report = evaluate(&prepared, RUNNER, Outcome::LaunchError);
        let runner = row(&report, RUNNER).unwrap();
        assert_eq!(runner["state"], "failed");
        assert_eq!(runner["launchError"], "gate command could not be started");
        assert_eq!(
            runner["prerequisiteObservations"],
            uniform("runner_launch_error")
        );
        assert_eq!(report["launchedGateIds"], json!(REGISTERED_ORDER));
    }

    #[test]
    fn interrupted_or_uncertain_gates_keep_their_original_outcome() {
        for (outcome, state, code) in [
            (Outcome::Interrupted, "interrupted", "gate_interrupted"),
            (
                Outcome::CleanupUncertain,
                "failed",
                "gate_cleanup_unconfirmed",
            ),
        ] {
            let (_temp, mut prepared) = witness("pull_request");
            development(&mut prepared);
            let report = evaluate(&prepared, RUNNER, outcome);
            let runner = row(&report, RUNNER).unwrap();
            assert_eq!(runner["state"], state);
            assert_eq!(runner["failureCode"], code);
            assert_eq!(
                runner["prerequisiteObservations"],
                expected(Ok("passed"), Ok("passed"))
            );
            assert_eq!(report["state"], state);
            assert_eq!(report["failureRoots"][0]["code"], code);

            let (_temp, mut prepared) = witness("pull_request");
            development(&mut prepared);
            let report = evaluate(&prepared, PRECHECKS, outcome);
            assert_eq!(row(&report, PRECHECKS).unwrap()["state"], state);
            assert!(row(&report, RUNNER).is_none());
            assert_eq!(report["launchedGateIds"], json!([PRECHECKS]));
        }
    }

    #[test]
    fn phase_runner_row_is_not_run() {
        let (_temp, mut prepared) = witness("pull_request");
        let mut order = REGISTERED_ORDER.map(str::to_owned).to_vec();
        order.extend(["ordinary_phase_fixture", "ordinary_phase_after_fixture"].map(str::to_owned));
        prepared.execution_order = order;
        let prefix = REGISTERED_ORDER[..4]
            .iter()
            .map(|id| {
                (
                    (*id).to_owned(),
                    json!({"id":id,"state":"passed","exitCode":0}),
                )
            })
            .collect();
        let (report, _) = execute_admitted(
            &prepared,
            Some(AdmittedPhaseEvaluation {
                exact_route_digest: &prepared.route.receipt_digest,
                exact_manifest_digest: &prepared.route.manifest_digest,
                tested_revision: &prepared.route.head_revision,
                order: &[RUNNER.to_owned()],
                prefix_terminals: &prefix,
                remaining_deadline: Instant::now() + Duration::from_secs(30),
            }),
            |_, _, _, _| launch(Outcome::Pass),
        )
        .unwrap();
        let runner = row(&report, RUNNER).unwrap();
        assert_eq!(runner["prerequisiteObservations"], uniform("phase_run"));
        assert_eq!(runner["state"], "passed");
        assert_eq!(report["launchedGateIds"], json!([RUNNER]));
    }
}
