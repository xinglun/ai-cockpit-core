#[path = "governance_controls/managed_summary_write_rule.rs"]
mod managed_summary_write_rule;
use managed_summary_write_rule::managed_summary_write_preserves_prior;

#[path = "acceptance_control_rule.rs"]
mod acceptance_control_rule;

use acceptance_control_rule::{AcceptanceReference, acceptance_reference_route};

#[path = "intent_alignment_control_rule.rs"]
mod intent_alignment_control_rule;

use intent_alignment_control_rule::{IntentAlignmentControl, intent_alignment_control};

#[path = "preflight_review_record_rule.rs"]
mod preflight_review_record_rule;

use preflight_review_record_rule::{
    RecordedPreflightBinding, preflight_record_binding, review_digest_matches,
};

#[path = "scenario_coverage_record_rule.rs"]
mod scenario_coverage_record_rule;

use scenario_coverage_record_rule::{
    scenario_coverage_record_blocks, scenario_required_contract_mismatch,
    scenario_unverified_blocks_completion,
};

#[path = "evidence_class_record_rule.rs"]
mod evidence_class_record_rule;

use evidence_class_record_rule::{
    evidence_class_record_allows, evidence_class_record_uses_verification,
};

#[path = "final_dimensions_context_rule.rs"]
mod final_dimensions_context_rule;

use final_dimensions_context_rule::final_dimensions_context_drift;

#[path = "mixed_governance_publication.rs"]
mod mixed_governance_publication;

