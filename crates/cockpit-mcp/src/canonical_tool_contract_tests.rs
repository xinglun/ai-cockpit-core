use super::*;

fn check_environment_drift_enrollment(
    call: &ToolCall<'_>,
    enrollment: Option<WorkflowEnrollment>,
) -> Result<Option<WorkflowEnrollment>, &'static str> {
    match call {
        ToolCall::WorkItemEnvironmentDrift {
            mode: EnvironmentDriftMode::Record(_),
            ..
        } => enrollment
            .filter(|entry| entry.action == "record")
            .map(Some)
            .ok_or("workflow enrollment missing for work_item_environment_drift/record"),
        ToolCall::WorkItemEnvironmentDrift {
            mode: EnvironmentDriftMode::Check,
            ..
        } => Ok(None),
        _ => Err("not a decoded environment drift entry"),
    }
}

#[test]
fn environment_drift_record_requires_workflow_enrollment() {
    let tool = ToolName::WorkItemEnvironmentDrift;
    assert!(ToolName::ALL.contains(&tool));
    let arguments = |action| json!({"action":action,"workItemId":"WI-DRIFT","generation":1});
    let check = arguments("check");
    let record = arguments("record");
    let check = wire::decode_tool_arguments(tool, &check).expect("decode check");
    let record = wire::decode_tool_arguments(tool, &record).expect("decode record");
    let enrollment = tool.workflow_enrollment();
    assert!(
        check_environment_drift_enrollment(&check.call, enrollment)
            .expect("read-only request is allowed")
            .is_none()
    );
    assert_eq!(
        check_environment_drift_enrollment(&record.call, None).err(),
        Some("workflow enrollment missing for work_item_environment_drift/record")
    );
    let entry = check_environment_drift_enrollment(&record.call, enrollment)
        .expect("the real mutation requires existing production metadata")
        .expect("record identifies an enrolled workflow");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = std::fs::read(root.join("tests/ci/repository_gate_manifest.json"))
        .expect("repository gate manifest");
    let manifest: Value = serde_json::from_slice(&manifest).expect("valid gate manifest");
    assert_eq!(
        manifest["gates"]
            .as_array()
            .expect("manifest gates")
            .iter()
            .filter(|gate| gate["id"] == entry.gate)
            .count(),
        1,
        "missing or duplicate workflow gate {}",
        entry.gate
    );
    assert!(
        root.join(entry.proof).is_file(),
        "missing workflow proof root {}",
        entry.proof
    );
}

#[test]
fn every_registered_tool_has_one_closed_input_contract() {
    let definitions = mcp_tool_definitions();
    assert_eq!(definitions.len(), ToolName::ALL.len());
    let mut names = std::collections::BTreeSet::new();
    for (tool, published) in ToolName::ALL.iter().zip(definitions) {
        let name = tool.name();
        assert!(names.insert(name), "{name}");
        assert_eq!(ToolName::parse(name), Some(*tool));
        assert_eq!(published["name"], name);
        assert_eq!(published["inputSchema"], *tool.input().schema());
        assert!(published["inputSchema"]["properties"].is_object(), "{name}");
        assert_eq!(
            published["inputSchema"]["additionalProperties"], false,
            "{name}"
        );
        let invalid = serde_json::json!({"unknownCanonicalContractField":true});
        assert!(validate_tool_arguments(name, &invalid).is_err(), "{name}");
    }
    assert_eq!(ToolName::parse("not_a_real_mcp_tool"), None);
}
