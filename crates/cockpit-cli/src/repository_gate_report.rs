use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const MAX_REQUEST_BYTES: u64 = 32 * 1024 * 1024;
static TEMPORARY_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

mod candidate;
pub(crate) mod diagnostic;
pub(crate) mod platform_requirement;
pub(crate) mod rule_publication_receipt;
use self::platform_requirement::NATIVE_HOSTED_SESSION_UNAVAILABLE;
pub(crate) const UNIX_RULE_PUBLICATION_EVIDENCE_PENDING: &str =
    "native_rule_publication_unix_evidence_pending";

pub(crate) use self::candidate::finish as finish_candidate;

#[derive(Deserialize)]
struct ReportOperation {
    operation: String,
}

#[derive(Deserialize)]
struct StatusRequest {
    result: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticRequest {
    repository: PathBuf,
    artifact_root: PathBuf,
    gate_id: String,
    output: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GovernanceIntegrityRequest {
    pub(crate) report_path: PathBuf,
    pub(crate) repository: Option<PathBuf>,
    pub(crate) documentation_policy_state: String,
    pub(crate) current_cycle_start: Option<String>,
    pub(crate) current_release: String,
    pub(crate) findings: Vec<Value>,
    pub(crate) inventory: Vec<Value>,
    pub(crate) problems: Vec<Value>,
    pub(crate) metadata_error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    operation: String,
    report_path: PathBuf,
    artifact_root: Option<PathBuf>,
    route: Value,
    execution_order: Vec<String>,
    gates: Vec<Value>,
    launched_gate_ids: Vec<String>,
    reused_gate_ids: Vec<String>,
    checkpoint_state: Option<String>,
    impact_mode: Option<String>,
    impact_handoff: Option<ImpactHandoff>,
    failure_phase: Option<String>,
    #[serde(default)]
    supplemental_failure_roots: Vec<Value>,
    gate_receipt: Option<GateReceipt>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImpactHandoff {
    impact_selection_reason: String,
    omitted_gates: Vec<OmittedGate>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OmittedGate {
    gate_id: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GateReceipt {
    gate_id: String,
    result: Value,
}

pub fn run(adapter_findings: impl FnOnce(&Path) -> Result<Vec<Value>>) -> i32 {
    match execute(adapter_findings) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn execute(adapter_findings: impl FnOnce(&Path) -> Result<Vec<Value>>) -> Result<i32> {
    let mut bytes = Vec::new();
    io::stdin()
        .take(MAX_REQUEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("read repository gate report request")?;
    if bytes.len() as u64 > MAX_REQUEST_BYTES {
        bail!("repository gate report request exceeds its size limit")
    }
    let operation: ReportOperation =
        serde_json::from_slice(&bytes).context("parse repository gate report request")?;
    if operation.operation == "candidate-final" {
        return candidate::finish(&bytes, &mut io::stdout().lock());
    }
    if operation.operation == "render-status" {
        let request: StatusRequest =
            serde_json::from_slice(&bytes).context("parse repository gate status request")?;
        print_gate_status(&request.result)?;
        return Ok(0);
    }
    if operation.operation == "persist-diagnostic" {
        let request: DiagnosticRequest =
            serde_json::from_slice(&bytes).context("parse repository gate diagnostic request")?;
        let metadata = diagnostic::persist_gate_diagnostic(
            &request.repository,
            &request.artifact_root,
            &request.gate_id,
            &request.output,
        )?;
        let mut stdout = io::stdout().lock();
        serde_json::to_writer(&mut stdout, &metadata)?;
        writeln!(stdout)?;
        return Ok(0);
    }
    if matches!(
        operation.operation.as_str(),
        "governance-integrity-final" | "governance-integrity-repository-final"
    ) {
        let mut request: GovernanceIntegrityRequest =
            serde_json::from_slice(&bytes).context("parse governance integrity report request")?;
        if operation.operation == "governance-integrity-repository-final" {
            let repository = request
                .repository
                .as_deref()
                .context("governance integrity report requires a repository")?;
            request.findings.extend(adapter_findings(repository)?);
        }
        return finalize_governance_integrity_report(request);
    }
    let request: Request =
        serde_json::from_slice(&bytes).context("parse repository gate report request")?;
    persist_report(&request)?;
    Ok(0)
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn write_route_report(request: Value) -> Result<()> {
    persist_report(&serde_json::from_value(request)?)
}

#[cfg(target_os = "linux")]
pub(crate) fn guarded_ordinary_final_report_bytes(request: Value) -> Result<Vec<u8>> {
    let request: Request = serde_json::from_value(request)?;
    let report = aggregate_report(&request)?;
    anyhow::ensure!(
        request.operation == "final"
            && request.gate_receipt.is_none()
            && report["state"] == "passed"
            && report["schemaVersion"] == 2,
        "ordinary owner can only prepare a completed live aggregate"
    );
    let mut bytes = serde_json::to_vec_pretty(&report)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn persist_report(request: &Request) -> Result<()> {
    let report = aggregate_report(request)?;
    if let Some(event) = &request.gate_receipt {
        write_gate_receipt(
            request
                .artifact_root
                .as_deref()
                .context("gate receipt requires an artifact root")?,
            &event.gate_id,
            &event.result,
            &request.route,
        )?;
        print_gate_status(&event.result)?;
    }
    write_json_atomically(&request.report_path, &report).context("write repository gate report")?;
    Ok(())
}

fn aggregate_report(request: &Request) -> Result<Value> {
    for gate in &request.gates {
        gate.get("id")
            .and_then(Value::as_str)
            .context("repository gate result is missing its ID")?;
        gate.get("state")
            .and_then(Value::as_str)
            .context("repository gate result is missing its state")?;
    }
    let mut report = match request.operation.as_str() {
        "checkpoint" => {
            let requested_state = request
                .checkpoint_state
                .as_deref()
                .context("checkpoint report is missing its state")?;
            if !matches!(requested_state, "failed" | "interrupted" | "running") {
                bail!("checkpoint report state is invalid")
            }
            let state = if requested_state == "interrupted" {
                "interrupted"
            } else if has_failed_gate(&request.gates)
                || !request.supplemental_failure_roots.is_empty()
            {
                "failed"
            } else {
                "running"
            };
            if requested_state != state {
                bail!("checkpoint outcome does not match aggregated gate results")
            }
            json!({
                "executionOrder": request.execution_order,
                "gates": request.gates,
                "launchedGateIds": request.launched_gate_ids,
                "reusedGateIds": request.reused_gate_ids,
                "route": request.route,
                "schemaVersion": 2,
                "state": state
            })
        }
        "final" => {
            let failed =
                has_failed_gate(&request.gates) || !request.supplemental_failure_roots.is_empty();
            let native_platform_pending = request
                .gates
                .iter()
                .filter_map(|gate| {
                    (gate["state"] == "not_applicable"
                        && matches!(
                            gate["notApplicableReason"].as_str(),
                            Some(
                                NATIVE_HOSTED_SESSION_UNAVAILABLE
                                    | UNIX_RULE_PUBLICATION_EVIDENCE_PENDING
                            )
                        ))
                    .then(|| gate["id"].as_str())
                    .flatten()
                })
                .collect::<Vec<_>>();
            let state = if failed {
                "failed"
            } else if !native_platform_pending.is_empty()
                || request.impact_mode.as_deref() == Some("incremental")
            {
                "partial"
            } else {
                "passed"
            };
            let mut final_report = json!({
                "executionOrder": request.execution_order,
                "gates": request.gates,
                "launchedGateIds": request.launched_gate_ids,
                "reusedGateIds": request.reused_gate_ids,
                "route": request.route,
                "schemaVersion": 2,
                "state": state
            });
            if !native_platform_pending.is_empty() {
                final_report["nativePlatformPendingGateIds"] = json!(native_platform_pending);
                final_report["coverageClaimed"] = json!(false);
            }
            final_report
        }
        _ => bail!("repository gate report operation is invalid"),
    };
    if let Some(handoff) = &request.impact_handoff {
        if request.operation != "final" || request.impact_mode.is_none() {
            bail!("impact handoff requires a final development report");
        }
        report["impactHandoff"] = serde_json::to_value(handoff)?;
    }
    let mut failure_roots =
        aggregate_failure_roots(&request.gates, &request.supplemental_failure_roots)?;
    if !failure_roots.is_empty() {
        report
            .as_object_mut()
            .context("repository gate report must be an object")?
            .insert(
                "failureRoots".into(),
                Value::Array(std::mem::take(&mut failure_roots)),
            );
        if request.operation == "checkpoint" {
            if let Some(phase) = &request.failure_phase {
                report
                    .as_object_mut()
                    .context("repository gate report must be an object")?
                    .insert("failurePhase".into(), Value::String(phase.clone()));
            }
        } else {
            report
                .as_object_mut()
                .context("repository gate report must be an object")?
                .insert("failurePhase".into(), Value::String("execution".into()));
        }
    } else {
        if let ("checkpoint", Some(phase)) =
            (request.operation.as_str(), request.failure_phase.as_deref())
        {
            report
                .as_object_mut()
                .context("repository gate report must be an object")?
                .insert("failurePhase".into(), Value::String(phase.into()));
        }
    }
    Ok(report)
}

fn has_failed_gate(gates: &[Value]) -> bool {
    gates.iter().any(|gate| {
        matches!(
            gate.get("state").and_then(Value::as_str),
            Some("failed" | "blocked")
        )
    })
}

fn aggregate_failure_roots(gates: &[Value], supplemental: &[Value]) -> Result<Vec<Value>> {
    let mut roots = Vec::new();
    let mut seen = Vec::<String>::new();
    for gate in gates.iter().chain(supplemental.iter()) {
        if gate.get("state").and_then(Value::as_str) == Some("failed") {
            let code = gate
                .get("failureCode")
                .and_then(Value::as_str)
                .context("failed gate is missing its failure code")?;
            let gate_id = gate
                .get("id")
                .and_then(Value::as_str)
                .context("failed gate is missing its ID")?;
            let remediation = gate
                .get("remediation")
                .and_then(Value::as_str)
                .context("failed gate is missing remediation")?;
            if !seen.iter().any(|value| value == code) {
                let mut root = Map::new();
                root.insert("code".into(), Value::String(code.into()));
                root.insert("gateId".into(), Value::String(gate_id.into()));
                root.insert("remediation".into(), Value::String(remediation.into()));
                if let Some(path) = gate.get("diagnosticPath") {
                    root.insert("diagnosticPath".into(), path.clone());
                }
                if let Some(detail) = gate.get("detail") {
                    root.insert("detail".into(), detail.clone());
                }
                roots.push(Value::Object(root));
                seen.push(code.into());
            }
        } else if gate.get("code").and_then(Value::as_str).is_some() {
            let code = gate.get("code").and_then(Value::as_str).unwrap_or_default();
            if !seen.iter().any(|value| value == code) {
                roots.push(gate.clone());
                seen.push(code.into());
            }
        }
    }
    Ok(roots)
}

pub(crate) fn gate_receipt_path(artifact_root: &Path, gate_id: &str) -> PathBuf {
    artifact_root
        .join("repository-gate-receipts")
        .join(format!("{gate_id}.json"))
}

fn write_gate_receipt(
    artifact_root: &Path,
    gate_id: &str,
    result: &Value,
    route: &Value,
) -> Result<()> {
    if result.get("id").and_then(Value::as_str) != Some(gate_id) {
        bail!("repository gate receipt identity does not match its result")
    }
    let mut receipt = Map::new();
    receipt.insert(
        "command".into(),
        result
            .get("command")
            .cloned()
            .context("repository gate receipt is missing its command")?,
    );
    receipt.insert(
        "exitCode".into(),
        result.get("exitCode").cloned().unwrap_or(Value::Null),
    );
    receipt.insert("gateId".into(), Value::String(gate_id.into()));
    receipt.insert(
        "kind".into(),
        Value::String("repository_gate_receipt".into()),
    );
    receipt.insert("route".into(), route.clone());
    receipt.insert("schemaVersion".into(), Value::Number(1.into()));
    receipt.insert(
        "state".into(),
        result
            .get("state")
            .cloned()
            .context("repository gate receipt is missing its state")?,
    );
    for key in [
        "notApplicableReason",
        "testedImpact",
        "coverageClaimed",
        "acceptanceEvidencePath",
        "acceptanceEvidenceDigest",
        "acceptanceEvidenceTruncated",
        self::rule_publication_receipt::RULE_PUBLICATION_RECEIPT_FIELD,
    ] {
        if let Some(value) = result.get(key) {
            receipt.insert(key.into(), value.clone());
        }
    }
    write_json_atomically(
        &gate_receipt_path(artifact_root, gate_id),
        &Value::Object(receipt),
    )
}

fn print_gate_status(result: &Value) -> Result<()> {
    let gate_id = result
        .get("id")
        .and_then(Value::as_str)
        .context("repository gate status is missing its ID")?;
    let state = result
        .get("state")
        .and_then(Value::as_str)
        .context("repository gate status is missing its state")?;
    let reused = if result.get("reused").and_then(Value::as_bool) == Some(true) {
        "; reused"
    } else {
        ""
    };
    let code = if state == "failed" {
        result
            .get("failureCode")
            .and_then(Value::as_str)
            .map(|value| format!(" [{value}]"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let diagnostic = result
        .get("diagnosticPath")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(|value| format!("; diagnostic: {value}"))
        .unwrap_or_default();
    println!("repository gate {gate_id}: {state}{reused}{code}{diagnostic}");
    Ok(())
}

fn write_json_atomically(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut payload = serde_json::to_vec_pretty(value).context("encode repository gate report")?;
    payload.push(b'\n');
    write_report_bytes_atomically(path, &payload)
}

pub(crate) fn write_report_bytes_atomically(path: &Path, payload: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .context("report path has no parent directory")?;
    fs::create_dir_all(parent).context("create repository gate report directory")?;
    let (temporary_path, mut file) = create_temporary_file(path)?;
    let result = (|| -> Result<()> {
        file.write_all(payload)
            .context("write repository gate report bytes")?;
        file.flush().context("flush repository gate report bytes")?;
        file.sync_all()
            .context("sync repository gate report bytes")?;
        fs::rename(&temporary_path, path).context("replace repository gate report")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

pub(crate) fn governance_finding_blocks(finding: &Value) -> bool {
    finding.get("severity").and_then(Value::as_str) == Some("error")
}

pub(crate) fn finalize_governance_integrity_report(
    request: GovernanceIntegrityRequest,
) -> Result<i32> {
    let GovernanceIntegrityRequest {
        report_path,
        documentation_policy_state,
        current_cycle_start,
        current_release,
        findings,
        inventory,
        problems,
        metadata_error,
        repository: _,
    } = request;
    let report_path = report_path.as_path();
    let mut unique_findings = BTreeMap::<String, Value>::new();
    for finding in findings {
        let key = serde_json::to_string(&finding).context("encode governance finding key")?;
        unique_findings.entry(key).or_insert(finding);
    }
    let mut findings = unique_findings.into_values().collect::<Vec<_>>();
    findings.sort_by(|left, right| finding_sort_key(left).cmp(&finding_sort_key(right)));
    let mut legacy_warnings = Vec::new();
    findings.retain(|finding| {
        if finding.get("severity").and_then(Value::as_str) == Some("historical") {
            legacy_warnings.push(finding.clone());
            false
        } else {
            true
        }
    });
    let mut inventory = inventory;
    inventory.sort_by(|left, right| {
        string_field(left, "workItemId").cmp(string_field(right, "workItemId"))
    });
    let mut problems = problems;
    problems.sort_by(|left, right| {
        string_field(left, "workItemId")
            .cmp(string_field(right, "workItemId"))
            .then_with(|| string_field(left, "id").cmp(string_field(right, "id")))
    });
    let blocking_findings = findings
        .iter()
        .filter(|finding| governance_finding_blocks(finding))
        .collect::<Vec<_>>();
    let failed = !blocking_findings.is_empty();
    let mut report = json!({
        "documentationPolicyState": documentation_policy_state,
        "currentCycleStart": current_cycle_start,
        "currentRelease": current_release,
        "findings": findings,
        "inventory": inventory,
        "legacyWarnings": legacy_warnings,
        "problems": problems,
        "schemaVersion": 1,
        "state": if failed { "failed" } else { "passed" },
    });
    if let Some(error) = metadata_error {
        report["metadataError"] = json!(error);
    }
    write_json_atomically(report_path, &report).context("write governance integrity report")?;
    if failed {
        for finding in blocking_findings {
            let work_item_id = string_field(finding, "workItemId");
            let code = string_field(finding, "code");
            let path = string_field(finding, "path");
            let suffix = finding
                .get("message")
                .and_then(Value::as_str)
                .filter(|message| !message.is_empty())
                .map(|message| format!(": {message}"))
                .unwrap_or_default();
            eprintln!("{work_item_id}: {code}: {path}{suffix}");
        }
        Ok(1)
    } else {
        let work_item_count = report["inventory"].as_array().map_or(0, Vec::len);
        println!("governance integrity gate passed: {work_item_count} work items");
        Ok(0)
    }
}

fn finding_sort_key(finding: &Value) -> (&str, &str, &str) {
    (
        string_field(finding, "workItemId"),
        string_field(finding, "code"),
        string_field(finding, "path"),
    )
}

fn string_field<'a>(value: &'a Value, field: &str) -> &'a str {
    value.get(field).and_then(Value::as_str).unwrap_or_default()
}

fn create_temporary_file(path: &Path) -> Result<(PathBuf, fs::File)> {
    let parent = path
        .parent()
        .context("report path has no parent directory")?;
    let name = path
        .file_name()
        .context("report path has no file name")?
        .to_string_lossy();
    for _ in 0..128 {
        let sequence = TEMPORARY_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary_path = parent.join(format!(".{name}.{}.{}.tmp", process::id(), sequence));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(&temporary_path) {
            Ok(file) => return Ok((temporary_path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).context("create temporary repository gate report"),
        }
    }
    bail!("unable to allocate a temporary repository gate report file")
}

#[cfg(test)]
mod tested_impact_receipt_tests {
    use super::*;

    #[test]
    fn omitted_gate_receipt_keeps_verified_impact_and_claims_no_coverage() {
        let root = tempfile::tempdir().unwrap();
        let gate = "evaluation_cognitive_benefit";
        let result = json!({
            "id": gate, "state":"not_applicable", "command":["cargo"],
            "testedImpact":{"state":"confirmed_unaffected", "receiptDigest":"sha256:test"},
            "notApplicableReason":"confirmed_unaffected_by_tested_source",
            "coverageClaimed":false,
        });
        write_gate_receipt(root.path(), gate, &result, &Value::Null).unwrap();
        let stored: Value =
            serde_json::from_slice(&std::fs::read(gate_receipt_path(root.path(), gate)).unwrap())
                .unwrap();
        for field in [
            "state",
            "testedImpact",
            "notApplicableReason",
            "coverageClaimed",
        ] {
            assert_eq!(stored[field], result[field]);
        }
        assert!(stored["exitCode"].is_null());
    }
}