use crate::{ObserverError, repository_id};
use chrono::DateTime;
use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
use cockpit_core::{Digest, EvidenceState};
use cockpit_protocol::{
    CheckpointEvidence, Contract, PreflightDecisionEvidence, RuntimeContext,
    VerificationDeclaration, validate_scenario_coverage_projection,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const STRICT_AGENT_RISK_CHECKS: [&str; 6] = [
    "aiWorkItem",
    "aiScope",
    "aiAgentRisk",
    "aiSummary",
    "aiStatus",
    "aiStatusCheck",
];

pub fn required_verification_checks(contract: &Contract) -> Vec<String> {
    let mut checks = contract
        .verification
        .iter()
        .filter_map(|declaration| match declaration {
            VerificationDeclaration::Check(check) if check.required => {
                Some(check.check.trim().to_owned())
            }
            VerificationDeclaration::Legacy(_) => None,
            VerificationDeclaration::Check(_) => None,
        })
        .filter(|check| !check.is_empty())
        .collect::<Vec<_>>();
    checks.sort();
    checks.dedup();
    if contract
        .checkpoint_policy
        .as_ref()
        .is_some_and(|policy| matches!(policy.profile.as_str(), "strict" | "release"))
    {
        checks.extend(STRICT_AGENT_RISK_CHECKS.iter().map(|check| (*check).into()));
        checks.sort();
        checks.dedup();
    }
    checks
}

pub fn validate_checkpoint_evidence_bindings(
    contract: &Contract,
    summary: &Value,
    expected_repository_id: &str,
    expected_snapshot_digest: &str,
    expected_contract_hash: &str,
) -> Result<(), Vec<String>> {
    let policy = contract.checkpoint_policy.as_ref();
    if policy.is_none() && summary.get("checkpointEvidence").is_none() {
        return Ok(());
    }
    let raw = summary
        .get("checkpointEvidence")
        .and_then(Value::as_array)
        .ok_or_else(|| vec!["checkpoint_evidence_missing".into()])?;
    let mut errors = Vec::new();
    let mut entries = Vec::with_capacity(raw.len());
    for value in raw {
        match serde_json::from_value::<CheckpointEvidence>(value.clone()) {
            Ok(entry) => {
                if let Err(entry_errors) = entry.validate_shape() {
                    errors.extend(entry_errors.into_iter().filter(|error| {
                        !(error == "post-verification amendment must invalidate required checks"
                            && entry.stage == "contract_amendment_revalidation"
                            && entry.required_checks == 0)
                    }));
                }
                if DateTime::parse_from_rfc3339(&entry.recorded_at).is_err() {
                    errors.push("checkpoint_evidence_recorded_at_invalid".into());
                }
                if entry.repository_id != expected_repository_id {
                    errors.push("checkpoint_evidence_repository_identity_mismatch".into());
                }
                if entry.work_item_id != contract.work_item_id {
                    errors.push("checkpoint_evidence_work_item_identity_mismatch".into());
                }
                if entry.stage == "before_finish"
                    && entry.repository_snapshot_digest.to_string() != expected_snapshot_digest
                {
                    errors.push("checkpoint_evidence_snapshot_stale".into());
                }
                entries.push(entry);
            }
            Err(_) => errors.push("checkpoint_evidence_malformed".into()),
        }
    }
    let required_checks = required_verification_checks(contract);
    let expected_required_checks = policy
        .map(|policy| {
            if policy.required_checks.is_empty() {
                required_checks.clone()
            } else {
                let mut checks = required_checks.clone();
                checks.extend(policy.required_checks.iter().cloned());
                checks.sort();
                checks.dedup();
                checks
            }
        })
        .unwrap_or(required_checks);
    let expected_acceptance = contract.acceptance_criteria.len() as u64;
    let expected_unknowns = contract.unknowns.len() as u64;
    let required_stages = policy
        .map(|policy| policy.required_stages.clone())
        .unwrap_or_else(|| vec!["before_edit".into(), "before_finish".into()]);
    let before_edit = entries.iter().find(|entry| entry.stage == "before_edit");
    let amendments = entries
        .iter()
        .filter(|entry| entry.stage == "contract_amendment_revalidation")
        .collect::<Vec<_>>();
    let before_edit_is_stale =
        before_edit.is_some_and(|entry| entry.contract_hash != expected_contract_hash);
    let mut amendment_chain_valid = !before_edit_is_stale;
    if before_edit_is_stale {
        if let Some(original) = before_edit {
            amendment_chain_valid = true;
            let original_hash = original.contract_hash.clone();
            let mut previous_hash = original_hash.clone();
            for amendment in &amendments {
                if amendment.original_before_edit_contract_hash.as_deref()
                    != Some(original_hash.as_str())
                    || amendment.previous_contract_hash.as_deref() != Some(previous_hash.as_str())
                    || amendment
                        .reason
                        .as_deref()
                        .is_none_or(|value| value.trim().is_empty())
                    || amendment.required_checks_passed != 0
                {
                    amendment_chain_valid = false;
                    errors.push("checkpoint_evidence_amendment_chain_invalid".into());
                    break;
                }
                previous_hash = amendment.contract_hash.clone();
            }
            if let Some(final_amendment) = amendments.last() {
                if final_amendment.contract_hash != expected_contract_hash {
                    amendment_chain_valid = false;
                    errors.push("checkpoint_evidence_amendment_contract_stale".into());
                }
                if final_amendment.verification_started {
                    let mut invalidated = final_amendment.invalidated_required_checks.clone();
                    invalidated.sort();
                    let mut expected = expected_required_checks.clone();
                    expected.sort();
                    if invalidated != expected
                        || final_amendment
                            .required_checks_passed_at_amendment
                            .is_none_or(|passed| passed > expected.len() as u64)
                    {
                        amendment_chain_valid = false;
                        errors.push("checkpoint_evidence_amendment_invalidation_invalid".into());
                    }
                }
            } else {
                amendment_chain_valid = false;
                errors.push("checkpoint_evidence_amendment_missing".into());
            }
        } else {
            amendment_chain_valid = false;
            errors.push("checkpoint_evidence_before_edit_missing".into());
        }
    }
    if !amendments.is_empty() && !before_edit_is_stale {
        errors.push("checkpoint_evidence_amendment_without_stale_contract".into());
    }
    let latest_resume_at = contract.resume_history.last().map(|entry| {
        DateTime::parse_from_rfc3339(&entry.recorded_at).map_err(|_| {
            errors.push("checkpoint_evidence_resume_timestamp_invalid".into());
        })
    });
    let latest_resume_at = latest_resume_at.and_then(Result::ok);
    for stage in required_stages {
        let matches = entries.iter().filter(|entry| entry.stage == stage).count();
        if matches != 1 {
            errors.push(format!("checkpoint_evidence_stage_count:{stage}"));
        }
    }
    for entry in &entries {
        if entry.stage == "before_edit"
            && entry.contract_hash != expected_contract_hash
            && !amendment_chain_valid
        {
            errors.push("checkpoint_evidence_contract_stale_before_edit".into());
        }
        if entry.stage == "before_finish" && entry.contract_hash != expected_contract_hash {
            errors.push("checkpoint_evidence_contract_stale_before_finish".into());
        }
        let historical_checkpoint = matches!(
            entry.stage.as_str(),
            "before_edit" | "contract_amendment_revalidation"
        ) && (before_edit_is_stale && amendment_chain_valid);
        if entry.acceptance_count != expected_acceptance && !historical_checkpoint {
            errors.push("checkpoint_evidence_acceptance_count_stale".into());
        }
        if entry.unknown_count != expected_unknowns && !historical_checkpoint {
            errors.push("checkpoint_evidence_unknown_count_stale".into());
        }
        if entry.required_checks != expected_required_checks.len() as u64 && !historical_checkpoint
        {
            errors.push("checkpoint_evidence_required_checks_count_stale".into());
        }
        if entry.stage == "before_finish"
            && entry.required_checks_passed != expected_required_checks.len() as u64
        {
            errors.push("checkpoint_evidence_required_checks_not_passed".into());
        }
        if let Some(resume_at) = latest_resume_at.as_ref()
            && DateTime::parse_from_rfc3339(&entry.recorded_at)
                .ok()
                .is_none_or(|recorded_at| recorded_at < *resume_at)
        {
            errors.push("checkpoint_evidence_resume_stale".into());
        }
    }
    let verification = summary
        .get("verification")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for required in expected_required_checks {
        let matches = verification
            .iter()
            .filter(|item| item.get("check").and_then(Value::as_str) == Some(required.as_str()))
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            errors.push(format!("required_verification_gate_count:{required}"));
        } else if matches[0].get("result").and_then(Value::as_str) != Some("passed") {
            errors.push(format!("required_verification_gate_failed:{required}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub const FINAL_DIMENSIONS: [&str; 20] = [
    "installation",
    "upgrade",
    "uninstall",
    "lifecycle",
    "absurd_tests",
    "injection",
    "unknown",
    "agent_self_assertion",
    "real_adopter",
    "provider_evidence",
    "enterprise_boundary",
    "task_outcome",
    "documentation",
    "multilingual",
    "performance",
    "code_quality",
    "stale_assets",
    "recovery",
    "capability_truth",
    "north_star",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernanceFinding {
    pub code: String,
    pub message: String,
    pub severity: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernanceControlsReport {
    pub state: String,
    pub scenario_coverage: String,
    pub acceptance_evidence: String,
    pub evidence_classes: String,
    pub intent_alignment: String,
    pub final_dimensions: String,
    pub unknowns: Vec<String>,
    pub findings: Vec<GovernanceFinding>,
}

pub fn governance_controls_gaps_for_finish(report: &GovernanceControlsReport) -> Vec<String> {
    let mut gaps = Vec::new();
    for (state, acceptable, code) in [
        (
            report.scenario_coverage.as_str(),
            &(["verified", "not_applicable"] as [&str; 2]),
            "scenario_coverage_insufficient",
        ),
        (
            report.acceptance_evidence.as_str(),
            &(["verified", "not_applicable"] as [&str; 2]),
            "acceptance_evidence_insufficient",
        ),
        (
            report.evidence_classes.as_str(),
            &(["verified", "not_applicable"] as [&str; 2]),
            "evidence_classes_insufficient",
        ),
        (
            report.final_dimensions.as_str(),
            &(["verified", "not_applicable"] as [&str; 2]),
            "final_dimensions_insufficient",
        ),
    ] {
        if !acceptable.contains(&state) {
            gaps.push(code.to_owned());
        }
    }
    let optional_alignment_is_unrecorded = report.intent_alignment == "unknown"
        && report
            .unknowns
            .iter()
            .any(|unknown| unknown == "intent_alignment_missing");
    if !matches!(
        report.intent_alignment.as_str(),
        "resolved" | "not_applicable"
    ) && !optional_alignment_is_unrecorded
    {
        gaps.push("intent_alignment_insufficient".into());
    }
    let material_unknowns = report
        .unknowns
        .iter()
        .filter(|unknown| unknown.as_str() != "intent_alignment_missing")
        .count();
    if report.state == "blocked" || material_unknowns > 0 {
        gaps.extend(
            report
                .findings
                .iter()
                .filter(|finding| finding.severity == "error")
                .map(|finding| finding.code.clone()),
        );
        if report.state == "unknown" && material_unknowns > 0 {
            gaps.push("governance_controls_unknown".into());
        }
    }
    gaps.sort();
    gaps.dedup();
    gaps
}

fn evidence_class_projection_report(
    state: EvidenceState,
) -> (String, Vec<String>, Vec<GovernanceFinding>) {
    match state {
        EvidenceState::Complete => ("verified".into(), Vec::new(), Vec::new()),
        EvidenceState::Missing => (
            "unknown".into(),
            vec!["evidence_classes_missing".into()],
            vec![finding(
                "evidence_classes_missing",
                "required custom evidence classes have no complete projection",
                "warning",
            )],
        ),
        EvidenceState::Stale => (
            "unknown".into(),
            vec!["evidence_classes_stale".into()],
            vec![finding(
                "evidence_classes_stale",
                "custom evidence class projection is stale for the current Contract or file bytes",
                "warning",
            )],
        ),
        EvidenceState::Contradictory => (
            "blocked".into(),
            vec!["evidence_classes_contradictory".into()],
            vec![finding(
                "evidence_classes_contradictory",
                "custom evidence class projection is malformed or violates its file boundary",
                "error",
            )],
        ),
        EvidenceState::Unknown => (
            "unknown".into(),
            vec!["evidence_classes_unknown".into()],
            vec![finding(
                "evidence_classes_unknown",
                "custom evidence class projection could not be validated",
                "warning",
            )],
        ),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalDimensionItem {
    pub status: String,
    pub evidence: Vec<String>,
    #[serde(default)]
    pub limitations: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalDimensionsReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub summary_digest: Digest,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub decision: String,
    pub dimensions: BTreeMap<String, FinalDimensionItem>,
    #[serde(default)]
    pub limitations: Vec<String>,
    #[serde(default)]
    pub four_pillar_projection: Option<BTreeMap<String, Vec<String>>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinalDimensionsReport {
    pub state: String,
    pub decision: Option<String>,
    pub unknowns: Vec<String>,
    pub findings: Vec<GovernanceFinding>,
}

fn finding(code: &str, message: impl Into<String>, severity: &str) -> GovernanceFinding {
    GovernanceFinding {
        code: code.into(),
        message: message.into(),
        severity: severity.into(),
    }
}

fn high_risk(contract: &Value) -> bool {
    let risk = contract
        .get("risk")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let operation = contract
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    risk.to_ascii_lowercase().contains("high")
        || super::has_legacy_destructive_risk(risk)
        || [
            "release",
            "release_distribution",
            "installer",
            "auth",
            "ci",
            "migration",
            "security",
            "api_change",
        ]
        .iter()
        .any(|candidate| operation == *candidate)
}

fn nonempty_string(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}

fn array(value: Option<&Value>) -> Option<&Vec<Value>> {
    value.and_then(Value::as_array)
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        .unwrap_or(false)
}

pub fn validate_scenario_coverage_values(
    contract: &Value,
    summary: &Value,
) -> (String, Vec<String>, Vec<GovernanceFinding>) {
    let high_risk = high_risk(contract);
    let Some(raw_contract_entries) = contract
        .get("scenarioCoverage")
        .filter(|value| !value.is_null())
    else {
        if high_risk {
            return (
                "blocked".into(),
                vec!["scenario_coverage_required_for_high_risk".into()],
                vec![finding(
                    "scenario_coverage_required_for_high_risk",
                    "high-risk Contract has no scenarioCoverage declaration",
                    "error",
                )],
            );
        }
        return ("not_applicable".into(), Vec::new(), Vec::new());
    };
    if let Err(errors) = validate_scenario_coverage_projection(raw_contract_entries) {
        return (
            "blocked".into(),
            vec!["scenario_coverage_invalid".into()],
            errors
                .into_iter()
                .map(|message| finding("scenario_coverage_invalid", message, "error"))
                .collect(),
        );
    }
    let Some(contract_entries) = raw_contract_entries.as_array() else {
        unreachable!("scenario coverage shape was validated above");
    };
    if contract_entries.is_empty() {
        if !high_risk {
            return ("not_applicable".into(), Vec::new(), Vec::new());
        }
        return (
            "blocked".into(),
            vec!["scenario_coverage_empty".into()],
            vec![finding(
                "scenario_coverage_empty",
                "scenarioCoverage must contain an explicit scenario",
                "error",
            )],
        );
    }
    if summary.get("scenarioCoverage").is_some()
        && summary
            .get("scenarioCoverage")
            .and_then(Value::as_array)
            .is_none()
    {
        return (
            "blocked".into(),
            vec!["scenario_summary_invalid".into()],
            vec![finding(
                "scenario_summary_invalid",
                "Summary scenarioCoverage must be a list",
                "error",
            )],
        );
    }
    let entries = if let Some(summary_entries) = array(summary.get("scenarioCoverage")) {
        let contract_required: BTreeMap<&str, bool> = contract_entries
            .iter()
            .filter_map(|entry| {
                Some((
                    entry.get("scenario")?.as_str()?,
                    entry.get("required")?.as_bool()?,
                ))
            })
            .collect();
        let summary_names: BTreeSet<&str> = summary_entries
            .iter()
            .filter_map(|entry| entry.get("scenario").and_then(Value::as_str))
            .collect();
        if !contract_required
            .keys()
            .copied()
            .eq(summary_names.iter().copied())
        {
            return (
                "blocked".into(),
                vec!["scenario_contract_summary_mismatch".into()],
                vec![finding(
                    "scenario_contract_summary_mismatch",
                    "Contract and Summary scenarioCoverage names do not match",
                    "error",
                )],
            );
        }
        if high_risk
            && let Some(name) = summary_entries.iter().find_map(|entry| {
                let name = entry.get("scenario")?.as_str()?;
                let summary_required = entry.get("required")?.as_bool()?;
                let declared_required = *contract_required.get(name)?;
                scenario_required_contract_mismatch!(declared_required, summary_required)
                    .then_some(name)
            })
        {
            return (
                "blocked".into(),
                vec!["scenario_required_contract_mismatch".into()],
                vec![finding(
                    "scenario_required_contract_mismatch",
                    format!("Summary scenario {name} must retain the Contract required flag"),
                    "error",
                )],
            );
        }
        summary_entries
    } else if high_risk {
        return (
            "blocked".into(),
            vec!["scenario_coverage_summary_missing".into()],
            vec![finding(
                "scenario_coverage_summary_missing",
                "high-risk scenario coverage has no Summary evidence projection",
                "error",
            )],
        );
    } else {
        contract_entries
    };
    let mut names = BTreeSet::new();
    let mut unknowns = Vec::new();
    let mut findings = Vec::new();
    let mut blocked = false;
    for (index, entry) in entries.iter().enumerate() {
        let name = entry
            .get("scenario")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if name.trim().is_empty() {
            blocked = true;
            findings.push(finding(
                "scenario_name_missing",
                format!("scenarioCoverage[{index}] has no scenario name"),
                "error",
            ));
            continue;
        }
        if !names.insert(name.to_string()) {
            blocked = true;
            findings.push(finding(
                "scenario_duplicate",
                format!("scenarioCoverage contains duplicate scenario {name}"),
                "error",
            ));
        }
        let required = entry
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if entry.get("required").and_then(Value::as_bool).is_none() {
            blocked = true;
            findings.push(finding(
                "scenario_required_invalid",
                format!("scenario {name} must declare required as boolean"),
                "error",
            ));
        }
        let status = entry
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !matches!(status, "verified" | "unverified" | "not_applicable") {
            blocked = true;
            findings.push(finding(
                "scenario_status_invalid",
                format!("scenario {name} has unsupported status"),
                "error",
            ));
            continue;
        }
        let has_evidence = array(entry.get("evidence")).is_some_and(|items| {
            !items.is_empty() && items.iter().all(|item| nonempty_string(Some(item)))
        });
        if status == "verified" && !has_evidence {
            blocked = true;
            findings.push(finding(
                "scenario_verified_without_evidence",
                format!("verified scenario {name} has no evidence"),
                "error",
            ));
        }
        if status == "not_applicable" && !nonempty_string(entry.get("reason")) {
            blocked = true;
            findings.push(finding(
                "scenario_not_applicable_without_reason",
                format!("not_applicable scenario {name} has no reason"),
                "error",
            ));
        }
        let unverified = status == "unverified";
        if required && unverified {
            unknowns.push(format!("required_scenario_unverified:{name}"));
        }
        if scenario_unverified_blocks_completion!(high_risk, required, unverified) {
            blocked = true;
            findings.push(finding(
                "required_scenario_unverified",
                format!("required scenario {name} is unverified"),
                "error",
            ));
        }
    }
    if blocked {
        ("blocked".into(), unknowns, findings)
    } else if unknowns.is_empty() {
        ("verified".into(), unknowns, findings)
    } else {
        ("unknown".into(), unknowns, findings)
    }
}

pub fn scenario_coverage_preflight_unknowns(contract: &Value) -> Vec<String> {
    if let Some(value) = contract
        .get("scenarioCoverage")
        .filter(|value| !value.is_null())
        && validate_scenario_coverage_projection(value).is_err()
    {
        return vec!["scenario_coverage_invalid".into()];
    }
    if !high_risk(contract) {
        return Vec::new();
    }
    let Some(entries) = array(contract.get("scenarioCoverage")) else {
        return vec!["scenario_coverage_required_for_high_risk".into()];
    };
    if entries.is_empty() {
        return vec!["scenario_coverage_empty".into()];
    }
    let mut unknowns = Vec::new();
    for entry in entries {
        let name = entry
            .get("scenario")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("unknown");
        let status = entry
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match status {
            "unverified" if entry.get("required").and_then(Value::as_bool) == Some(true) => {
                let expected = entry
                    .get("expected")
                    .or_else(|| entry.get("expectedResult"));
                let planned =
                    nonempty_string(expected) && nonempty_string(entry.get("verificationPlan"));
                if !planned {
                    unknowns.push(format!("required_scenario_unverified:{name}"));
                }
            }
            "verified" => {
                if array(entry.get("evidence")).is_none_or(|items| items.is_empty()) {
                    unknowns.push(format!("scenario_coverage_evidence_missing:{name}"));
                }
            }
            "not_applicable" => {
                if !nonempty_string(entry.get("reason")) {
                    unknowns.push(format!("scenario_coverage_reason_missing:{name}"));
                }
            }
            "unverified" => {}
            _ => unknowns.push(format!("scenario_coverage_status_invalid:{name}")),
        }
    }
    unknowns
}

fn acceptance_ids(contract: &Contract) -> (Vec<String>, bool, Vec<GovernanceFinding>) {
    let mut ids = Vec::new();
    let mut numbered = false;
    let mut findings = Vec::new();
    for criterion in &contract.acceptance_criteria {
        let Some((prefix, _)) = criterion.split_once(':') else {
            continue;
        };
        if prefix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_uppercase)
            && !prefix.chars().any(char::is_whitespace)
        {
            numbered = true;
            let suffix = &prefix[1..];
            if !suffix.is_empty() && !suffix.bytes().all(|b| b.is_ascii_digit()) {
                findings.push(finding(
                    "acceptance_id_invalid",
                    format!("invalid acceptance identifier {prefix}"),
                    "error",
                ));
            } else if !ids.insert_unique(prefix.to_string()) {
                findings.push(finding(
                    "acceptance_id_duplicate",
                    format!("duplicate acceptance identifier {prefix}"),
                    "error",
                ));
            }
        }
    }
    (ids, numbered, findings)
}

trait InsertUnique {
    fn insert_unique(&mut self, value: String) -> bool;
}

impl InsertUnique for Vec<String> {
    fn insert_unique(&mut self, value: String) -> bool {
        if self.iter().any(|item| item == &value) {
            false
        } else {
            self.push(value);
            true
        }
    }
}

pub fn validate_acceptance_evidence_values(
    contract: &Contract,
    summary: &Value,
) -> (String, Vec<String>, Vec<GovernanceFinding>) {
    let (ids, numbered, mut findings) = acceptance_ids(contract);
    if !numbered {
        return ("not_applicable".into(), Vec::new(), findings);
    }
    let Some(items) = array(summary.get("acceptanceEvidence")) else {
        return (
            "unknown".into(),
            vec!["acceptance_evidence_missing".into()],
            vec![finding(
                "acceptance_evidence_missing",
                "numbered acceptance criteria have no acceptanceEvidence projection",
                "error",
            )],
        );
    };
    let mut seen = BTreeSet::new();
    for item in items {
        let id = item
            .get("acceptanceId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match acceptance_reference_route!(
            ids.iter().any(|known| known == id),
            seen.insert(id.to_string())
        ) {
            AcceptanceReference::Unknown => {
                findings.push(finding(
                    "acceptance_id_unknown",
                    format!("acceptanceEvidence references unknown id {id}"),
                    "error",
                ));
                continue;
            }
            AcceptanceReference::Duplicate => findings.push(finding(
                "acceptance_evidence_duplicate",
                format!("acceptanceEvidence repeats {id}"),
                "error",
            )),
            AcceptanceReference::Current => {}
        }
        let Some(evidence) = array(item.get("evidence")) else {
            findings.push(finding(
                "acceptance_evidence_missing_items",
                format!("acceptance {id} has no evidence items"),
                "error",
            ));
            continue;
        };
        if evidence.is_empty() {
            findings.push(finding(
                "acceptance_evidence_missing_items",
                format!("acceptance {id} has no evidence items"),
                "error",
            ));
        }
        for evidence_item in evidence {
            for key in ["type", "path", "locator", "verification"] {
                if !nonempty_string(evidence_item.get(key)) {
                    findings.push(finding(
                        "acceptance_evidence_field_missing",
                        format!("acceptance {id} evidence is missing {key}"),
                        "error",
                    ));
                }
            }
        }
    }
    for id in &ids {
        if !seen.contains(id) {
            findings.push(finding(
                "acceptance_evidence_item_missing",
                format!("acceptance {id} has no evidence mapping"),
                "error",
            ));
        }
    }
    if findings.iter().any(|item| item.severity == "error") {
        ("blocked".into(), Vec::new(), findings)
    } else {
        ("verified".into(), Vec::new(), findings)
    }
}

pub fn validate_intent_alignment_values(
    contract: &Contract,
    summary: &Value,
) -> (String, Vec<String>, Vec<GovernanceFinding>) {
    if contract.intent.is_empty() {
        return ("not_applicable".into(), Vec::new(), Vec::new());
    }
    let Some(alignment) = summary.get("intentAlignment") else {
        return (
            "unknown".into(),
            vec!["intent_alignment_missing".into()],
            vec![finding(
                "intent_alignment_missing",
                "declared intent has no alignment projection",
                "warning",
            )],
        );
    };
    let state = alignment
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(state, "resolved" | "unknown" | "unresolved") {
        return (
            "blocked".into(),
            vec!["intent_alignment_state_invalid".into()],
            vec![finding(
                "intent_alignment_state_invalid",
                "intentAlignment.state must be resolved, unknown, or unresolved",
                "error",
            )],
        );
    }
    let evidence = array(alignment.get("evidence")).is_some_and(|items| {
        !items.is_empty() && items.iter().all(|item| nonempty_string(Some(item)))
    });
    match intent_alignment_control!(
        state == "resolved",
        evidence,
        state == "unresolved",
        nonempty_string(alignment.get("reason"))
    ) {
        IntentAlignmentControl::MissingEvidence => (
            "blocked".into(),
            vec!["intent_alignment_evidence_missing".into()],
            vec![finding(
                "intent_alignment_evidence_missing",
                "resolved intent alignment requires evidence",
                "error",
            )],
        ),
        IntentAlignmentControl::MissingReason => (
            "blocked".into(),
            vec!["intent_alignment_reason_missing".into()],
            vec![finding(
                "intent_alignment_reason_missing",
                "unresolved intent alignment requires a reason",
                "error",
            )],
        ),
        IntentAlignmentControl::StructurallyComplete => (state.into(), Vec::new(), Vec::new()),
    }
}

pub fn validate_final_dimensions_value(
    value: &Value,
    expected_repository_id: Option<&str>,
    expected_work_item_id: Option<&str>,
) -> FinalDimensionsReport {
    validate_final_dimensions_value_with_runtime(
        value,
        expected_repository_id,
        expected_work_item_id,
        None,
    )
}

pub fn validate_final_dimensions_value_with_runtime(
    value: &Value,
    expected_repository_id: Option<&str>,
    expected_work_item_id: Option<&str>,
    expected_runtime: Option<&RuntimeContext>,
) -> FinalDimensionsReport {
    let mut report = FinalDimensionsReport {
        state: "verified".into(),
        ..FinalDimensionsReport::default()
    };
    let receipt: FinalDimensionsReceipt = match serde_json::from_value(value.clone()) {
        Ok(receipt) => receipt,
        Err(error) => {
            report.state = "blocked".into();
            report.unknowns.push("final_dimensions_malformed".into());
            report.findings.push(finding(
                "final_dimensions_malformed",
                error.to_string(),
                "error",
            ));
            return report;
        }
    };
    report.decision = Some(receipt.decision.clone());
    if receipt.schema_version != 1 {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_dimensions_schema_invalid",
            "unsupported final dimensions schemaVersion",
            "error",
        ));
    }
    let (
        repository_mismatch,
        work_item_mismatch,
        runtime_version_mismatch,
        runtime_digest_mismatch,
    ) = final_dimensions_context_drift!(
        expected_repository_id.is_none_or(|expected| expected == receipt.repository_id),
        expected_work_item_id.is_none_or(|expected| expected == receipt.work_item_id),
        expected_runtime.is_none_or(|runtime| receipt.runtime_version == runtime.runtime_version),
        expected_runtime.is_none_or(|runtime| receipt.runtime_digest == runtime.runtime_digest)
    );
    if repository_mismatch {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_dimensions_repository_mismatch",
            "final dimensions repository identity does not match context",
            "error",
        ));
    }
    if work_item_mismatch {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_dimensions_work_item_mismatch",
            "final dimensions Work Item does not match context",
            "error",
        ));
    }
    if receipt.runtime_version.trim().is_empty() {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_runtime_version_missing",
            "final dimensions runtimeVersion must not be empty",
            "error",
        ));
    }
    if runtime_version_mismatch {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_runtime_version_mismatch",
            "final dimensions runtimeVersion does not match the current Runtime",
            "error",
        ));
    }
    if runtime_digest_mismatch {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_runtime_digest_mismatch",
            "final dimensions runtimeDigest does not match the current Runtime",
            "error",
        ));
    }
    let expected: BTreeSet<String> = FINAL_DIMENSIONS.iter().map(|item| (*item).into()).collect();
    let actual: BTreeSet<String> = receipt.dimensions.keys().cloned().collect();
    for missing in expected.difference(&actual) {
        report.state = "blocked".into();
        report
            .unknowns
            .push(format!("final_dimension_missing:{missing}"));
        report.findings.push(finding(
            "final_dimension_missing",
            format!("missing final dimension {missing}"),
            "error",
        ));
    }
    for extra in actual.difference(&expected) {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_dimension_unknown",
            format!("unknown final dimension {extra}"),
            "error",
        ));
    }
    for (name, dimension) in &receipt.dimensions {
        if dimension.status.trim().is_empty() {
            report.state = "blocked".into();
            report.findings.push(finding(
                "final_dimension_status_missing",
                format!("dimension {name} has no status"),
                "error",
            ));
        }
        if dimension.status == "verified" && dimension.evidence.is_empty() {
            report.state = "blocked".into();
            report.findings.push(finding(
                "final_dimension_evidence_missing",
                format!("verified dimension {name} has no evidence"),
                "error",
            ));
        }
    }
    if !matches!(receipt.decision.as_str(), "GO" | "CONDITIONAL_GO" | "NO_GO") {
        report.state = "blocked".into();
        report.findings.push(finding(
            "final_decision_invalid",
            "final dimensions decision must be GO, CONDITIONAL_GO, or NO_GO",
            "error",
        ));
    }
    if receipt.decision == "GO" {
        for required in ["real_adopter", "provider_evidence"] {
            if receipt
                .dimensions
                .get(required)
                .is_none_or(|item| item.status != "verified")
            {
                report.state = "blocked".into();
                report.findings.push(finding(
                    "go_prerequisite_missing",
                    format!("GO requires verified {required}"),
                    "error",
                ));
            }
        }
    }
    if let Some(pillars) = receipt.four_pillar_projection
        && pillars.contains_key("4D")
    {
        report.state = "blocked".into();
        report.findings.push(finding(
            "ambiguous_four_dimension_field",
            "literal 4D field is not part of the protocol",
            "error",
        ));
    }
    report
}

