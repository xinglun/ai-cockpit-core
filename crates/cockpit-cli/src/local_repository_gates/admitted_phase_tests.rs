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
