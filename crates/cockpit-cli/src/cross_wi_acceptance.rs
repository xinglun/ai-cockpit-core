use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

pub const GATE_ID: &str = "conformance_cross_wi_coordination_processes";
pub const COMMAND: [&str; 11] = [
    "cargo",
    "run",
    "--locked",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--example",
    "coordination_worktree_processes",
    "--",
    "--binary",
    "target/release/ai-cockpit",
];
pub const LINKED_WORKTREE_COUNT: usize = 3;
pub const DEPENDENT_PROCESSES: u64 = 2;
pub const SEPARATE_PROCESSES: u64 = 1;
pub const REUSED_PROCESSES: u64 = 0;
pub const EVENT_COUNT: usize = 2;
pub const REQUIRED_MANIFEST_CAPABILITIES: &[&str] = &[
    "work-item-coordination",
    "work-item-parallel",
    "work-item-contract-amendment",
    "work-item-environment-drift",
];
pub const REQUIRED_MCP_TOOLS: &[&str] = &[
    "work_item_coordination",
    "work_item_parallel",
    "work_item_composition",
    "work_item_amend",
    "work_item_amendments",
    "work_item_environment_drift",
];
pub const REQUIRED_COORDINATION_COMMANDS: &[&str] = &[
    "acknowledge",
    "check-environment-drift",
    "help",
    "inspect",
    "pause-unknown-composition",
    "publish-outcome",
    "record-environment-drift",
    "recover",
    "register",
    "report-impact",
    "request-pause",
    "resume",
    "track-unknown-composition",
];
pub const REQUIRED_SLOT_COMMANDS: &[&str] = &["acquire", "release", "list"];
pub const REQUIRED_COMPOSITION_ARGUMENTS: &[&str] = &[
    "--repo",
    "--id",
    "--generation",
    "--input",
    "--retry-attempt",
];

pub fn composition_failure_class(code: &str) -> Option<&'static str> {
    [
        "in_progress",
        "composition_interrupted",
        "interrupted_owner_terminated",
        "worktree_add_failed",
        "text_conflict_or_merge_failure",
        "composition_executable_unbound",
        "command_failed",
        "command_timed_out",
        "verifier_descendant_active",
        "composition_cleanup_deferred",
        "verifier_process_state_unknown",
        "composition_cleanup_failed",
        "unsafe_deferred_cleanup_retry",
        "child_refused_without_receipt",
        "child_refused_unclassified",
        "receipt_invalid",
        "composition_refused_before_verifier",
    ]
    .into_iter()
    .find(|candidate| *candidate == code)
}

pub fn valid_example_diagnostic(detail: &str) -> bool {
    let (detail, cause) = detail
        .split_once('+')
        .map_or((detail, None), |(phase, cause)| (phase, Some(cause)));
    if cause.is_some_and(|cause| {
        composition_failure_class(cause).is_none()
            || !matches!(
                detail.rsplit_once('/').map(|(_, phase)| phase),
                Some("first-composition-command" | "first-composition-verify")
            )
    }) {
        return false;
    }
    let Some((case, phase)) = detail
        .strip_prefix("example-")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    match case {
        "report" => phase == "receipt",
        "fresh" | "reuse" => matches!(
            phase,
            "setup"
                | "worktrees"
                | "start"
                | "interface"
                | "serial"
                | "registration"
                | "first-composition"
                | "first-composition-input"
                | "first-composition-write"
                | "first-composition-hash"
                | "first-composition-command"
                | "first-composition-verify"
                | "first-composition-decode"
                | "first-receipt"
                | "drift-prepare"
                | "drift-cli"
                | "drift-mcp-check"
                | "drift-mcp-record"
                | "drift-retry"
                | "drift-denial"
                | "head-change"
                | "head-hold"
                | "head-outcome"
                | "unrelated"
                | "recovery-register"
                | "recovery-mcp"
                | "recovery-compose"
                | "recovery-receipt"
                | "generation-change"
                | "generation-compose"
                | "generation-reuse"
                | "assemble"
        ),
        _ => false,
    }
}

pub const CROSS_GENERATION_PROVENANCE: &str = "crossGenerationCacheRetainsProvenance";

const REQUIRED_BEHAVIORS: &[&str] = &[
    CROSS_GENERATION_PROVENANCE,
    "environmentDriftCheckPending",
    "mcpEnvironmentDriftReadOnly",
    "affectedProcessDeniedBeforeSpawn",
    "unrelatedProcessContinued",
    "changedEnvironmentReexecutedUnrelatedCheck",
    "recoveryRecorded",
    "serialAllowedWithoutParallelDeclaration",
    "serialAdmissionObserved",
    "undeclaredParallelLeaseRejected",
    "mcpCoordinationSchemaComplete",
];
const REQUIRED_GUIDES: &[&str] = &[
    "serialByDefault",
    "discoversCliAndMcp",
    "referencesCoordinationWorkflow",
    "requiresRuntimeSlotLease",
    "serialFallbackWhenUnsupported",
];

mod unique_json;

pub fn parse_evidence(output: &str) -> Result<Value> {
    let report = unique_json::parse(output).context("acceptance evidence is not unique JSON")?;
    validate_report(&report)?;
    Ok(report)
}

pub fn bind_registered_runtime(command: &[String], runtime: &Path) -> Result<Vec<String>> {
    ensure!(
        command.iter().map(String::as_str).eq(COMMAND),
        "coordination gate command or Runtime path drifted"
    );
    let runtime = runtime
        .to_str()
        .context("development coordination Runtime path must be UTF-8")?;
    let mut bound = command.to_vec();
    *bound
        .last_mut()
        .context("coordination Runtime argument is missing")? = runtime.to_owned();
    Ok(bound)
}