pub fn validate_work_item_governance_controls(
    root: &Path,
    work_item_id: &str,
) -> Result<GovernanceControlsReport, ObserverError> {
    validate_work_item_governance_controls_internal(root, work_item_id, None)
}

pub fn validate_work_item_governance_controls_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<GovernanceControlsReport, ObserverError> {
    validate_work_item_governance_controls_internal(root, work_item_id, Some(runtime))
}

fn validate_work_item_governance_controls_internal(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
) -> Result<GovernanceControlsReport, ObserverError> {
    let ai = root.join(".ai");
    let candidates = [
        ai.join(format!("work-items/active/{work_item_id}.contract.json")),
        ai.join(format!("work-items/archive/{work_item_id}.archive.json")),
    ];
    let path = candidates
        .iter()
        .find(|path| regular_file(path))
        .ok_or_else(|| ObserverError::State {
            path: candidates[0].clone(),
            message: "Work Item Contract/Archive not found".into(),
        })?;
    let is_archive_manifest = path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().ends_with(".archive.json"));
    let archive_manifest = if is_archive_manifest {
        Some(
            serde_json::from_slice::<Value>(&fs::read(path).map_err(|source| {
                ObserverError::Read {
                    path: path.clone(),
                    source,
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?,
        )
    } else {
        None
    };
    let contract_path = if let Some(manifest) = archive_manifest.as_ref() {
        manifest
            .pointer("/files/contractPath")
            .and_then(Value::as_str)
            .map(|relative| root.join(relative))
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "archive manifest has no contractPath".into(),
            })?
    } else {
        path.clone()
    };
    let contract_value: Value =
        serde_json::from_slice(&fs::read(&contract_path).map_err(|source| {
            ObserverError::Read {
                path: contract_path.clone(),
                source,
            }
        })?)
        .map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    let contract: Contract =
        serde_json::from_value(contract_value.clone()).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: format!("invalid Contract: {error}"),
        })?;
    let summary_path = if let Some(manifest) = archive_manifest.as_ref() {
        manifest
            .pointer("/files/summaryPath")
            .and_then(Value::as_str)
            .map(|relative| root.join(relative))
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "archive manifest has no summaryPath".into(),
            })?
    } else {
        ai.join(format!("work-items/active/{work_item_id}.summary.json"))
    };
    if fs::symlink_metadata(&summary_path).is_ok() && !regular_file(&summary_path) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "Work Item Summary must be a regular non-symlink file".into(),
        });
    }
    let summary: Value = if regular_file(&summary_path) {
        serde_json::from_slice(
            &fs::read(&summary_path).map_err(|source| ObserverError::Read {
                path: summary_path.clone(),
                source,
            })?,
        )
        .map_err(|error| ObserverError::State {
            path: summary_path,
            message: error.to_string(),
        })?
    } else {
        Value::Object(Default::default())
    };
    let (scenario_state, mut unknowns, mut findings) =
        validate_scenario_coverage_values(&contract_value, &summary);
    let (acceptance_state, acceptance_unknowns, acceptance_findings) =
        validate_acceptance_evidence_values(&contract, &summary);
    unknowns.extend(acceptance_unknowns);
    findings.extend(acceptance_findings);
    let evidence_class_state =
        crate::evidence_class_projection_state(root, &contract, &summary, is_archive_manifest)?;
    let (evidence_classes, evidence_class_unknowns, evidence_class_findings) =
        evidence_class_projection_report(evidence_class_state);
    unknowns.extend(evidence_class_unknowns);
    findings.extend(evidence_class_findings);
    let (intent_state, intent_unknowns, intent_findings) =
        validate_intent_alignment_values(&contract, &summary);
    unknowns.extend(intent_unknowns);
    findings.extend(intent_findings);
    let (final_state, final_unknowns, final_findings) =
        if let Some(receipt) = summary.get("finalDimensions") {
            let report = validate_final_dimensions_value_with_runtime(
                receipt,
                Some(&repository_id(root).to_string()),
                Some(work_item_id),
                runtime,
            );
            (report.state, report.unknowns, report.findings)
        } else {
            ("not_applicable".into(), Vec::new(), Vec::new())
        };
    unknowns.extend(final_unknowns);
    findings.extend(final_findings);
    let state = if findings.iter().any(|item| item.severity == "error") {
        "blocked"
    } else if unknowns.is_empty() {
        "verified"
    } else {
        "unknown"
    };
    Ok(GovernanceControlsReport {
        state: state.into(),
        scenario_coverage: scenario_state,
        acceptance_evidence: acceptance_state,
        evidence_classes,
        intent_alignment: intent_state,
        final_dimensions: final_state,
        unknowns,
        findings,
    })
}

