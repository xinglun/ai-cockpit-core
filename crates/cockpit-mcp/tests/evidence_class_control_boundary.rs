use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_evidence_class_record_binds_stage_contract_and_file_digest() {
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
    let id = "WI-MCP-EVIDENCE-CLASS";
    cockpit_repository::start_work_item_with_options(
        root,
        id,
        "Bind staged evidence",
        "Record only complete digest-bound evidence for the current phase",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "missing".into(),
            required_evidence_classes: vec!["performance".into(), "adopter_acceptance".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let summary_path = active.join(format!("{id}.summary.json"));
    let contract_bytes = fs::read(&contract_path).unwrap();
    let mut contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
    let before = fs::read(&summary_path).unwrap();
    let evidence = root.join("performance.txt");
    fs::write(&evidence, b"synthetic measurement\n").unwrap();
    let performance = json!({
        "class":"performance","evidence":[{
            "type":"measurement","path":"performance.txt","locator":"synthetic sample",
            "verification":"passed","digest":Digest::sha256_bytes(&fs::read(&evidence).unwrap())
        }]
    });
    let projection = |contract: &Value, items: Value| {
        json!({
            "schemaVersion":1,"contractDigest":cockpit_protocol::digest_json(contract).unwrap(),"items":items
        })
    };
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic MCP evidence class projection"),
    };
    let record = |value: &Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{"workItemId":id,"controls":{"evidenceClasses":value}}
            }}),
            root,
            &runtime,
        )
    };
    let expect_denied = |input: &Value, reason: &str| {
        let response = record(input);
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(response.to_string().contains(reason), "{response}");
        assert_eq!(fs::read(&summary_path).unwrap(), before);
    };

    let legacy_partial = projection(&contract, json!([performance]));
    expect_denied(
        &legacy_partial,
        "evidence class projection is not complete: Missing",
    );

    contract["requiredRuntimeCapabilities"] =
        json!([cockpit_protocol::EVIDENCE_CLASS_STAGES_CAPABILITY]);
    contract["governanceProfile"]["evidenceClassStages"] = json!({
        "schemaVersion":1,"classes":[{"class":"adopter_acceptance","requiredFrom":"finish"}]
    });
    let staged_contract = serde_json::to_vec_pretty(&contract).unwrap();
    fs::write(&contract_path, &staged_contract).unwrap();
    let valid = projection(&contract, json!([performance]));
    let mut wrong_evidence = valid.clone();
    wrong_evidence["items"][0]["evidence"][0]["digest"] =
        json!(Digest::sha256_bytes(b"incorrect synthetic evidence"));
    let mut undeclared = valid.clone();
    undeclared["items"][0]["class"] = json!("undeclared");
    let duplicate = projection(&contract, json!([performance, performance]));
    for (input, reason) in [
        (&legacy_partial, "Stale"),
        (&wrong_evidence, "Stale"),
        (&undeclared, "Contradictory"),
        (&duplicate, "Contradictory"),
    ] {
        expect_denied(
            input,
            &format!("evidence class projection is not complete: {reason}"),
        );
    }
    let recorded = record(&valid);
    assert_eq!(recorded["result"]["isError"], false, "{recorded}");
    assert_eq!(
        recorded["result"]["structuredContent"]["evidenceClasses"],
        valid
    );
    let summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(summary["evidenceClasses"], valid);
    let before: Value = serde_json::from_slice(&before).unwrap();
    for field in [
        "state",
        "checkpointCount",
        "verification",
        "preflightState",
        "decisionEvidence",
    ] {
        assert_eq!(summary[field], before[field], "{field}");
    }
    assert_eq!(fs::read(&contract_path).unwrap(), staged_contract);
}