pub fn parse_runtime_evidence(output: &str, expected: &cockpit_core::Digest) -> Result<Value> {
    let report = parse_evidence(output)?;
    ensure!(
        report["currentRuntimeDigest"].as_str() == Some(expected.as_str()),
        "coordination evidence names a different Runtime digest"
    );
    Ok(report)
}

pub fn validate_report(report: &Value) -> Result<()> {
    ensure!(
        report["state"] == "passed",
        "expected observed passed state"
    );
    for (name, expected) in [
        ("linkedWorktrees", LINKED_WORKTREE_COUNT as u64),
        ("registrations", LINKED_WORKTREE_COUNT as u64),
        ("deduplicatedEvents", EVENT_COUNT as u64),
        ("firstCompositionProcesses", DEPENDENT_PROCESSES),
        ("secondCompositionProcesses", REUSED_PROCESSES),
        ("postRecoveryProcesses", DEPENDENT_PROCESSES),
        ("serialProcesses", SEPARATE_PROCESSES),
    ] {
        ensure!(
            report[name].as_u64() == Some(expected),
            "wrong or missing {name}"
        );
    }
    for &name in REQUIRED_BEHAVIORS {
        ensure!(
            report[name].as_bool() == Some(true),
            "unproven or missing {name}"
        );
    }
    let guides = &report["ordinaryWorkItemGuideChecks"];
    for &name in REQUIRED_GUIDES {
        ensure!(
            guides[name].as_bool() == Some(true),
            "unproven or missing ordinary guide: {name}"
        );
    }
    let event = report["mcpEnvironmentDriftEventId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.trim() == *id && !id.chars().any(char::is_control));
    ensure!(event.is_some(), "missing or malformed observed drift event");
    for (name, mandatory, exact) in [
        (
            "manifestCapabilities",
            REQUIRED_MANIFEST_CAPABILITIES,
            false,
        ),
        ("mcpToolNames", REQUIRED_MCP_TOOLS, false),
        (
            "coordinationCliCommands",
            REQUIRED_COORDINATION_COMMANDS,
            true,
        ),
        ("slotCliCommands", REQUIRED_SLOT_COMMANDS, false),
        (
            "compositionCliArgsDiscovered",
            REQUIRED_COMPOSITION_ARGUMENTS,
            true,
        ),
    ] {
        let actual = strings(&report[name], name)?;
        let mandatory: BTreeSet<_> = mandatory.iter().copied().collect();
        ensure!(
            mandatory.is_subset(&actual) && (!exact || actual == mandatory),
            "incomplete or inconsistent {name}"
        );
    }
    let expected_doctor_exit = match report["candidateAgentDoctorState"].as_str() {
        Some("VERIFIED") => Some(cockpit_agent::AgentExitCode::Ready.code()),
        Some("ATTACHED") => Some(cockpit_agent::AgentExitCode::Degraded.code()),
        _ => None,
    };
    ensure!(
        expected_doctor_exit
            .map(i64::from)
            .is_some_and(|code| report["candidateAgentDoctorExitCode"].as_i64() == Some(code))
            && report["candidateAgentDoctorManifestState"] == "valid",
        "invalid candidate agent doctor observation"
    );
    let _runtime = report["currentRuntimeDigest"]
        .as_str()
        .context("missing runtime digest")?
        .parse::<cockpit_core::Digest>()
        .context("invalid runtime digest")?;
    let _version = semver::Version::parse(
        report["currentRuntimeVersion"]
            .as_str()
            .context("missing runtime version")?,
    )
    .context("invalid runtime version")?;
    let schema = &report["mcpCoordinationSchema"];
    coordination_schema(schema)?;
    let expected = cockpit_core::Digest::sha256_bytes(&serde_json::to_vec(schema)?);
    ensure!(
        report["mcpCoordinationSchemaDigest"].as_str() == Some(expected.as_str()),
        "schema digest does not bind the observed coordination schema"
    );
    Ok(())
}

pub fn strings<'a>(value: &'a Value, field: &str) -> Result<BTreeSet<&'a str>> {
    let list = value
        .as_array()
        .with_context(|| format!("missing {field} list"))?;
    let mut observed = BTreeSet::new();
    for entry in list {
        let text = entry
            .as_str()
            .filter(|text| !text.is_empty())
            .with_context(|| format!("invalid {field} entry"))?;
        ensure!(observed.insert(text), "duplicate {field} entry: {text}");
    }
    Ok(observed)
}

pub fn coordination_schema(schema: &Value) -> Result<()> {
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
    ensure!(
        schema["type"] == "object" && schema["additionalProperties"] == false,
        "coordination schema must be a closed object"
    );
    let expected = cockpit_interface::interface_description::work_item_coordination_action_specs()
        .iter()
        .map(|spec| {
            (
                spec.action_required.then_some(spec.action),
                spec.required_parameters
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>(),
            )
        })
        .collect::<BTreeSet<_>>();
    let mut observed = BTreeSet::new();
    for variant in schema["oneOf"]
        .as_array()
        .context("missing coordination variants")?
    {
        ensure!(variant.is_object(), "invalid coordination variant");
        let properties = variant["properties"]
            .as_object()
            .context("invalid coordination variant properties")?;
        let action = properties
            .get("action")
            .map(|value| value["const"].as_str().context("missing action name"))
            .transpose()?;
        let mut required = match variant.get("required") {
            Some(fields) => strings(fields, "coordination variant required fields")?,
            None => BTreeSet::new(),
        };
        ensure!(
            required.remove("action") == action.is_some(),
            "coordination action requirement differs"
        );
        ensure!(
            observed.insert((action, required)),
            "duplicate coordination action variant"
        );
    }
    ensure!(observed == expected, "coordination action variants differ");
    Ok(())
}