pub fn record_work_item_governance_controls(
    root: &Path,
    work_item_id: &str,
    controls: &Value,
) -> Result<Value, ObserverError> {
    record_work_item_governance_controls_without_caller(root, work_item_id, controls, None)
}

pub(super) fn record_work_item_governance_controls_without_caller(
    root: &Path,
    work_item_id: &str,
    controls: &Value,
    runtime: Option<&RuntimeContext>,
) -> Result<Value, ObserverError> {
    crate::validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = crate::acquire_lifecycle_lock(&root, work_item_id)?;
    crate::task_authorization::reject_legacy_task_write(&root, work_item_id)?;
    if mixed_governance_publication::is_request(controls) {
        let runtime = runtime.ok_or_else(|| ObserverError::State {
            path: root.clone(),
            message: "mixed review and controls require current Runtime admission".into(),
        })?;
        return record_work_item_governance_controls_unlocked(
            &root,
            work_item_id,
            controls,
            Some(runtime),
            Some(mixed_governance_publication::Context {
                lock: &_lifecycle_lock,
                runtime,
                caller: None,
            }),
        );
    }
    mixed_governance_publication::require_no_pending(&_lifecycle_lock, work_item_id)?;
    record_work_item_governance_controls_unlocked(&root, work_item_id, controls, runtime, None)
}

