use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

fn strings<'a>(value: &'a Value, field: &str) -> Result<BTreeSet<&'a str>> {
    value
        .as_array()
        .with_context(|| format!("missing {field} list"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .with_context(|| format!("invalid {field} entry"))
        })
        .collect()
}

fn coordination_schema(schema: &Value) -> Result<()> {
    let properties = &schema["properties"];
    for name in ["registration", "event", "request"] {
        let nested = &properties[name];
        ensure!(
            nested["type"] == "object"
                && nested["additionalProperties"] == false
                && nested["properties"]
                    .as_object()
                    .is_some_and(|properties| !properties.is_empty()),
            "incomplete coordination {name} schema"
        );
    }
    let registration = &properties["registration"];
    let runtime = &registration["properties"]["runtime"]["properties"];
    ensure!(
        runtime["runtimeDigest"]["pattern"]
            .as_str()
            .is_some_and(|pattern| !pattern.is_empty())
            && runtime["capability"]["const"] == "observed_environment_drift_v1",
        "incomplete registration runtime schema"
    );
    let outcomes = &registration["properties"]["declaration"]["properties"]["providedOutcomes"];
    ensure!(
        outcomes["items"]["properties"]["stage"]["enum"]
            == json!(["interface_stable", "composable_head", "merged_target"]),
        "registration outcome stages differ"
    );
    ensure!(
        strings(&registration["required"], "registration required fields")?
            == BTreeSet::from([
                "repositoryId",
                "workItemId",
                "contractDigest",
                "worktreePath",
                "branch",
                "head",
                "generation",
                "declaration",
                "runtime"
            ]),
        "registration required fields differ"
    );
    let event = &properties["event"]["properties"];
    let request = &properties["request"]["properties"];
    ensure!(
        event["kind"]["const"] == "impact",
        "coordination event kind differs"
    );
    ensure!(
        request["intent"]["const"] == "request_safe_pause"
            && request["state"]["const"] == "requested",
        "coordination request intent or initial state differs"
    );
    let mut implicit = 0;
    let mut actions = BTreeSet::from(["inspect"]);
    for variant in schema["oneOf"]
        .as_array()
        .context("missing coordination variants")?
    {
        let variant = variant
            .as_object()
            .context("invalid coordination variant")?;
        let properties = variant
            .get("properties")
            .map(|value| {
                value
                    .as_object()
                    .context("invalid coordination variant properties")
            })
            .transpose()?;
        if let Some(action) = properties.and_then(|properties| properties.get("action")) {
            actions.insert(action["const"].as_str().context("missing action name")?);
        } else {
            implicit += 1;
        }
    }
    ensure!(
        implicit == 1
            && actions
                == BTreeSet::from([
                    "inspect",
                    "register",
                    "report-impact",
                    "publish-outcome",
                    "request-pause",
                    "acknowledge",
                    "resume",
                    "recover",
                    "pause-unknown-composition",
                    "track-unknown-composition"
                ]),
        "coordination action variants differ"
    );
    Ok(())
}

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
    for required in [
        "work-item-coordination",
        "work-item-parallel",
        "work-item-contract-amendment",
        "work-item-environment-drift",
    ] {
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
        tools.insert(
            tool["name"].as_str().context("missing MCP tool name")?,
            &tool["inputSchema"],
        );
    }
    for required in [
        "work_item_coordination",
        "work_item_parallel",
        "work_item_composition",
        "work_item_amend",
        "work_item_amendments",
        "work_item_environment_drift",
    ] {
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
