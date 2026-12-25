use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_scenario_coverage_records_a_plan_without_marking_it_verified() {
    let fixture = tempfile::tempdir().expect("isolated repository");
    let root = fixture.path();
    for git_args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
            "--allow-empty",
        ],
    ] {
        let output = Command::new("git")
            .args(git_args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    cockpit_repository::attach(root).unwrap();
    let id = "WI-MCP-SCENARIO-COVERAGE";
    let planned = json!({
        "scenario":"bounded-case", "expected":"the declared boundary holds",
        "required":true, "status":"unverified", "evidence":[],
        "verificationPlan":"git diff --check"
    });
    let mut optional = planned.clone();
    optional["scenario"] = json!("optional-case");
    optional["required"] = json!(false);
    cockpit_repository::start_work_item_with_options(
        root,
        id,
        "Plan one high-risk scenario",
        "Keep a planned scenario distinct from verified evidence",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            risk: "high".into(),
            authority: "missing".into(),
            scenario_coverage: serde_json::from_value(json!([planned, optional])).unwrap(),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    let contract_before = fs::read(&contract).unwrap();
    let summary_before = fs::read(&summary).unwrap();
    let contract_value: Value = serde_json::from_slice(&contract_before).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic scenario projection"),
    };
    let control = |required_scenario: &Value, optional_scenario: &Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{
                    "workItemId":id,"controls":{"scenarioCoverage":[required_scenario, optional_scenario]}
                }
            }}),
            root,
            &runtime,
        )
    };
    let mut wrong_name = planned.clone();
    wrong_name["scenario"] = json!("a different scenario");
    let mut missing_evidence = planned.clone();
    missing_evidence["status"] = json!("verified");
    for (scenario, expected) in [
        (wrong_name, "scenario_contract_summary_mismatch"),
        (missing_evidence, "scenario_verified_without_evidence"),
    ] {
        let blocked = control(&scenario, &optional);
        assert_eq!(blocked["result"]["isError"], true, "{blocked}");
        assert!(blocked.to_string().contains(expected), "{blocked}");
        assert_eq!(fs::read(&summary).unwrap(), summary_before);
    }

    let mut downgraded = planned.clone();
    downgraded["required"] = json!(false);
    let mut promoted = optional.clone();
    promoted["required"] = json!(true);
    for (required_scenario, optional_scenario) in [(&downgraded, &optional), (&planned, &promoted)]
    {
        let blocked = control(required_scenario, optional_scenario);
        assert_eq!(blocked["result"]["isError"], true, "{blocked}");
        assert!(
            blocked
                .to_string()
                .contains("scenario_required_contract_mismatch"),
            "{blocked}"
        );
        assert_eq!(fs::read(&summary).unwrap(), summary_before);
        assert_eq!(fs::read(&contract).unwrap(), contract_before);
    }

    let recorded_plan = control(&planned, &optional);
    assert_eq!(recorded_plan["result"]["isError"], false, "{recorded_plan}");
    let planned_summary: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    assert_eq!(
        planned_summary["scenarioCoverage"][0]["status"],
        "unverified"
    );
    assert_eq!(
        planned_summary["scenarioCoverage"][0]["evidence"],
        json!([])
    );
    assert_eq!(
        cockpit_repository::validate_scenario_coverage_values(&contract_value, &planned_summary).0,
        "blocked"
    );

    let mut checked = planned;
    checked["status"] = json!("verified");
    checked["evidence"] = json!(["synthetic boundary verification reference"]);
    let recorded_check = control(&checked, &optional);
    assert_eq!(
        recorded_check["result"]["isError"], false,
        "{recorded_check}"
    );
    let checked_summary: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    assert_eq!(
        checked_summary["scenarioCoverage"],
        json!([checked, optional])
    );
    assert_eq!(
        cockpit_repository::validate_scenario_coverage_values(&contract_value, &checked_summary).0,
        "verified"
    );
    let mut legacy_mismatch = checked_summary.clone();
    legacy_mismatch["scenarioCoverage"][0]["required"] = json!(false);
    let (state, _, findings) =
        cockpit_repository::validate_scenario_coverage_values(&contract_value, &legacy_mismatch);
    assert_eq!(state, "blocked");
    assert!(
        findings
            .iter()
            .any(|finding| finding.code == "scenario_required_contract_mismatch")
    );
    for field in [
        "state",
        "checkpointCount",
        "verification",
        "preflightState",
        "decisionEvidence",
    ] {
        assert_eq!(checked_summary[field], planned_summary[field], "{field}");
    }
    assert_eq!(fs::read(&contract).unwrap(), contract_before);
}