pub fn record_work_item_governance_controls_with_runtime(
    root: &Path,
    work_item_id: &str,
    controls: &Value,
    runtime: &RuntimeContext,
) -> Result<Value, ObserverError> {
    record_work_item_governance_controls_with_caller(root, work_item_id, controls, runtime, None)
}

pub fn record_work_item_governance_controls_with_caller(
    root: &Path,
    work_item_id: &str,
    controls: &Value,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<Value, ObserverError> {
    crate::validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if let Some(request) = controls.get("archivedRecoveryPlan") {
        if controls.as_object().is_none_or(|object| object.len() != 1) {
            return Err(ObserverError::State {
                path: root,
                message: "an archived recovery plan must be read separately from any write".into(),
            });
        }
        return crate::task_authorization::plan_exact_archived_recovery(
            &root,
            work_item_id,
            request,
            runtime,
        );
    }
    let _lifecycle_lock = if controls.as_object().is_some_and(|fields| {
        fields.len() == 1 && fields.contains_key("taskAuthorizationTermination")
    }) {
        crate::acquire_lifecycle_lock_for_authority_termination(&root, work_item_id)?
    } else {
        crate::acquire_lifecycle_lock(&root, work_item_id)?
    };
    if let Some(decision) = controls.get("archivedRecoveryDecision") {
        if controls.as_object().is_none_or(|object| object.len() != 1) {
            return Err(ObserverError::State {
                path: root,
                message: "an archived recovery decision must be the only governance operation"
                    .into(),
            });
        }
        _lifecycle_lock.require_subject(&root, work_item_id)?;
        return crate::task_authorization::record_exact_archived_recovery_decision(
            &root,
            work_item_id,
            decision,
            runtime,
            caller,
        );
    }
    if let Some(value) = controls.get("taskAuthorizationTermination") {
        if controls.as_object().is_none_or(|object| object.len() != 1) {
            return Err(ObserverError::State {
                path: root,
                message: "task termination must be the only governance operation".into(),
            });
        }
        _lifecycle_lock.require_subject(&root, work_item_id)?;
        let recorded = crate::task_authorization::record_termination_unlocked(
            &root,
            work_item_id,
            value,
            runtime,
        )?;
        _lifecycle_lock.require_subject(&root, work_item_id)?;
        return Ok(recorded);
    }
    if controls
        .as_object()
        .is_some_and(|object| object.len() == 1 && object.contains_key("decisionEvidence"))
    {
        crate::action_admission::require_base_action_admission(
            &root,
            work_item_id,
            "record_governance_controls",
            runtime,
        )?;
        mixed_governance_publication::require_no_pending(&_lifecycle_lock, work_item_id)?;
        return record_work_item_governance_controls_unlocked(
            &root,
            work_item_id,
            controls,
            Some(runtime),
            None,
        );
    }
    let mixed_request = mixed_governance_publication::is_request(controls);
    crate::require_current_action_admission_with_caller(
        &root,
        work_item_id,
        "record_governance_controls",
        runtime,
        caller,
    )
    .map_err(|refusal| {
        if mixed_request {
            mixed_governance_publication::refine_admission_refusal(
                &root,
                work_item_id,
                &_lifecycle_lock,
                refusal,
            )
        } else {
            refusal
        }
    })?;
    if let Some(value) = controls.get("testFindingReview") {
        if controls.as_object().is_none_or(|o| o.len() != 1) {
            return Err(ObserverError::State {
                path: root,
                message: "testFindingReview must be the only controls operation".into(),
            });
        }
        return crate::test_finding_review::record_unlocked(&root, work_item_id, value);
    }
    let mixed = if mixed_request {
        Some(mixed_governance_publication::Context {
            lock: &_lifecycle_lock,
            runtime,
            caller,
        })
    } else {
        mixed_governance_publication::require_no_pending(&_lifecycle_lock, work_item_id)?;
        None
    };
    if mixed.is_none() && controls.get("decisionEvidence").is_none() {
        let destinations = OwnerReviewDestinations::open(&root)?;
        let check_current = || {
            crate::require_current_action_admission_with_caller(
                &root,
                work_item_id,
                "record_governance_controls",
                runtime,
                caller,
            )
            .map(|_| ())
        };
        return record_work_item_governance_controls_with_destinations(
            &root,
            work_item_id,
            controls,
            Some(runtime),
            Some((&destinations, &_lifecycle_lock, &check_current)),
            None,
        );
    }
    record_work_item_governance_controls_unlocked(
        &root,
        work_item_id,
        controls,
        Some(runtime),
        mixed,
    )
}

fn evidence_class_recording_state(
    root: &Path,
    contract: &Contract,
    summary: &Value,
) -> Result<EvidenceState, ObserverError> {
    let declared = contract
        .evidence_class_stages()
        .map_err(|message| ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message,
        })?
        .is_some();
    let no_terminal_marker = [
        format!(".ai/work-items/archive/{}.archive.json", contract.work_item_id),
        format!(".ai/decisions/{}.close.json", contract.work_item_id),
    ]
    .iter()
    .all(|path| {
        matches!(fs::symlink_metadata(root.join(path)), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    });
    let implementation_phase = matches!(
        summary["state"].as_str().and_then(SummaryState::from_wire),
        Some(SummaryState::ImplementationActive | SummaryState::Checkpointed)
    );
    let boundary = if evidence_class_record_uses_verification!(
        declared,
        implementation_phase,
        no_terminal_marker
    ) {
        cockpit_protocol::EvidenceClassStage::Verification
    } else {
        cockpit_protocol::EvidenceClassStage::Finish
    };
    crate::evidence_class_projection_state_at(root, contract, summary, false, boundary)
}

pub(super) struct OwnerReviewDestinations {
    root: std::path::PathBuf,
    decisions: cap_std::fs::Dir,
    active: cap_std::fs::Dir,
}

impl OwnerReviewDestinations {
    pub(super) fn open(root: &Path) -> Result<Self, ObserverError> {
        let pinned = crate::legacy_closeout_source::PinnedRoot::open(root)?;
        let ai = crate::open_cap_directory_nofollow_strict(
            &pinned.directory()?,
            ".ai",
            &root.join(".ai"),
        )?;
        let decisions = crate::open_cap_directory_nofollow_strict(
            &ai,
            "decisions",
            &root.join(".ai/decisions"),
        )?;
        let work_items = crate::open_cap_directory_nofollow_strict(
            &ai,
            "work-items",
            &root.join(".ai/work-items"),
        )?;
        let active = crate::open_cap_directory_nofollow_strict(
            &work_items,
            "active",
            &root.join(".ai/work-items/active"),
        )?;
        pinned.require_current()?;
        Ok(Self {
            root: root.into(),
            decisions,
            active,
        })
    }

    fn require_current(
        &self,
        lock: &crate::LifecycleLockGuard,
        work_item_id: &str,
    ) -> Result<(), ObserverError> {
        lock.require_subject(&self.root, work_item_id)?;
        let current = Self::open(&self.root)?;
        let identity =
            |directory| crate::legacy_closeout_source::directory_identity(&self.root, directory);
        if identity(&self.decisions)? != identity(&current.decisions)?
            || identity(&self.active)? != identity(&current.active)?
        {
            return Err(ObserverError::State {
                path: self.root.clone(),
                message: "local_owner_review_destination_identity_changed".into(),
            });
        }
        Ok(())
    }

    pub(super) fn read_receipt(
        &self,
        work_item_id: &str,
    ) -> Result<Option<Vec<u8>>, ObserverError> {
        let name = format!("{work_item_id}.preflight-review.json");
        let path = self.root.join(".ai/decisions").join(&name);
        match self.decisions.symlink_metadata(&name) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(ObserverError::Read { path, source }),
            Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
                Err(ObserverError::State {
                    path,
                    message: "local_owner_review_receipt_not_regular".into(),
                })
            }
            Ok(_) => crate::legacy_closeout_source::read_regular_cap_bounded(
                &self.decisions,
                &name,
                &path,
                128 * 1024,
            )
            .map(Some),
        }
    }

    pub(super) fn read_summary(&self, work_item_id: &str) -> Result<Vec<u8>, ObserverError> {
        let name = format!("{work_item_id}.summary.json");
        let path = self.root.join(".ai/work-items/active").join(&name);
        crate::legacy_closeout_source::read_regular_cap_bounded(
            &self.active,
            &name,
            &path,
            4 * 1024 * 1024,
        )
    }

    fn publish_receipt(
        &self,
        lock: &crate::LifecycleLockGuard,
        work_item_id: &str,
        value: &Value,
        check_custody: &dyn Fn() -> Result<(), ObserverError>,
    ) -> Result<(), ObserverError> {
        self.require_current(lock, work_item_id)?;
        let name = format!("{work_item_id}.preflight-review.json");
        let path = self.root.join(".ai/decisions").join(&name);
        let bytes = serde_json::to_vec_pretty(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
        check_custody()?;
        crate::evidence_store::write_cap_immutable_checked(
            &self.decisions,
            &name,
            &path,
            &bytes,
            || {
                self.require_current(lock, work_item_id)?;
                check_custody()
            },
        )?;
        check_custody()?;
        self.require_current(lock, work_item_id)
    }

    fn publish_summary(
        &self,
        lock: &crate::LifecycleLockGuard,
        work_item_id: &str,
        before: &[u8],
        bytes: &[u8],
        check_custody: &dyn Fn() -> Result<(), ObserverError>,
    ) -> Result<(), ObserverError> {
        let name = format!("{work_item_id}.summary.json");
        let path = self.root.join(".ai/work-items/active").join(&name);
        let temporary = format!(
            ".{name}.owner-review-{}-{}",
            std::process::id(),
            crate::NEXT_ATOMIC_WRITE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        self.require_current(lock, work_item_id)?;
        check_custody()?;
        crate::evidence_store::replace_cap_staged(
            &self.active,
            &name,
            &path,
            bytes,
            (&self.active, &temporary),
            |_| {
                let admission = self
                    .require_current(lock, work_item_id)
                    .and_then(|()| check_custody());
                let current = admission
                    .as_ref()
                    .ok()
                    .map(|()| self.read_summary(work_item_id));
                if managed_summary_write_preserves_prior!(
                    admission.is_ok(),
                    matches!(current, Some(Ok(ref prior)) if prior == before)
                ) {
                    return Ok(());
                }
                admission?;
                if let Some(result) = current {
                    result?;
                }
                Err(ObserverError::State {
                    path: path.clone(),
                    message: "local_owner_review_summary_changed".into(),
                })
            },
        )?;
        self.require_current(lock, work_item_id)
    }
}

pub(super) fn record_pinned_initial_owner_review(
    root: &Path,
    work_item_id: &str,
    value: &Value,
    runtime: &RuntimeContext,
    destinations: &OwnerReviewDestinations,
    lock: &crate::LifecycleLockGuard,
    check_custody: &dyn Fn() -> Result<(), ObserverError>,
) -> Result<Value, ObserverError> {
    destinations.require_current(lock, work_item_id)?;
    mixed_governance_publication::require_no_pending(lock, work_item_id)?;
    record_work_item_governance_controls_with_destinations(
        root,
        work_item_id,
        &serde_json::json!({"decisionEvidence":value}),
        Some(runtime),
        Some((destinations, lock, check_custody)),
        None,
    )
}

fn record_work_item_governance_controls_unlocked(
    root: &Path,
    work_item_id: &str,
    controls: &Value,
    runtime: Option<&RuntimeContext>,
    mixed: Option<mixed_governance_publication::Context<'_>>,
) -> Result<Value, ObserverError> {
    record_work_item_governance_controls_with_destinations(
        root,
        work_item_id,
        controls,
        runtime,
        None,
        mixed,
    )
}

type PinnedOwnerReviewWrite<'a> = (
    &'a OwnerReviewDestinations,
    &'a crate::LifecycleLockGuard,
    &'a dyn Fn() -> Result<(), ObserverError>,
);

