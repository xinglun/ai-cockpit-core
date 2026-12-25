use anyhow::{Context, Result, ensure};
use cockpit_cli::cross_wi_acceptance::{
    REQUIRED_MANIFEST_CAPABILITIES, REQUIRED_MCP_TOOLS, coordination_schema, strings,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub(super) fn current(
    repo: &Path,
    interface: &Value,
    amend_help: &str,
    doctor: &Value,
    commands: &Value,
) -> Result<Value> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(repo.join(".ai/agent-interface.json"))?)?;
    let capabilities = strings(&manifest["capabilities"], "manifest capabilities")?;
    for &required in REQUIRED_MANIFEST_CAPABILITIES {
        ensure!(
            capabilities.contains(required),
            "manifest omitted {required}"
        );
    }
    let mut tools = BTreeMap::new();
    for tool in interface["tools"]
        .as_array()
        .context("missing MCP tool list")?
    {
        ensure!(
            tools
                .insert(
                    tool["name"].as_str().context("missing MCP tool name")?,
                    &tool["inputSchema"]
                )
                .is_none(),
            "duplicate MCP tool in observed discovery"
        );
    }
    for &required in REQUIRED_MCP_TOOLS {
        ensure!(tools.contains_key(required), "MCP omitted {required}");
    }
    for flag in ["--request", "--input", "--reason"] {
        ensure!(amend_help.contains(flag), "amend help omitted {flag}");
    }
    for name in ["work_item_amend", "work_item_amendments"] {
        ensure!(
            tools[name]["additionalProperties"] == false,
            "{name} schema is open"
        );
    }
    let amendment = &tools["work_item_amend"]["properties"]["request"];
    ensure!(
        amendment["additionalProperties"] == false
            && amendment["properties"]["changes"]["items"]["additionalProperties"] == false,
        "amend request or changes schema is open"
    );
    let environment = tools["work_item_environment_drift"];
    ensure!(
        environment["additionalProperties"] == false
            && environment["properties"]["action"]["enum"] == json!(["check", "record"]),
        "environment drift schema differs"
    );
    let schema = tools["work_item_coordination"];
    coordination_schema(schema)?;
    let info = &interface["serverInfo"];
    Ok(json!({
        "manifestCapabilities": capabilities,
        "mcpToolNames": tools.keys().collect::<Vec<_>>(),
        "mcpCoordinationSchemaComplete": true,
        "mcpCoordinationSchema": schema,
        "currentRuntimeVersion": info["version"],
        "currentRuntimeDigest": info["runtimeDigest"],
        "candidateAgentDoctorState": doctor["report"]["state"],
        "candidateAgentDoctorExitCode": doctor["exitCode"],
        "candidateAgentDoctorManifestState": doctor["report"]["manifest"]["state"],
        "coordinationCliCommands": commands.get("coordinationCliCommands").context("no coordination CLI commands")?,
        "slotCliCommands": commands.get("slotCliCommands").context("no slot CLI commands")?,
        "compositionCliArgsDiscovered": commands.get("compositionCliArgsDiscovered").context("no composition CLI arguments")?
    }))
}
