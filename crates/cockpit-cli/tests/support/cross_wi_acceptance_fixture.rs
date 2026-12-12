use serde_json::{Value, json};

pub(super) fn complete_report() -> Value {
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "2.0.0".into(),
        protocol_version: 1,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"synthetic acceptance runtime"),
    };
    let response = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        &runtime,
    );
    let tools = response["result"]["tools"].as_array().unwrap();
    let schema = &tools
        .iter()
        .find(|tool| tool["name"] == "work_item_coordination")
        .unwrap()["inputSchema"];
    let schema_digest = cockpit_core::Digest::sha256_bytes(&serde_json::to_vec(schema).unwrap());
    use cockpit_cli::cross_wi_acceptance::*;
    json!({
        "state": "passed", (CROSS_GENERATION_PROVENANCE): true, "linkedWorktrees": 3, "registrations": 3, "deduplicatedEvents": 2,
        "firstCompositionProcesses": 2, "secondCompositionProcesses": 0, "postRecoveryProcesses": 2,
        "serialProcesses": 1, "environmentDriftCheckPending": true, "mcpEnvironmentDriftReadOnly": true,
        "mcpEnvironmentDriftEventId": "synthetic-observed-drift-event",
        "affectedProcessDeniedBeforeSpawn": true, "unrelatedProcessContinued": true,
        "changedEnvironmentReexecutedUnrelatedCheck": true, "recoveryRecorded": true,
        "serialAllowedWithoutParallelDeclaration": true, "serialAdmissionObserved": true,
        "undeclaredParallelLeaseRejected": true, "ordinaryWorkItemGuideChecks": {
            "serialByDefault": true, "discoversCliAndMcp": true, "referencesCoordinationWorkflow": true,
            "requiresRuntimeSlotLease": true, "serialFallbackWhenUnsupported": true
        },
        "manifestCapabilities": REQUIRED_MANIFEST_CAPABILITIES,
        "mcpToolNames": tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(),
        "mcpCoordinationSchemaComplete": true, "mcpCoordinationSchema": schema,
        "mcpCoordinationSchemaDigest": schema_digest, "currentRuntimeVersion": runtime.runtime_version,
        "currentRuntimeDigest": runtime.runtime_digest, "candidateAgentDoctorState": "ATTACHED",
        "candidateAgentDoctorExitCode": 1, "candidateAgentDoctorManifestState": "valid",
        "coordinationCliCommands": REQUIRED_COORDINATION_COMMANDS,
        "slotCliCommands": REQUIRED_SLOT_COMMANDS,
        "compositionCliArgsDiscovered": REQUIRED_COMPOSITION_ARGUMENTS
    })
}