fn record_work_item_governance_controls_with_destinations(
    root: &Path,
    work_item_id: &str,
    controls: &Value,
    runtime: Option<&RuntimeContext>,
    destinations: Option<PinnedOwnerReviewWrite<'_>>,
    mixed: Option<mixed_governance_publication::Context<'_>>,
) -> Result<Value, ObserverError> {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    if !regular_file(&summary_path) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "Work Item Summary must be a regular non-symlink file".into(),
        });
    }
    let original_summary = match destinations {
        Some((destinations, _, _)) => destinations.read_summary(work_item_id)?,
        None => fs::read(&summary_path).map_err(|source| ObserverError::Read {
            path: summary_path.clone(),
            source,
        })?,
    };
    let mut summary = serde_json::from_slice::<Value>(&original_summary).map_err(|error| {
        ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        }
    })?;
    let Some(object) = controls.as_object() else {
        return Err(ObserverError::State {
            path: summary_path,
            message: "governance controls input must be a JSON object".into(),
        });
    };
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "scenarioCoverage"
                | "acceptanceEvidence"
                | "evidenceClasses"
                | "intentAlignment"
                | "finalDimensions"
                | "decisionEvidence"
        ) {
            return Err(ObserverError::State {
                path: summary_path,
                message: format!("unsupported governance projection field {key}"),
            });
        }
    }
    if !summary.is_object() {
        return Err(ObserverError::State {
            path: summary_path,
            message: "Work Item Summary must be a JSON object".into(),
        });
    }
    let decision_evidence = if let Some(value) = object.get("decisionEvidence") {
        Some(validate_preflight_decision_evidence(
            root,
            work_item_id,
            value,
        )?)
    } else {
        None
    };
    for key in [
        "scenarioCoverage",
        "acceptanceEvidence",
        "evidenceClasses",
        "intentAlignment",
        "finalDimensions",
    ] {
        if let Some(value) = object.get(key) {
            let summary_object = summary
                .as_object_mut()
                .expect("Work Item Summary was validated as an object");
            if value.is_null() {
                summary_object.remove(key);
            } else {
                summary_object.insert(key.into(), value.clone());
            }
        }
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut knowledge_scope_candidate = None;
    if regular_file(&contract_path) {
        let contract_value: Value =
            serde_json::from_slice(&fs::read(&contract_path).map_err(|source| {
                ObserverError::Read {
                    path: contract_path.clone(),
                    source,
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: contract_path.clone(),
                message: format!("invalid Contract: {error}"),
            })?;
        let contract = crate::read_contract(&contract_path)?;
        let mut errors = Vec::new();
        if object.contains_key("evidenceClasses") {
            let state = evidence_class_recording_state(root, &contract, &summary)?;
            if !evidence_class_record_allows!(state, EvidenceState::Complete) {
                return Err(ObserverError::State {
                    path: summary_path.clone(),
                    message: format!("evidence class projection is not complete: {state:?}"),
                });
            }
        }
        if object.contains_key("scenarioCoverage") {
            let planned_scenarios_are_ready =
                scenario_coverage_preflight_unknowns(&contract_value).is_empty();
            errors.extend(
                validate_scenario_coverage_values(&contract_value, &summary)
                    .2
                    .into_iter()
                    .filter(|finding| {
                        scenario_coverage_record_blocks!(
                            finding.severity == "error",
                            planned_scenarios_are_ready,
                            finding.code == "required_scenario_unverified"
                        )
                    })
                    .map(|finding| finding.code),
            );
        }
        if object.contains_key("acceptanceEvidence") {
            errors.extend(
                validate_acceptance_evidence_values(&contract, &summary)
                    .2
                    .into_iter()
                    .filter(|finding| finding.severity == "error")
                    .map(|finding| finding.code),
            );
        }
        if object.contains_key("intentAlignment") {
            errors.extend(
                validate_intent_alignment_values(&contract, &summary)
                    .2
                    .into_iter()
                    .filter(|finding| finding.severity == "error")
                    .map(|finding| finding.code),
            );
        }
        if object.contains_key("finalDimensions") {
            let final_report = summary.get("finalDimensions").map(|value| {
                validate_final_dimensions_value_with_runtime(
                    value,
                    Some(&repository_id(root).to_string()),
                    Some(&contract.work_item_id),
                    runtime,
                )
            });
            if let Some(report) = final_report {
                errors.extend(
                    report
                        .findings
                        .into_iter()
                        .filter(|finding| finding.severity == "error")
                        .map(|finding| finding.code),
                );
            }
        }
        if !errors.is_empty() {
            return Err(ObserverError::State {
                path: contract_path,
                message: format!("governance controls are invalid: {}", errors.join(", ")),
            });
        }
        if decision_evidence.is_some()
            && super::execution_checklist::knowledge_scope_projection_needed(
                &summary,
                &contract_value,
            )
        {
            knowledge_scope_candidate = Some(contract_value);
        }
    }
    let apply_knowledge = |summary: &mut Value, evidence: &PreflightDecisionEvidence| {
        if let Some(scope_contract) = knowledge_scope_candidate.as_ref()
            && matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
            && super::lifecycle::current_preflight_supports_knowledge_advice(
                root,
                &contract_path,
                summary,
                evidence,
                runtime,
            )
        {
            let recommendation = super::execution_checklist::admit_knowledge_scope_recommendation(
                root,
                work_item_id,
                summary,
                &evidence.contract_digest,
            );
            super::execution_checklist::record_admitted_knowledge_scope_baseline(
                summary,
                scope_contract,
            );
            recommendation
        } else {
            None
        }
    };
    let mut knowledge_scope = None;
    if let Some(evidence) = decision_evidence {
        let value = serde_json::to_value(&evidence).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
        summary
            .as_object_mut()
            .expect("Work Item Summary was validated as an object")
            .insert("decisionEvidence".into(), value.clone());
        if let Some(mixed) = mixed {
            let notice = apply_knowledge(&mut summary, &evidence);
            let mut written = mixed_governance_publication::publish(
                root,
                work_item_id,
                controls,
                &evidence,
                &value,
                mixed_governance_publication::SummaryUpdate {
                    original: &original_summary,
                    proposed: summary,
                },
                mixed,
            )?;
            if let Some(notice) = notice {
                written["knowledgeRecommendation"] = notice;
            }
            return Ok(written);
        }
        if let Some((destinations, lock, check_custody)) = destinations {
            destinations.publish_receipt(lock, work_item_id, &value, check_custody)?;
        } else {
            let decisions_dir = root.join(".ai/decisions");
            let canonical_path =
                decisions_dir.join(format!("{work_item_id}.preflight-review.json"));
            let existing_same =
                fs::symlink_metadata(&canonical_path)
                    .ok()
                    .is_some_and(|metadata| {
                        !metadata.file_type().is_symlink()
                            && fs::read(&canonical_path)
                                .ok()
                                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                                .is_some_and(|stored| stored == value)
                    });
            let decision_path = if existing_same {
                None
            } else if let Ok(metadata) = fs::symlink_metadata(&canonical_path) {
                if metadata.file_type().is_symlink() {
                    return Err(ObserverError::State {
                        path: canonical_path.clone(),
                        message: "preflight decision evidence destination is a symlink".into(),
                    });
                }
                let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
                    ObserverError::State {
                        path: canonical_path.clone(),
                        message: error.to_string(),
                    }
                })?;
                let digest = digest.to_string();
                Some(decisions_dir.join(format!(
                    "{work_item_id}.preflight-review.{}.json",
                    digest.strip_prefix("sha256:").unwrap_or(&digest)
                )))
            } else {
                Some(canonical_path)
            };
            if let Some(decision_path) = decision_path {
                if fs::symlink_metadata(&decision_path).is_ok() {
                    return Err(ObserverError::State {
                    path: decision_path,
                    message: "preflight decision evidence receipt already exists; provide a fresh receipt value".into(),
                });
                }
                crate::atomic_json(&decision_path, &value)?;
            }
        }
        knowledge_scope = apply_knowledge(&mut summary, &evidence);
    }
    summary
        .as_object_mut()
        .expect("Work Item Summary was validated as an object")
        .insert("updatedAt".into(), chrono::Utc::now().to_rfc3339().into());
    let bytes = serde_json::to_vec_pretty(&summary).map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: error.to_string(),
    })?;
    if let Some((destinations, lock, check_custody)) = destinations {
        destinations.publish_summary(
            lock,
            work_item_id,
            &original_summary,
            &bytes,
            check_custody,
        )?;
    } else {
        let temporary = summary_path.with_extension(format!("json.tmp-{}", std::process::id()));
        fs::write(&temporary, bytes).map_err(|source| ObserverError::Read {
            path: temporary.clone(),
            source,
        })?;
        fs::rename(&temporary, &summary_path).map_err(|source| ObserverError::Read {
            path: summary_path.clone(),
            source,
        })?;
    }
    if let Some(notice) = knowledge_scope {
        summary["knowledgeRecommendation"] = notice;
    }
    Ok(summary)
}

pub(crate) use crate::authorization_rules::PreflightDecisionEvidenceState;

pub(crate) fn preflight_decision_evidence_state(
    root: &Path,
    work_item_id: &str,
    contract_digest: &Digest,
) -> PreflightDecisionEvidenceState {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let decisions_dir = root.join(".ai/decisions");
    let canonical_path = decisions_dir.join(format!("{work_item_id}.preflight-review.json"));
    if fs::symlink_metadata(&canonical_path).is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        return PreflightDecisionEvidenceState::Invalid;
    }
    if !regular_file(&summary_path) {
        return PreflightDecisionEvidenceState::Invalid;
    }
    let Some(summary) = fs::read(&summary_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    else {
        return PreflightDecisionEvidenceState::Invalid;
    };
    let Some(value) = summary.get("decisionEvidence").cloned() else {
        return if decision_receipt_exists(&decisions_dir, work_item_id) {
            PreflightDecisionEvidenceState::Invalid
        } else {
            PreflightDecisionEvidenceState::Missing
        };
    };
    let Ok(evidence) = serde_json::from_value::<PreflightDecisionEvidence>(value.clone()) else {
        return PreflightDecisionEvidenceState::Invalid;
    };
    let valid = evidence.schema_version == 1
        && evidence.decision_id == "contract-preflight-review"
        && evidence.decision == "confirm_review"
        && evidence.work_item_id == work_item_id
        && evidence.repository_id == repository_id(root).to_string()
        && evidence.contract_digest == *contract_digest
        && chrono::DateTime::parse_from_rfc3339(&evidence.recorded_at).is_ok()
        && !evidence.recorded_by.trim().is_empty()
        && !evidence.reason.trim().is_empty();
    if !valid {
        return PreflightDecisionEvidenceState::Invalid;
    }
    let receipt_digests = matching_decision_receipt_digests(&decisions_dir, work_item_id, &value);
    if receipt_digests.is_empty() {
        return PreflightDecisionEvidenceState::Invalid;
    }
    crate::authorization_rules::classify_preflight_correction!(
        super::review_ledger::preflight_receipt_corrected(root, work_item_id, &receipt_digests)
    )
}

fn matching_decision_receipt_digests(
    decisions_dir: &Path,
    work_item_id: &str,
    expected: &Value,
) -> Vec<Digest> {
    let prefix = format!("{work_item_id}.preflight-review");
    let Ok(entries) = fs::read_dir(decisions_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if !name.starts_with(&prefix) || !name.ends_with(".json") || !regular_file(&path) {
                return None;
            }
            let bytes = fs::read(&path).ok()?;
            let stored = serde_json::from_slice::<Value>(&bytes).ok()?;
            (stored == *expected).then(|| Digest::sha256_bytes(&bytes))
        })
        .collect()
}

fn decision_receipt_exists(decisions_dir: &Path, work_item_id: &str) -> bool {
    let prefix = format!("{work_item_id}.preflight-review");
    fs::read_dir(decisions_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".json"))
        })
}

fn validate_preflight_decision_evidence(
    root: &Path,
    work_item_id: &str,
    value: &Value,
) -> Result<PreflightDecisionEvidence, ObserverError> {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let evidence: PreflightDecisionEvidence =
        serde_json::from_value(value.clone()).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("invalid preflight decision evidence: {error}"),
        })?;
    if evidence.schema_version != 1 {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "unsupported preflight decision evidence schemaVersion".into(),
        });
    }
    if evidence.decision_id != "contract-preflight-review" || evidence.decision != "confirm_review"
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "preflight decision evidence must select confirm_review".into(),
        });
    }
    if evidence.work_item_id != work_item_id {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "preflight decision evidence Work Item identity mismatch".into(),
        });
    }
    let expected_repository_id = repository_id(root).to_string();
    if evidence.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "preflight decision evidence repository identity mismatch".into(),
        });
    }
    let expected_contract_digest = crate::contract_digest(&contract_path)?;
    if !review_digest_matches!(evidence.contract_digest, expected_contract_digest) {
        return Err(ObserverError::State {
            path: contract_path,
            message: "preflight decision evidence Contract digest mismatch".into(),
        });
    }
    let summary: Value =
        serde_json::from_slice(
            &fs::read(&summary_path).map_err(|source| ObserverError::Read {
                path: summary_path.clone(),
                source,
            })?,
        )
        .map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    match preflight_record_binding!(
        matches!(
            summary["preflightState"].as_str(),
            Some("green" | "yellow" | "red")
        ),
        review_digest_matches!(
            summary["preflightContractDigest"].as_str(),
            Some(expected_contract_digest.to_string().as_str())
        )
    ) {
        RecordedPreflightBinding::Current => {}
        RecordedPreflightBinding::MissingRecordedResult => {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "preflight decision evidence requires a recorded green, yellow, or red preflight result".into(),
            });
        }
        RecordedPreflightBinding::StaleContract => {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "preflight decision evidence requires a preflight result for the current Contract".into(),
            });
        }
    }
    let expected_preflight = summary
        .get("preflightDecisionDigest")
        .and_then(Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "preflight decision must be recorded before decision evidence".into(),
        })?
        .parse::<Digest>()
        .map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("invalid recorded preflight decision digest: {error}"),
        })?;
    if !review_digest_matches!(evidence.preflight_decision_digest, expected_preflight) {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "preflight decision evidence digest mismatch".into(),
        });
    }
    let expected_snapshot = summary
        .get("preflightRepositorySnapshotDigest")
        .and_then(Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "preflight snapshot digest is missing".into(),
        })?
        .parse::<Digest>()
        .map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("invalid recorded preflight snapshot digest: {error}"),
        })?;
    if !review_digest_matches!(evidence.repository_snapshot_digest, expected_snapshot) {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "preflight decision evidence snapshot digest mismatch".into(),
        });
    }
    if evidence.recorded_by.trim().is_empty()
        || evidence.reason.trim().is_empty()
        || chrono::DateTime::parse_from_rfc3339(&evidence.recorded_at).is_err()
    {
        return Err(ObserverError::State {
            path: summary_path,
            message:
                "preflight decision evidence requires a valid RFC3339 timestamp, actor, and reason"
                    .into(),
        });
    }
    Ok(evidence)
}

pub fn validate_contract_summary_controls(
    contract: &Contract,
    contract_value: &Value,
    summary: &Value,
) -> GovernanceControlsReport {
    validate_contract_summary_controls_internal(contract, contract_value, summary, None)
}

pub fn validate_contract_summary_controls_with_runtime(
    contract: &Contract,
    contract_value: &Value,
    summary: &Value,
    runtime: &RuntimeContext,
) -> GovernanceControlsReport {
    validate_contract_summary_controls_internal(contract, contract_value, summary, Some(runtime))
}

pub fn validate_agent_risk_controls(
    contract: &Contract,
    summary: &Value,
) -> (String, Vec<String>, Vec<GovernanceFinding>) {
    let mut unknowns = Vec::new();
    let mut findings = Vec::new();
    let mode = contract.mode.as_deref().unwrap_or_default();
    let execution_status = contract
        .execution_decision
        .as_ref()
        .map(|decision| decision.status.as_str())
        .unwrap_or("continue");
    let allowed_non_coding = ["defer", "needs_human_decision", "block"];
    if !matches!(
        execution_status,
        "continue" | "defer" | "needs_human_decision" | "block"
    ) {
        findings.push(finding(
            "execution_decision_invalid",
            "executionDecision.status is not a supported legal path",
            "error",
        ));
    }
    if mode == "code" {
        if !contract.unknowns.is_empty() {
            findings.push(finding(
                "agent_unknowns_in_code_mode",
                "code mode cannot continue with declared unknowns",
                "error",
            ));
        }
        if contract.not_codable == Some(true) {
            findings.push(finding(
                "agent_not_codable_in_code_mode",
                "code mode cannot continue when notCodable is true",
                "error",
            ));
        }
        if execution_status != "continue" && !allowed_non_coding.contains(&execution_status) {
            findings.push(finding(
                "execution_decision_invalid",
                "code mode has no legal execution decision",
                "error",
            ));
        }
    } else if !allowed_non_coding.contains(&execution_status) && execution_status != "continue" {
        findings.push(finding(
            "execution_decision_invalid",
            "non-code Work Item has no legal execution decision",
            "error",
        ));
    }
    if let Some(capability) = contract.agent_capability.as_ref() {
        if execution_status == "continue" && capability.needs_human_decision {
            findings.push(finding(
                "agent_human_decision_conflict",
                "executionDecision=continue conflicts with agentCapability.needsHumanDecision",
                "error",
            ));
        }
        if mode == "code" && !capability.can_implement {
            findings.push(finding(
                "agent_cannot_implement",
                "code mode requires agentCapability.canImplement",
                "error",
            ));
        }
    }
    if let Some(assessment) = contract.risk_assessment.as_ref()
        && !matches!(
            assessment.level.as_str(),
            "low" | "normal" | "high" | "critical"
        )
    {
        findings.push(finding(
            "risk_assessment_invalid",
            "riskAssessment.level must be low, normal, high, or critical",
            "error",
        ));
    }
    let required = required_verification_checks(contract);
    let verification = summary
        .get("verification")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(marker) = summary.get("verificationInvalidatedByContractAmendment") {
        match marker
            .get("invalidatedRequiredChecks")
            .and_then(Value::as_array)
        {
            Some(checks) if checks.is_empty() => {
            }
            Some(_) => findings.push(finding(
                "required_verification_invalidated",
                "Contract amendment invalidated prior verification; fresh required checks are required",
                "error",
            )),
            None => findings.push(finding(
                "required_verification_invalidation_malformed",
                "Contract amendment invalidation marker must contain an array invalidatedRequiredChecks field",
                "error",
            )),
        }
    }
    for check in required {
        let matches = verification
            .iter()
            .filter(|item| item.get("check").and_then(Value::as_str) == Some(check.as_str()))
            .collect::<Vec<_>>();
        if matches.is_empty() {
            unknowns.push(format!("required_verification_missing:{check}"));
            findings.push(finding(
                "required_verification_missing",
                format!("required verification gate {check} is missing from Summary"),
                "error",
            ));
        } else if matches.len() > 1 {
            findings.push(finding(
                "required_verification_duplicate",
                format!("required verification gate {check} appears more than once"),
                "error",
            ));
        } else if matches[0].get("result").and_then(Value::as_str) != Some("passed") {
            findings.push(finding(
                "required_verification_failed",
                format!("required verification gate {check} did not pass"),
                "error",
            ));
        }
    }
    let state = if findings.iter().any(|item| item.severity == "error") {
        "blocked"
    } else if unknowns.is_empty() {
        "verified"
    } else {
        "unknown"
    };
    (state.into(), unknowns, findings)
}

fn validate_contract_summary_controls_internal(
    contract: &Contract,
    contract_value: &Value,
    summary: &Value,
    runtime: Option<&RuntimeContext>,
) -> GovernanceControlsReport {
    let (scenario_state, mut unknowns, mut findings) =
        validate_scenario_coverage_values(contract_value, summary);
    let (acceptance_state, acceptance_unknowns, acceptance_findings) =
        validate_acceptance_evidence_values(contract, summary);
    unknowns.extend(acceptance_unknowns);
    findings.extend(acceptance_findings);
    let (evidence_classes, evidence_class_unknowns, evidence_class_findings) =
        if crate::custom_required_evidence_classes(contract).is_empty() {
            ("not_applicable".into(), Vec::new(), Vec::new())
        } else {
            (
                "unknown".into(),
                vec!["evidence_classes_repository_context_required".into()],
                vec![finding(
                    "evidence_classes_repository_context_required",
                    "custom evidence classes require repository-bound validation",
                    "warning",
                )],
            )
        };
    unknowns.extend(evidence_class_unknowns);
    findings.extend(evidence_class_findings);
    let (intent_state, intent_unknowns, intent_findings) =
        validate_intent_alignment_values(contract, summary);
    unknowns.extend(intent_unknowns);
    findings.extend(intent_findings);
    let (_agent_risk_state, agent_unknowns, agent_findings) =
        validate_agent_risk_controls(contract, summary);
    unknowns.extend(agent_unknowns);
    findings.extend(agent_findings);
    let (final_state, final_unknowns, final_findings) = summary
        .get("finalDimensions")
        .map(|value| {
            let report = validate_final_dimensions_value_with_runtime(
                value,
                None,
                Some(&contract.work_item_id),
                runtime,
            );
            (report.state, report.unknowns, report.findings)
        })
        .unwrap_or_else(|| ("not_applicable".into(), Vec::new(), Vec::new()));
    unknowns.extend(final_unknowns);
    findings.extend(final_findings);
    GovernanceControlsReport {
        state: if findings.iter().any(|item| item.severity == "error") {
            "blocked".into()
        } else if unknowns.is_empty() {
            "verified".into()
        } else {
            "unknown".into()
        },
        scenario_coverage: scenario_state,
        acceptance_evidence: acceptance_state,
        evidence_classes,
        intent_alignment: intent_state,
        final_dimensions: final_state,
        unknowns,
        findings,
    }
}
