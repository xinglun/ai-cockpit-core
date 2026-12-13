use super::ObserverError;
use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
use cockpit_core::Digest;
use cockpit_protocol::{
    ACTIVATION_CONTINUITY_CAPABILITY, ACTIVATION_RECOVERY_ASSURANCE,
    ACTIVATION_RECOVERY_DECISION_ID, ACTIVATION_RECOVERY_REQUIRED_RESPONSE,
    ActivationFieldDifference, ActivationOwnerBinding, ActivationRecoveryDecision,
    ActivationRecoveryHumanResponseSource, ActivationRecoveryRecord, ActivationRecoveryRecordInput,
    ActivationRecoveryRequest, ActivationTransitionRecord, Contract, ContractAmendmentChange,
    ContractAmendmentError, ContractAmendmentFieldClass, ContractAmendmentOperation,
    ContractAmendmentRequest, ContractAmendmentValueChange, ContractSource, RuntimeContext,
    VerificationDeclaration, apply_contract_amendment, apply_contract_amendment_with_trace,
    contract_amendment_field_class, digest_json,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractAmendmentChangedValue {
    pub path: String,
    pub operation: ContractAmendmentOperation,
    #[serde(
        default,
        deserialize_with = "deserialize_present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub old_value: Option<Value>,
    #[serde(
        default,
        deserialize_with = "deserialize_present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub new_value: Option<Value>,
}

fn deserialize_present_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedDevelopmentReview {
    owner_contract: Value,
    owner_review: cockpit_protocol::PreflightDecisionEvidence,
    owner_receipt_path: String,
    owner_receipt_digest: Digest,
    policy_digest: Digest,
    repository_policy: Option<cockpit_protocol::GovernancePolicyDocument>,
    authority: cockpit_protocol::AuthorityEvidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractAmendmentReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub sequence: u64,
    pub change_id: String,
    pub request_digest: Digest,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_input_digest: Option<Digest>,
    pub changed_values: Vec<ContractAmendmentChangedValue>,
    pub previous_contract_digest: Digest,
    pub new_contract_digest: Digest,
    pub repository_snapshot_digest: Digest,
    pub environment_observation_digest: Digest,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    #[serde(default)]
    pub verification_started: bool,
    #[serde(default)]
    pub checkpointed: bool,
    pub invalidated_required_checks: Vec<String>,
    pub invalidated_evidence: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegated_review: Option<DelegatedDevelopmentReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_review_profile_transition: Option<Value>,
    pub policy_review_required: bool,
    pub policy_review_requirements: Vec<String>,
    pub previous_journal_digest: Digest,
    pub journal_digest: Digest,
    pub recorded_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreparedAmendment {
    schema_version: u32,
    repository_id: String,
    work_item_id: String,
    sequence: u64,
    request: ContractAmendmentRequest,
    request_digest: Digest,
    previous_contract: Value,
    previous_contract_digest: Digest,
    new_contract: Value,
    new_contract_digest: Digest,
    previous_summary_digest: Digest,
    repository_snapshot_digest: Digest,
    environment_observation_digest: Digest,
    runtime: RuntimeContext,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verification_started: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpointed: Option<bool>,
    previous_journal_digest: Digest,
    policy_review_requirements: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delegated_review: Option<DelegatedDevelopmentReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    material_review_profile_transition: Option<Value>,
    legacy_input_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_transition_owner_review: Option<ResourceTransitionOwnerReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_transition_checkpoint_baseline: Option<ResourceTransitionCheckpointBaseline>,
    prepared_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResourceTransitionOwnerReview {
    owner: cockpit_protocol::PreflightDecisionEvidence,
    path: String,
    digest: Digest,
    transaction_owner: ActivationOwnerBinding,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResourceTransitionCheckpointBaseline {
    summary: Value,
    transaction_owner: ActivationOwnerBinding,
}

struct AmendmentPreparation<'a> {
    work_item_id: &'a str,
    request: &'a ContractAmendmentRequest,
    runtime: &'a RuntimeContext,
    previous_contract: Value,
    new_contract: Value,
    previous_summary: &'a Value,
    previous_journal_digest: Digest,
    sequence: u64,
    legacy_input_digest: Option<Digest>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreparedRecord {
    prepared: PreparedAmendment,
    prepared_digest: Digest,
}

pub(crate) struct ValidatedAmendmentPredecessor {
    contract: Contract,
    digest: Digest,
}

impl ValidatedAmendmentPredecessor {
    pub(crate) fn contract(&self) -> &Contract {
        &self.contract
    }

    pub(crate) fn digest(&self) -> &Digest {
        &self.digest
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommittedRecord {
    sequence: u64,
    prepared_digest: Digest,
    receipt: ContractAmendmentReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PreparedActivationTransition {
    record: ActivationTransitionRecord,
    record_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContinuityCommit {
    schema_version: u32,
    prepared_digest: Digest,
    recorded_at: String,
}

mod activation_publication_rule;
mod source_binding_rule;

use source_binding_rule::{amendment_request_matches, exact_amendment_source};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivationPublication {
    Mirror,
    Contract,
    Summary,
    Marker,
}

fn next_activation_publication(
    mirror_present: bool,
    contract: ActivationSide,
    summary: ActivationSide,
) -> Option<ActivationPublication> {
    activation_publication_rule::next_activation_publication_step!(
        mirror_present,
        contract,
        summary
    )
}

fn activation_directory(root: &Path, id: &str) -> PathBuf {
    root.join(".ai/evidence")
        .join(format!("{id}.activation-transition"))
}

const ZERO_JOURNAL_DIGEST_SEED: &[u8] = b"cockpit-contract-amendment-journal-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AmendmentFailpoint {
    Prepared,
    ContractReplaced,
    SummaryProjected,
    CommitMarked,
}

#[cfg(test)]
thread_local! {
    static AMENDMENT_FAILPOINT: std::cell::Cell<Option<AmendmentFailpoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn set_amendment_failpoint(point: AmendmentFailpoint) {
    AMENDMENT_FAILPOINT.with(|value| value.set(Some(point)));
}

fn maybe_fail(point: AmendmentFailpoint) -> Result<(), ObserverError> {
    #[cfg(test)]
    if AMENDMENT_FAILPOINT.with(|value| value.get()) == Some(point) {
        AMENDMENT_FAILPOINT.with(|value| value.set(None));
        return Err(ObserverError::State {
            path: PathBuf::from("contract-amendment-test-failpoint"),
            message: format!("injected interruption at {point:?}"),
        });
    }
    #[cfg(not(test))]
    let _ = point;
    Ok(())
}

const TYPED_REQUEST_FIELDS: [&str; 5] = [
    "schemaVersion",
    "changeId",
    "expectedContractDigest",
    "reason",
    "changes",
];

pub(crate) fn typed_request_from_value(
    input: &Value,
) -> Result<Option<ContractAmendmentRequest>, serde_json::Error> {
    let is_typed = input.as_object().is_some_and(|object| {
        TYPED_REQUEST_FIELDS
            .iter()
            .any(|field| object.contains_key(*field))
    });
    if is_typed {
        serde_json::from_value(input.clone()).map(Some)
    } else {
        Ok(None)
    }
}

pub(crate) fn legacy_request_from_value(
    current: &Value,
    input: &Value,
    reason: &str,
) -> Result<ContractAmendmentRequest, String> {
    let object = input
        .as_object()
        .ok_or_else(|| "legacy amendment input must be a JSON object".to_string())?;
    let legacy_fields = [
        "scopeAppend",
        "outOfScopeAppend",
        "sourcesAppend",
        "verificationAppend",
        "acceptanceAppend",
        "requiredEvidenceClassesAppend",
        "scenarioCoverageAppend",
        "scenarioCoveragePlanAppend",
    ];
    if let Some(field) = object
        .keys()
        .find(|field| !legacy_fields.contains(&field.as_str()))
    {
        return Err(format!("unsupported Contract amendment field {field}"));
    }
    let normalized_contract: Contract = serde_json::from_value(current.clone())
        .map_err(|error| format!("current Contract is invalid: {error}"))?;
    let mut normalized = serde_json::to_value(normalized_contract)
        .map_err(|error| format!("current Contract cannot be serialized: {error}"))?;
    let expected_contract_digest =
        digest_json(current).map_err(|error| format!("current Contract digest failed: {error}"))?;
    let mut changes = Vec::new();
    let mut seen = BTreeMap::<String, Vec<Value>>::new();

    for (field, target) in [
        ("scopeAppend", "scope"),
        ("outOfScopeAppend", "outOfScope"),
        ("acceptanceAppend", "acceptanceCriteria"),
        ("requiredEvidenceClassesAppend", "requiredEvidenceClasses"),
    ] {
        let Some(values) = object.get(field) else {
            continue;
        };
        let values = values
            .as_array()
            .ok_or_else(|| format!("{field} must be an array"))?;
        let existing = normalized[target]
            .as_array()
            .ok_or_else(|| format!("Contract field {target} is not an array"))?;
        let seen_values = seen
            .entry(target.into())
            .or_insert_with(|| existing.clone());
        for value in values {
            if value.as_str().is_none_or(|value| value.trim().is_empty()) {
                return Err(format!("{field} entries must be non-empty strings"));
            }
            if !seen_values.contains(value) {
                seen_values.push(value.clone());
                changes.push(ContractAmendmentChange {
                    path: format!("/{target}"),
                    operation: ContractAmendmentOperation::Add,
                    value: Some(value.clone()),
                });
            }
        }
    }

    for (field, target) in [
        ("sourcesAppend", "sources"),
        ("verificationAppend", "verification"),
    ] {
        let Some(values) = object.get(field) else {
            continue;
        };
        let values = values
            .as_array()
            .ok_or_else(|| format!("{field} must be an array"))?;
        let existing = normalized[target]
            .as_array()
            .ok_or_else(|| format!("Contract field {target} is not an array"))?;
        let seen_values = seen
            .entry(target.into())
            .or_insert_with(|| existing.clone());
        for value in values {
            let valid_non_empty = match field {
                "sourcesAppend" => {
                    serde_json::from_value::<ContractSource>(value.clone()).map(|source| {
                        match source {
                            ContractSource::Legacy(source) => !source.trim().is_empty(),
                            ContractSource::Structured(source) => {
                                !source.path.trim().is_empty() && !source.reason.trim().is_empty()
                            }
                        }
                    })
                }
                "verificationAppend" => serde_json::from_value::<VerificationDeclaration>(
                    value.clone(),
                )
                .map(|declaration| match declaration {
                    VerificationDeclaration::Legacy(command) => !command.trim().is_empty(),
                    VerificationDeclaration::Check(check) => !check.check.trim().is_empty(),
                }),
                _ => unreachable!(),
            }
            .map_err(|error| format!("{field} contains an invalid declaration: {error}"))?;
            if !valid_non_empty {
                return Err(format!("{field} entries must not be empty"));
            }
            if !seen_values.contains(value) {
                seen_values.push(value.clone());
                changes.push(ContractAmendmentChange {
                    path: format!("/{target}"),
                    operation: ContractAmendmentOperation::Add,
                    value: Some(value.clone()),
                });
            }
        }
    }

    if let Some(values) = object.get("scenarioCoverageAppend") {
        let values = values
            .as_array()
            .ok_or_else(|| "scenarioCoverageAppend must be an array".to_string())?;
        let mut coverage = normalized
            .get("scenarioCoverage")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut names = coverage
            .iter()
            .filter_map(|entry| {
                entry
                    .get("scenario")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>();
        for value in values {
            let name = value
                .get("scenario")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .ok_or_else(|| {
                    "scenarioCoverageAppend entries must contain a non-empty scenario string"
                        .to_string()
                })?;
            if names.iter().any(|existing| existing == name) {
                return Err(format!(
                    "scenarioCoverageAppend contains duplicate scenario {name:?}"
                ));
            }
            names.push(name.into());
            changes.push(ContractAmendmentChange {
                path: "/scenarioCoverage".into(),
                operation: ContractAmendmentOperation::Add,
                value: Some(value.clone()),
            });
            coverage.push(value.clone());
        }
        normalized["scenarioCoverage"] = json!(coverage);
    }

    if let Some(values) = object.get("scenarioCoveragePlanAppend") {
        let values = values
            .as_array()
            .ok_or_else(|| "scenarioCoveragePlanAppend must be an array".to_string())?;
        let mut coverage = normalized
            .get("scenarioCoverage")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| {
                "scenarioCoveragePlanAppend requires an existing scenarioCoverage array".to_string()
            })?;
        let mut changed_names = Vec::new();
        for value in values {
            let name = value
                .get("scenario")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    "scenarioCoveragePlanAppend entries must contain a scenario string".to_string()
                })?;
            let plan = value
                .get("verificationPlan")
                .and_then(Value::as_str)
                .filter(|plan| !plan.trim().is_empty())
                .ok_or_else(|| {
                    "scenarioCoveragePlanAppend verificationPlan must be non-empty".to_string()
                })?;
            let (index, existing) = coverage
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.get("scenario").and_then(Value::as_str) == Some(name))
                .ok_or_else(|| {
                    format!("scenarioCoveragePlanAppend names no existing scenario {name:?}")
                })?;
            if existing
                .get("verificationPlan")
                .and_then(Value::as_str)
                .is_some()
                || changed_names.iter().any(|changed| changed == name)
            {
                return Err(format!(
                    "scenarioCoveragePlanAppend cannot replace an existing verificationPlan for {name:?}"
                ));
            }
            changes.push(ContractAmendmentChange {
                path: format!("/scenarioCoverage/{index}/verificationPlan"),
                operation: ContractAmendmentOperation::Set,
                value: Some(json!(plan)),
            });
            coverage[index]["verificationPlan"] = json!(plan);
            changed_names.push(name.to_string());
        }
    }

    let request_seed = json!({
        "input": input,
        "reason": reason
    });
    let change_digest = digest_json(&request_seed)
        .map_err(|error| format!("legacy change identity failed: {error}"))?;
    let change_id = format!("legacy-{}", &change_digest.as_str()[7..]);
    Ok(ContractAmendmentRequest {
        development_review: None,
        schema_version: 1,
        change_id,
        expected_contract_digest,
        reason: reason.into(),
        changes,
    })
}

pub(crate) fn apply_typed_amendment(
    current: &Value,
    request: &ContractAmendmentRequest,
) -> Result<Value, Vec<ContractAmendmentError>> {
    let current_digest = digest_json(current).map_err(|source| {
        vec![ContractAmendmentError {
            code: "contract_digest_failed".into(),
            path: String::new(),
            message: source.to_string(),
        }]
    })?;
    if !exact_amendment_source!(current_digest, request.expected_contract_digest) {
        return Err(vec![ContractAmendmentError {
            code: "contract_digest_conflict".into(),
            path: "/expectedContractDigest".into(),
            message: format!(
                "expected {}, current Contract digest is {}",
                request.expected_contract_digest, current_digest
            ),
        }]);
    }
    let contract: Contract = serde_json::from_value(current.clone()).map_err(|source| {
        vec![ContractAmendmentError {
            code: "contract_schema_invalid".into(),
            path: String::new(),
            message: source.to_string(),
        }]
    })?;
    let amended = apply_contract_amendment(&contract, request)?;
    serde_json::to_value(amended).map_err(|source| {
        vec![ContractAmendmentError {
            code: "contract_serialize_failed".into(),
            path: String::new(),
            message: source.to_string(),
        }]
    })
}

fn apply_runtime_capability_requirements(
    amended: Value,
) -> Result<Value, Vec<ContractAmendmentError>> {
    let mut amended: Contract = serde_json::from_value(amended).map_err(|source| {
        vec![ContractAmendmentError {
            code: "contract_schema_invalid".into(),
            path: String::new(),
            message: source.to_string(),
        }]
    })?;
    amended.required_runtime_capabilities.extend([
        "work-item-contract-amendment".to_owned(),
        "work-item-environment-drift".to_owned(),
    ]);
    amended.required_runtime_capabilities.sort();
    amended.required_runtime_capabilities.dedup();
    amended.validate().map_err(|errors| {
        vec![ContractAmendmentError {
            code: "contract_invariant_failed".into(),
            path: "/requiredRuntimeCapabilities".into(),
            message: errors.join("; "),
        }]
    })?;
    serde_json::to_value(amended).map_err(|source| {
        vec![ContractAmendmentError {
            code: "contract_serialize_failed".into(),
            path: String::new(),
            message: source.to_string(),
        }]
    })
}

pub(crate) fn amendment_error_message(errors: &[ContractAmendmentError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

fn amendment_directory(root: &Path, work_item_id: &str) -> PathBuf {
    root.join(".ai/evidence")
        .join(format!("{work_item_id}.contract-amendments"))
}

fn amendment_record_path(root: &Path, work_item_id: &str, sequence: u64, suffix: &str) -> PathBuf {
    amendment_directory(root, work_item_id).join(format!("{sequence:08}.{suffix}.json"))
}

fn state_error(path: impl Into<PathBuf>, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn record_digest<T: Serialize>(value: &T, path: &Path) -> Result<Digest, ObserverError> {
    digest_json(value).map_err(|error| state_error(path, error.to_string()))
}

fn read_typed_record<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ObserverError> {
    let value = super::read_json(path)?;
    serde_json::from_value(value).map_err(|error| state_error(path, error.to_string()))
}

fn write_immutable_record<T: Serialize>(path: &Path, value: &T) -> Result<(), ObserverError> {
    let bytes =
        serde_json::to_vec_pretty(value).map_err(|error| state_error(path, error.to_string()))?;
    if path.exists() {
        let existing = fs::read(path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        return if existing == bytes {
            Ok(())
        } else {
            Err(state_error(
                path,
                "append-only Contract amendment record already exists with different bytes",
            ))
        };
    }
    let parent = path
        .parent()
        .ok_or_else(|| state_error(path, "amendment record has no parent directory"))?;
    fs::create_dir_all(parent).map_err(|source| ObserverError::Read {
        path: parent.to_path_buf(),
        source,
    })?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temporary = parent.join(format!(".amendment-{}-{nonce}.tmp", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        fs::rename(&temporary, path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        sync_directory(parent)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub(super) fn durable_replace_json(path: &Path, value: &Value) -> Result<(), ObserverError> {
    let bytes =
        serde_json::to_vec_pretty(value).map_err(|error| state_error(path, error.to_string()))?;
    let parent = path
        .parent()
        .ok_or_else(|| state_error(path, "replacement has no parent directory"))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temporary = parent.join(format!(
        ".amendment-replace-{}-{nonce}.tmp",
        std::process::id()
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        fs::rename(&temporary, path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        sync_directory(parent)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn sync_directory(path: &Path) -> Result<(), ObserverError> {
    #[cfg(unix)]
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn changed_values(
    previous: &Value,
    next: &Value,
    request: &ContractAmendmentRequest,
) -> Result<Vec<ContractAmendmentChangedValue>, ObserverError> {
    if resource_transition_resource_request(request) {
        if resource_transition_apply_resource(previous, request)? != *next {
            return Err(state_error("resource-binding", "result mismatch"));
        }
        return Ok(vec![ContractAmendmentChangedValue {
            path: "/resourceContext".into(),
            operation: ContractAmendmentOperation::Set,
            old_value: previous.get("resourceContext").cloned(),
            new_value: next.get("resourceContext").cloned(),
        }]);
    }
    let previous_contract: Contract =
        serde_json::from_value(previous.clone()).map_err(|error| {
            state_error(
                "contract-amendment-audit",
                format!("invalid previous Contract: {error}"),
            )
        })?;
    let (_, trace) =
        apply_contract_amendment_with_trace(&previous_contract, request).map_err(|errors| {
            state_error("contract-amendment-audit", amendment_error_message(&errors))
        })?;
    let mut values = trace
        .into_iter()
        .map(
            |ContractAmendmentValueChange {
                 path,
                 operation,
                 old_value,
                 new_value,
             }| ContractAmendmentChangedValue {
                path,
                operation,
                old_value,
                new_value,
            },
        )
        .collect::<Vec<_>>();
    let old_capabilities = previous.get("requiredRuntimeCapabilities").cloned();
    let new_capabilities = next.get("requiredRuntimeCapabilities").cloned();
    if old_capabilities != new_capabilities {
        values.push(ContractAmendmentChangedValue {
            path: "/requiredRuntimeCapabilities".into(),
            operation: ContractAmendmentOperation::Set,
            old_value: old_capabilities,
            new_value: new_capabilities,
        });
    }
    Ok(values)
}

pub(crate) fn has_sensitive_amendment(
    root: &Path,
    work_item_id: &str,
) -> Result<bool, ObserverError> {
    if delegated_review_is_current(root, work_item_id, None)? {
        return Ok(false);
    }
    let contract = super::read_json(&root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    )))?;
    Ok(development_policy(&contract)?.is_some()
        || read_work_item_contract_amendments(root, work_item_id)?
            .iter()
            .any(|receipt| receipt.policy_review_required))
}

pub(crate) fn current_amendment_review_request_available(
    root: &Path,
    work_item_id: &str,
    current_contract_digest: &Digest,
    summary: &Value,
    lifecycle_phase: &str,
) -> Result<bool, ObserverError> {
    if !matches!(
        lifecycle_phase,
        "implementation_active" | "checkpointed" | "finish_ready"
    ) {
        return Ok(false);
    }
    let identity = super::repository_id(root).to_string();
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    if !super::is_regular_non_symlink(&contract_path)? {
        return Ok(false);
    }
    let contract = super::read_json(&contract_path)?;
    if contract["repositoryId"].as_str() != Some(identity.as_str())
        || contract["workItemId"].as_str() != Some(work_item_id)
        || summary["repositoryId"].as_str() != Some(identity.as_str())
        || summary["workItemId"].as_str() != Some(work_item_id)
        || record_digest(&contract, &contract_path)? != *current_contract_digest
    {
        return Err(state_error(
            &contract_path,
            "amendment review request identity or current Contract mismatch",
        ));
    }
    let history = read_work_item_contract_amendments(root, work_item_id)?;
    let Some(tail) = history.last() else {
        return Ok(false);
    };
    validate_transition_chain(root, work_item_id, &history, None)?;
    if tail.new_contract_digest != *current_contract_digest
        || !has_sensitive_amendment(root, work_item_id)?
        || !tail.checkpointed
        || summary["checkpointCount"] != json!(1)
        || !matches!(
            summary["preflightState"].as_str(),
            Some("not_run" | "green" | "yellow" | "red")
        )
        || super::governance_controls::preflight_decision_evidence_state(
            root,
            work_item_id,
            current_contract_digest,
        ) == super::governance_controls::PreflightDecisionEvidenceState::Valid
    {
        return Ok(false);
    }
    let Some(first_checkpointed) = history.iter().find(|receipt| receipt.checkpointed) else {
        return Ok(false);
    };
    let digest = current_contract_digest.to_string();
    let invalidation = &summary["verificationInvalidatedByContractAmendment"];
    let checks = json!(tail.invalidated_required_checks);
    if invalidation["contractHash"].as_str() != Some(digest.as_str())
        || invalidation["invalidatedRequiredChecks"] != checks
    {
        return Ok(false);
    }
    let Some(checkpoints) = summary["checkpointEvidence"].as_array() else {
        return Ok(false);
    };
    let Some(before_edit) = checkpoints
        .iter()
        .find(|record| record["stage"] == "before_edit")
    else {
        return Ok(false);
    };
    let mut original_checkpoint_contract = first_checkpointed.previous_contract_digest.clone();
    let mut expected_previous_contract = tail.previous_contract_digest.clone();
    if before_edit["contractHash"] != json!(original_checkpoint_contract) {
        let prepared_path =
            amendment_record_path(root, work_item_id, first_checkpointed.sequence, "prepared");
        let prepared: PreparedRecord = read_typed_record(&prepared_path)?;
        let mut prior = prepared.prepared.previous_contract;
        let Some(resource) = prior
            .as_object_mut()
            .and_then(|value| value.remove("resourceContext"))
        else {
            return Ok(false);
        };
        if serde_json::from_value::<cockpit_protocol::ResourceFinalizationContext>(resource)
            .is_err()
        {
            return Ok(false);
        }
        let prior_digest = record_digest(&prior, &prepared_path)?;
        if before_edit["contractHash"] != json!(prior_digest) {
            return Ok(false);
        }
        original_checkpoint_contract = prior_digest.clone();
        if history.len() == 1 {
            expected_previous_contract = prior_digest;
        }
    }
    let Some(revalidation) = checkpoints
        .iter()
        .rfind(|record| record["stage"] == "contract_amendment_revalidation")
    else {
        return Ok(false);
    };
    for record in [before_edit, revalidation] {
        if record["schemaVersion"] != json!(1)
            || record["recorded"] != json!(true)
            || record["repositoryId"].as_str() != Some(identity.as_str())
            || record["workItemId"].as_str() != Some(work_item_id)
        {
            return Ok(false);
        }
    }
    Ok(
        revalidation["contractHash"].as_str() == Some(digest.as_str())
            && revalidation["previousContractHash"] == json!(expected_previous_contract)
            && before_edit["contractHash"] == json!(original_checkpoint_contract)
            && revalidation["originalBeforeEditContractHash"]
                == json!(original_checkpoint_contract)
            && revalidation["repositorySnapshotDigest"] == json!(tail.repository_snapshot_digest)
            && revalidation["invalidatedRequiredChecks"] == checks
            && revalidation["verificationStarted"] == json!(tail.verification_started),
    )
}

fn policy_review_requirements(
    request: &ContractAmendmentRequest,
) -> Result<Vec<String>, ObserverError> {
    if resource_transition_resource_request(request) {
        return Ok(vec!["/resourceContext".into()]);
    }
    let mut requirements = Vec::new();
    for change in &request.changes {
        match contract_amendment_field_class(&change.path) {
            Ok(ContractAmendmentFieldClass::SensitivePlanEditable) => {
                requirements.push(change.path.clone());
            }
            Ok(ContractAmendmentFieldClass::PlanEditable) => {}
            Err(error) => {
                return Err(state_error("contract-amendment-policy", error.to_string()));
            }
        }
    }
    requirements.sort();
    requirements.dedup();
    Ok(requirements)
}

fn prepare_transaction(
    root: &Path,
    input: AmendmentPreparation<'_>,
) -> Result<PreparedRecord, ObserverError> {
    let AmendmentPreparation {
        work_item_id,
        request,
        runtime,
        previous_contract,
        new_contract,
        previous_summary,
        previous_journal_digest,
        sequence,
        legacy_input_digest,
    } = input;
    if let Some(deadline) = new_contract
        .pointer("/governanceProfile/taskAuthorization/expiresAt")
        .and_then(Value::as_str)
    {
        chrono::DateTime::parse_from_rfc3339(deadline)
            .map_err(|e| state_error(root, format!("invalid task authorization deadline: {e}")))?;
    }
    let request_digest = record_digest(request, Path::new("contract-amendment-request"))?;
    let previous_contract_digest = record_digest(&previous_contract, Path::new("Contract"))?;
    let new_contract_digest = record_digest(&new_contract, Path::new("Contract"))?;
    let previous_summary_digest = record_digest(previous_summary, Path::new("Summary"))?;
    let (repository_snapshot_digest, environment_observation_digest) = observed_inputs(root)?;
    let verification_started =
        super::contract_amendment_verification_started(root, work_item_id, previous_summary);
    let checkpointed = previous_summary
        .get("checkpointCount")
        .and_then(Value::as_u64)
        .is_some_and(|count| count > 0);
    let delegated_review = prepare_delegated_review(
        root,
        work_item_id,
        request,
        runtime,
        &previous_contract,
        &new_contract,
        previous_summary,
        &repository_snapshot_digest,
    )?;
    let unreviewed_baseline = resource_transition_resource_request(request)
        && sequence == 1
        && previous_summary["decisionEvidence"].is_null();
    if unreviewed_baseline {
        resource_transition_require_current_native_preflight(
            root,
            work_item_id,
            &previous_contract,
            previous_summary,
        )?;
    }
    let resource_transition_owner_review =
        if resource_transition_resource_request(request) && !unreviewed_baseline {
            Some(resource_transition_capture_owner(
                root,
                work_item_id,
                &previous_contract_digest,
                previous_summary,
                &repository_snapshot_digest,
            )?)
        } else {
            None
        };
    let resource_transition_checkpoint_baseline = if unreviewed_baseline {
        if !resource_transition_valid_unreviewed_checkpoint(
            root,
            work_item_id,
            &previous_contract_digest,
            previous_summary,
            &repository_snapshot_digest,
        ) {
            return Err(state_error(root, "unreviewed checkpoint baseline invalid"));
        }
        Some(ResourceTransitionCheckpointBaseline {
            summary: previous_summary.clone(),
            transaction_owner: observed_activation_owner(root)?,
        })
    } else {
        None
    };
    let material_review_profile_transition = super::material_review::prepare_profile_transition(
        root,
        work_item_id,
        &previous_contract,
        &previous_contract_digest,
        &new_contract,
        &new_contract_digest,
        previous_summary,
    )?;
    let prepared = PreparedAmendment {
        delegated_review,
        material_review_profile_transition,
        schema_version: 1,
        repository_id: super::repository_id(root).to_string(),
        work_item_id: work_item_id.into(),
        sequence,
        request: request.clone(),
        request_digest,
        previous_contract,
        previous_contract_digest,
        new_contract,
        new_contract_digest,
        previous_summary_digest,
        repository_snapshot_digest,
        environment_observation_digest,
        runtime: runtime.clone(),
        verification_started: Some(verification_started),
        checkpointed: Some(checkpointed),
        previous_journal_digest,
        policy_review_requirements: policy_review_requirements(request)?,
        legacy_input_digest,
        resource_transition_owner_review,
        resource_transition_checkpoint_baseline,
        prepared_at: super::now(),
    };
    let prepared_digest = record_digest(&prepared, &amendment_directory(root, work_item_id))?;
    Ok(PreparedRecord {
        prepared,
        prepared_digest,
    })
}

fn write_prepared(root: &Path, prepared: &PreparedRecord) -> Result<(), ObserverError> {
    let path = amendment_record_path(
        root,
        &prepared.prepared.work_item_id,
        prepared.prepared.sequence,
        "prepared",
    );
    write_immutable_record(&path, prepared)
}

fn commit_prepared(
    root: &Path,
    prepared: &PreparedRecord,
    summary: &Value,
) -> Result<ContractAmendmentReceipt, ObserverError> {
    let data = &prepared.prepared;
    let invalidation = summary
        .get("verificationInvalidatedByContractAmendment")
        .filter(|value| {
            value.get("contractHash").and_then(Value::as_str)
                == Some(data.new_contract_digest.to_string().as_str())
        });
    let invalidated_required_checks = invalidation
        .and_then(|value| value.get("invalidatedRequiredChecks"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let verification_started = data.verification_started.unwrap_or_else(|| {
        super::contract_amendment_verification_started(root, &data.work_item_id, summary)
    });
    let checkpointed = data.checkpointed.unwrap_or_else(|| {
        summary
            .get("checkpointCount")
            .and_then(Value::as_u64)
            .is_some_and(|count| count > 0)
    });
    let invalidated_evidence = if verification_started {
        let path = format!(".ai/evidence/{}.verification.json", data.work_item_id);
        if root.join(&path).exists() {
            vec![path]
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let mut receipt = ContractAmendmentReceipt {
        schema_version: 1,
        repository_id: data.repository_id.clone(),
        work_item_id: data.work_item_id.clone(),
        sequence: data.sequence,
        change_id: data.request.change_id.clone(),
        request_digest: data.request_digest.clone(),
        reason: data.request.reason.clone(),
        legacy_input_digest: data.legacy_input_digest.clone(),
        changed_values: changed_values(&data.previous_contract, &data.new_contract, &data.request)?,
        previous_contract_digest: data.previous_contract_digest.clone(),
        new_contract_digest: data.new_contract_digest.clone(),
        repository_snapshot_digest: data.repository_snapshot_digest.clone(),
        environment_observation_digest: data.environment_observation_digest.clone(),
        runtime_version: data.runtime.runtime_version.clone(),
        runtime_digest: data.runtime.runtime_digest.clone(),
        verification_started,
        checkpointed,
        invalidated_required_checks,
        invalidated_evidence,
        delegated_review: data.delegated_review.clone(),
        material_review_profile_transition: data.material_review_profile_transition.clone(),
        policy_review_required: !data.policy_review_requirements.is_empty()
            && data.delegated_review.is_none(),
        policy_review_requirements: data.policy_review_requirements.clone(),
        previous_journal_digest: data.previous_journal_digest.clone(),
        journal_digest: Digest::sha256_bytes(b"uncommitted"),
        recorded_at: super::now(),
    };
    receipt.journal_digest = journal_digest(&receipt)?;
    let record = CommittedRecord {
        sequence: receipt.sequence,
        prepared_digest: prepared.prepared_digest.clone(),
        receipt: receipt.clone(),
    };
    let path = amendment_record_path(root, &receipt.work_item_id, receipt.sequence, "committed");
    write_immutable_record(&path, &record)?;
    maybe_fail(AmendmentFailpoint::CommitMarked)?;
    Ok(receipt)
}

fn finish_prepared(
    root: &Path,
    prepared: &PreparedRecord,
) -> Result<ContractAmendmentReceipt, ObserverError> {
    let data = &prepared.prepared;
    let directory = amendment_directory(root, &data.work_item_id);
    if let Some(review) = &data.delegated_review {
        validate_delegated_review(root, data, review)?;
        let current_policy = super::policy_document(root)?;
        if !delegated_policy_boundary_allows(
            root,
            &data.previous_contract,
            current_policy.as_ref(),
        )? {
            return Err(state_error(
                &directory,
                "current human/provider/multi-party policy prevents completing delegated amendment",
            ));
        }
    }
    if data.repository_id != super::repository_id(root).to_string() {
        return Err(state_error(
            &directory,
            "prepared amendment repository identity changed",
        ));
    }
    let (snapshot_digest, _) = observed_inputs(root)?;
    if snapshot_digest != data.repository_snapshot_digest {
        return Err(state_error(
            &directory,
            "source snapshot changed during an unresolved Contract amendment transaction",
        ));
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", data.work_item_id));
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", data.work_item_id));
    let current_contract = super::read_json(&contract_path)?;
    let current_contract_digest = record_digest(&current_contract, &contract_path)?;
    let summary = super::read_json(&summary_path)?;
    let current_summary_digest = record_digest(&summary, &summary_path)?;
    if current_contract_digest == data.previous_contract_digest {
        if current_summary_digest != data.previous_summary_digest {
            return Err(state_error(
                &summary_path,
                "Summary changed after amendment preparation; refusing to overwrite it",
            ));
        }
        super::validate_contract_amendment_revalidation_ready(root, &data.work_item_id, &summary)?;
        durable_replace_json(&contract_path, &data.new_contract)?;
        maybe_fail(AmendmentFailpoint::ContractReplaced)?;
    } else if current_contract_digest != data.new_contract_digest {
        return Err(state_error(
            &contract_path,
            "Contract matches neither side of its prepared amendment transaction",
        ));
    }

    let checkpointed = data.checkpointed.unwrap_or_else(|| {
        summary
            .get("checkpointCount")
            .and_then(Value::as_u64)
            .is_some_and(|count| count > 0)
    });
    if checkpointed {
        let current_summary = super::read_json(&summary_path)?;
        let summary_digest = record_digest(&current_summary, &summary_path)?;
        if summary_digest == data.previous_summary_digest {
            super::validate_contract_amendment_revalidation_ready(
                root,
                &data.work_item_id,
                &current_summary,
            )?;
            super::lifecycle::revalidate_contract_amendment_with_scope(
                root,
                &data.work_item_id,
                &data.request.reason,
                Some(super::lifecycle::KnowledgeScopeRevision {
                    before: &data.previous_contract,
                    after: &data.new_contract,
                    before_contract: &data.previous_contract_digest,
                    after_contract: &data.new_contract_digest,
                    sequence: data.sequence,
                }),
            )?;
        } else {
            let is_already_projected = current_summary
                .get("verificationInvalidatedByContractAmendment")
                .and_then(|value| value.get("contractHash"))
                .and_then(Value::as_str)
                == Some(data.new_contract_digest.to_string().as_str());
            if !is_already_projected {
                return Err(state_error(
                    &summary_path,
                    "Summary matches neither side of its prepared amendment transaction",
                ));
            }
        }
        maybe_fail(AmendmentFailpoint::SummaryProjected)?;
    }
    let final_summary = super::read_json(&summary_path)?;
    let receipt = commit_prepared(root, prepared, &final_summary)?;
    if !checkpointed
        && final_summary["state"].as_str() == Some(SummaryState::ImplementationActive.as_str())
    {
        let _ = project_uncheckpointed_scope_advisory(&summary_path, &final_summary, data);
    }
    Ok(receipt)
}

fn project_uncheckpointed_scope_advisory(
    summary_path: &Path,
    final_summary: &Value,
    data: &PreparedAmendment,
) -> Result<(), ObserverError> {
    if record_digest(final_summary, summary_path)? != data.previous_summary_digest {
        return Ok(());
    }
    let mut projected = final_summary.clone();
    super::execution_checklist::stage_knowledge_scope_recommendation(
        &mut projected,
        &data.previous_contract,
        &data.new_contract,
        &data.previous_contract_digest,
        &data.new_contract_digest,
        data.sequence,
    );
    if projected != *final_summary {
        if record_digest(&super::read_json(summary_path)?, summary_path)?
            != data.previous_summary_digest
        {
            return Ok(());
        }
        maybe_fail(AmendmentFailpoint::SummaryProjected)?;
        durable_replace_json(summary_path, &projected)?;
    }
    Ok(())
}

fn read_history_with_pending(
    root: &Path,
    work_item_id: &str,
) -> Result<(Vec<ContractAmendmentReceipt>, Option<PreparedRecord>), ObserverError> {
    load_history(root, work_item_id, true)
}

pub fn apply_work_item_contract_amendment(
    root: &Path,
    work_item_id: &str,
    request: &ContractAmendmentRequest,
    runtime: &RuntimeContext,
) -> Result<ContractAmendmentReceipt, ObserverError> {
    apply_work_item_contract_amendment_with_legacy_input(root, work_item_id, request, runtime, None)
}

fn require_parallel_scope_amendment_exit(
    root: &Path,
    work_item_id: &str,
    previous: &Value,
    next: &Value,
) -> Result<(), ObserverError> {
    let scope_changed = ["scope", "outOfScope"]
        .into_iter()
        .any(|field| previous[field] != next[field]);
    let boundary_changed = previous["concurrencyBoundary"] != next["concurrencyBoundary"];
    if !scope_changed && !boundary_changed {
        return Ok(());
    }
    super::require_no_parallel_slot_for_scope_change(root, work_item_id)?;
    if scope_changed && !previous["concurrencyBoundary"].is_null() && !boundary_changed {
        return Err(state_error(
            root.join(".ai/work-items/active"),
            "parallel_scope_amendment_requires_boundary_review: clear the old concurrencyBoundary for serial continuation, or explicitly amend the boundary for the new Scope in this same request",
        ));
    }
    Ok(())
}

pub(crate) fn apply_work_item_contract_amendment_with_legacy_input(
    root: &Path,
    work_item_id: &str,
    request: &ContractAmendmentRequest,
    runtime: &RuntimeContext,
    legacy_input_digest: Option<Digest>,
) -> Result<ContractAmendmentReceipt, ObserverError> {
    apply_work_item_contract_amendment_scoped(
        root,
        work_item_id,
        request,
        runtime,
        legacy_input_digest,
        None,
    )
}

pub fn apply_work_item_contract_amendment_with_synced_scope(
    root: &Path,
    work_item_id: &str,
    request: &ContractAmendmentRequest,
    runtime: &RuntimeContext,
    policy: &crate::governance::managed_project_effect::ConfiguredObjectPolicySession,
) -> Result<ContractAmendmentReceipt, ObserverError> {
    apply_work_item_contract_amendment_scoped(
        root,
        work_item_id,
        request,
        runtime,
        None,
        Some(policy),
    )
}

fn apply_work_item_contract_amendment_scoped(
    root: &Path,
    work_item_id: &str,
    request: &ContractAmendmentRequest,
    runtime: &RuntimeContext,
    legacy_input_digest: Option<Digest>,
    policy: Option<&crate::governance::managed_project_effect::ConfiguredObjectPolicySession>,
) -> Result<ContractAmendmentReceipt, ObserverError> {
    super::validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    if runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
        || runtime.runtime_version.trim().is_empty()
    {
        return Err(state_error(
            root.join(".ai"),
            "Contract amendment requires a validated Runtime context",
        ));
    }
    let _lock = super::acquire_lifecycle_lock(&root, work_item_id)?;
    if let Some(authority) = &request.development_review {
        let caller = cockpit_protocol::TaskAuthorizationCaller {
            schema_version: 1,
            actor: authority.actor.clone(),
            authority_source: authority.authority_source.clone(),
            assurance: authority.assurance,
        };
        super::task_authorization::require_task_caller(
            &root,
            work_item_id,
            "review_development_amendment",
            runtime,
            Some(&caller),
        )?;
    }

    let (mut history, pending) = read_history_with_pending(&root, work_item_id)?;
    let request_digest = record_digest(request, Path::new("contract-amendment-request"))?;
    if let Some(pending) = pending {
        let same_request = amendment_request_matches!(
            pending.prepared.request_digest == request_digest,
            legacy_input_digest.is_some(),
            pending.prepared.legacy_input_digest == legacy_input_digest
        );
        if !same_request {
            return Err(state_error(
                amendment_directory(&root, work_item_id),
                "incoming request cannot finish an unrelated pending amendment",
            ));
        }
        validate_transition_chain(
            &root,
            work_item_id,
            &history,
            Some(&pending.prepared.previous_contract_digest),
        )?;
        require_parallel_scope_amendment_exit(
            &root,
            work_item_id,
            &pending.prepared.previous_contract,
            &pending.prepared.new_contract,
        )?;
        let _scope = crate::governance::managed_project_effect::contract_scope_policy::check_projected_scope(&root, &pending.prepared.new_contract, policy)?;
        finish_prepared(&root, &pending)?;
        (history, _) = load_history(&root, work_item_id, false)?;
    }
    validate_transition_chain(&root, work_item_id, &history, None)?;
    if let Some(existing) = history
        .iter()
        .find(|receipt| receipt.change_id == request.change_id)
    {
        if amendment_request_matches!(
            existing.request_digest == request_digest,
            legacy_input_digest.is_some(),
            existing.legacy_input_digest == legacy_input_digest
        ) {
            return Ok(existing.clone());
        }
        return Err(state_error(
            amendment_directory(&root, work_item_id),
            format!(
                "changeId {} already exists with different request bytes",
                request.change_id
            ),
        ));
    }

    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let previous_contract = super::read_json(&contract_path)?;
    let previous_summary = super::read_json(&summary_path)?;
    let current_contract_digest = record_digest(&previous_contract, &contract_path)?;
    if !exact_amendment_source!(current_contract_digest, request.expected_contract_digest) {
        return Err(state_error(
            &contract_path,
            format!(
                "contract_digest_conflict: expected {}, current Contract digest is {}",
                request.expected_contract_digest, current_contract_digest
            ),
        ));
    }
    if previous_summary["recoveryRetryPending"] == Value::Bool(true) {
        let recovery = super::load_recovery_decision(&root, work_item_id, None)?;
        if recovery
            .as_ref()
            .is_none_or(|decision| decision.decision != "retry")
        {
            return Err(super::recovery_decision_error(
                root.join(".ai/decisions"),
                "retry_binding_missing",
                "pending retry cannot be advanced by a Contract amendment without its exact recovery receipt",
            ));
        }
    }
    if previous_summary
        .get("checkpointEvidence")
        .and_then(Value::as_array)
        .is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.get("stage").and_then(Value::as_str) == Some("before_finish"))
        })
    {
        return Err(state_error(
            &summary_path,
            "contract amendment after before_finish requires a recovery Work Item",
        ));
    }
    let next_contract = apply_typed_amendment(&previous_contract, request)
        .and_then(apply_runtime_capability_requirements)
        .map_err(|errors| state_error(&contract_path, amendment_error_message(&errors)))?;
    let _scope =
        crate::governance::managed_project_effect::contract_scope_policy::check_projected_scope(
            &root,
            &next_contract,
            policy,
        )?;
    require_parallel_scope_amendment_exit(&root, work_item_id, &previous_contract, &next_contract)?;
    let required_evidence_classes = next_contract["requiredEvidenceClasses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    super::validate_required_evidence_classes(&required_evidence_classes)
        .map_err(|message| state_error(&contract_path, message))?;
    if next_contract["scope"].as_array().is_none() {
        return Err(state_error(&contract_path, "Contract scope is malformed"));
    }
    super::validate_contract_amendment_revalidation_ready(&root, work_item_id, &previous_summary)?;
    validate_transition_chain(
        &root,
        work_item_id,
        &history,
        Some(&current_contract_digest),
    )?;

    let sequence = history.len() as u64 + 1;
    let previous_journal_digest = history
        .last()
        .map(|receipt| receipt.journal_digest.clone())
        .unwrap_or_else(|| Digest::sha256_bytes(ZERO_JOURNAL_DIGEST_SEED));
    let prepared = prepare_transaction(
        &root,
        AmendmentPreparation {
            work_item_id,
            request,
            runtime,
            previous_contract,
            new_contract: next_contract,
            previous_summary: &previous_summary,
            previous_journal_digest,
            sequence,
            legacy_input_digest,
        },
    )?;
    write_prepared(&root, &prepared)?;
    maybe_fail(AmendmentFailpoint::Prepared)?;
    let receipt = finish_prepared(&root, &prepared)?;
    history.push(receipt.clone());
    Ok(receipt)
}

fn development_policy(
    contract: &Value,
) -> Result<Option<cockpit_protocol::DevelopmentReviewPolicy>, ObserverError> {
    let c: Contract = serde_json::from_value(contract.clone())
        .map_err(|e| state_error("development-review", e.to_string()))?;
    c.development_review_policy()
        .map_err(|e| state_error("development-review", e))
}

fn delegated_policy_boundary_allows(
    root: &Path,
    contract: &Value,
    document: Option<&cockpit_protocol::GovernancePolicyDocument>,
) -> Result<bool, ObserverError> {
    let c: Contract =
        serde_json::from_value(contract.clone()).map_err(|e| state_error(root, e.to_string()))?;
    let mut policies = vec![c.governance_policy.as_ref()];
    if let Some(document) = document {
        if document.schema_version != 1
            || document.organization.is_none() && document.project.is_none()
            || document
                .organization
                .as_ref()
                .is_some_and(|p| p.layer != cockpit_protocol::PolicyLayer::Organization)
            || document
                .project
                .as_ref()
                .is_some_and(|p| p.layer != cockpit_protocol::PolicyLayer::Project)
        {
            return Err(state_error(root, "invalid captured repository policy"));
        }
        policies.extend([document.organization.as_ref(), document.project.as_ref()]);
    }
    let operation = super::verification_operation_for_contract(&c);
    Ok(!policies
        .into_iter()
        .flatten()
        .flat_map(|p| &p.rules)
        .any(|rule| {
            (rule.operation == operation
                || matches!(
                    rule.operation.as_str(),
                    "*" | "modify_source" | "review_development_amendment"
                ))
                && rule.approval_mode != cockpit_protocol::ApprovalMode::NoHumanApprovalForLowRisk
        })
        && !c
            .human_decision_points
            .as_ref()
            .is_some_and(|p| !p.is_null() && p != &json!([]) && p != &json!({})))
}

fn native_owner_receipt_json(root: &Path, relative: &str) -> Result<Value, ObserverError> {
    let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
    let root_dir = pinned.directory()?;
    let ai = super::open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai"))?;
    let directory_path = root.join(".ai/decisions");
    let decisions = super::open_cap_directory_nofollow_strict(&ai, "decisions", &directory_path)?;
    let path = root.join(relative);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| state_error(&path, "invalid native review filename"))?;
    let bytes = super::legacy_closeout_source::read_regular_cap_bounded(
        &decisions,
        name,
        &path,
        1024 * 1024,
    )?;
    super::reject_duplicate_json_keys(&bytes).map_err(|e| state_error(&path, e))?;
    pinned.require_current()?;
    let current_root = pinned.directory()?;
    let current_ai =
        super::open_cap_directory_nofollow_strict(&current_root, ".ai", &root.join(".ai"))?;
    let current_decisions =
        super::open_cap_directory_nofollow_strict(&current_ai, "decisions", &directory_path)?;
    if super::legacy_closeout_source::directory_identity(&root.join(".ai"), &ai)?
        != super::legacy_closeout_source::directory_identity(&root.join(".ai"), &current_ai)?
        || super::legacy_closeout_source::directory_identity(&directory_path, &decisions)?
            != super::legacy_closeout_source::directory_identity(
                &directory_path,
                &current_decisions,
            )?
    {
        return Err(state_error(
            &directory_path,
            "native owner review parent identity changed",
        ));
    }
    serde_json::from_slice(&bytes).map_err(|e| state_error(&path, e.to_string()))
}

fn owner_receipt_value(
    root: &Path,
    wi: &str,
    review: &DelegatedDevelopmentReview,
) -> Result<Value, ObserverError> {
    let value =
        serde_json::to_value(&review.owner_review).map_err(|e| state_error(root, e.to_string()))?;
    let digest = record_digest(&value, root)?;
    let suffix = digest.to_string();
    let canonical = format!(".ai/decisions/{wi}.preflight-review.json");
    let indexed = format!(
        ".ai/decisions/{wi}.preflight-review.{}.json",
        suffix.strip_prefix("sha256:").unwrap_or(&suffix)
    );
    if review.owner_receipt_path != canonical && review.owner_receipt_path != indexed {
        return Err(state_error(
            root,
            "delegated owner receipt is not at its native indexed path",
        ));
    }
    let path = root.join(&review.owner_receipt_path);
    if native_owner_receipt_json(root, &review.owner_receipt_path)? != value
        || digest != review.owner_receipt_digest
    {
        return Err(state_error(
            path,
            "delegated owner receipt is missing, replaced, foreign or invalid",
        ));
    }
    Ok(value)
}

fn validate_delegated_review(
    root: &Path,
    data: &PreparedAmendment,
    review: &DelegatedDevelopmentReview,
) -> Result<(), ObserverError> {
    validate_delegated_review_values(
        root,
        &data.repository_id,
        &data.work_item_id,
        &data.previous_contract,
        &data.new_contract,
        &data.request,
        review,
    )
}

fn validate_delegated_review_values(
    root: &Path,
    repository: &str,
    wi: &str,
    before: &Value,
    after: &Value,
    request: &ContractAmendmentRequest,
    review: &DelegatedDevelopmentReview,
) -> Result<(), ObserverError> {
    let fail = |message: &str| state_error(amendment_directory(root, wi), message);
    let policy = development_policy(&review.owner_contract)?
        .ok_or_else(|| fail("owner baseline has no explicit developmentReview"))?;
    let before_policy = development_policy(before)?;
    let after_policy = development_policy(after)?;
    if before_policy.as_ref() != Some(&policy)
        || after_policy.as_ref() != Some(&policy)
        || record_digest(&policy, root)? != review.policy_digest
    {
        return Err(fail(
            "delegated policy is not the exact owner-reviewed baseline policy",
        ));
    }
    let owner = &review.owner_review;
    if owner.schema_version != 1
        || owner.decision_id != "contract-preflight-review"
        || owner.decision != "confirm_review"
        || owner.repository_id != repository
        || owner.work_item_id != wi
        || review.owner_contract["repositoryId"] != repository
        || review.owner_contract["workItemId"] != wi
        || owner.contract_digest != record_digest(&review.owner_contract, root)?
        || chrono::DateTime::parse_from_rfc3339(&owner.recorded_at).is_err()
        || owner.recorded_by.trim().is_empty()
        || owner.reason.trim().is_empty()
    {
        return Err(fail(
            "delegated owner review identity or baseline binding is invalid",
        ));
    }
    owner_receipt_value(root, wi, review)?;
    let authority = request
        .development_review
        .as_ref()
        .ok_or_else(|| fail("agent review input is missing"))?;
    cockpit_protocol::validate_authority_evidence(authority).map_err(|e| fail(&e.to_string()))?;
    if authority != &review.authority
        || authority.actor != policy.reviewer_actor
        || authority.authority_source != policy.authority_source
        || authority.assurance != cockpit_protocol::AssuranceLevel::SelfDeclared
        || authority.operations != ["review_development_amendment"]
    {
        return Err(fail(
            "delegated reviewer, source, operation or assurance is outside the exact policy",
        ));
    }
    if !delegated_policy_boundary_allows(root, before, review.repository_policy.as_ref())? {
        return Err(fail(
            "captured human/provider/multi-party policy cannot be discharged by delegated review",
        ));
    }
    cockpit_protocol::validate_development_review_changes(before, request, &policy)
        .map_err(|e| fail(&e))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn prepare_delegated_review(
    root: &Path,
    wi: &str,
    request: &ContractAmendmentRequest,
    runtime: &RuntimeContext,
    before: &Value,
    after: &Value,
    summary: &Value,
    snapshot: &Digest,
) -> Result<Option<DelegatedDevelopmentReview>, ObserverError> {
    let Some(authority) = &request.development_review else {
        return Ok(None);
    };
    let fail = |message: &str| state_error(amendment_directory(root, wi), message);
    let policy = development_policy(before)?
        .ok_or_else(|| fail("strict mode has no delegated development policy"))?;
    let repository_policy = super::policy_document(root)?;
    if !delegated_policy_boundary_allows(root, before, repository_policy.as_ref())? {
        return Err(fail(
            "current human/provider/multi-party policy cannot be discharged by delegated review",
        ));
    }
    let before_digest = record_digest(before, root)?;
    if summary["preflightContractDigest"] != before_digest.to_string()
        || summary["preflightRepositorySnapshotDigest"] != snapshot.to_string()
        || !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
    {
        return Err(fail(
            "delegated review requires current non-red preflight Contract and snapshot bindings",
        ));
    }
    let mut review = if super::governance_controls::preflight_decision_evidence_state(
        root,
        wi,
        &before_digest,
    ) == super::governance_controls::PreflightDecisionEvidenceState::Valid
    {
        let owner: cockpit_protocol::PreflightDecisionEvidence =
            serde_json::from_value(summary["decisionEvidence"].clone())
                .map_err(|e| fail(&e.to_string()))?;
        let value = serde_json::to_value(&owner).map_err(|e| fail(&e.to_string()))?;
        let digest = record_digest(&value, root)?;
        let canonical = format!(".ai/decisions/{wi}.preflight-review.json");
        let path = if super::is_regular_non_symlink(&root.join(&canonical))?
            && native_owner_receipt_json(root, &canonical)? == value
        {
            canonical
        } else {
            format!(
                ".ai/decisions/{wi}.preflight-review.{}.json",
                digest.to_string().trim_start_matches("sha256:")
            )
        };
        DelegatedDevelopmentReview {
            owner_contract: before.clone(),
            owner_review: owner,
            owner_receipt_path: path,
            owner_receipt_digest: digest,
            policy_digest: record_digest(&policy, root)?,
            repository_policy: repository_policy.clone(),
            authority: authority.clone(),
        }
    } else {
        let history = read_work_item_contract_amendments(root, wi)?;
        history.last().filter(|r| r.new_contract_digest == before_digest && r.runtime_digest == runtime.runtime_digest && r.runtime_version == runtime.runtime_version)
            .and_then(|r| r.delegated_review.clone()).ok_or_else(|| fail("delegated review requires a formal owner baseline or exact native delegated predecessor"))?
    };
    review.authority = authority.clone();
    review.repository_policy = repository_policy;
    validate_delegated_review_values(
        root,
        &super::repository_id(root).to_string(),
        wi,
        before,
        after,
        request,
        &review,
    )?;
    Ok(Some(review))
}

pub(crate) fn reviewed_task_owner_baseline(
    root: &Path,
    wi: &str,
    current_digest: &Digest,
    runtime: &RuntimeContext,
    current_contract: &Value,
) -> Result<Option<(Value, Value)>, ObserverError> {
    if record_digest(current_contract, root)? != *current_digest {
        return Err(state_error(
            root,
            "task owner current Contract digest mismatch",
        ));
    }
    let history = read_work_item_contract_amendments(root, wi)?;
    validate_transition_chain(root, wi, &history, Some(current_digest))?;
    let Some(tail) = history.last() else {
        return Ok(None);
    };
    let Some(review) = tail.delegated_review.as_ref() else {
        return Ok(None);
    };
    if tail.new_contract_digest != *current_digest
        || tail.runtime_digest != runtime.runtime_digest
        || tail.runtime_version != runtime.runtime_version
        || !delegated_policy_boundary_allows(
            root,
            current_contract,
            super::policy_document(root)?.as_ref(),
        )?
    {
        return Ok(None);
    }
    let owner = owner_receipt_value(root, wi, review)?;
    Ok(Some((review.owner_contract.clone(), owner)))
}

pub(crate) fn delegated_review_is_current(
    root: &Path,
    wi: &str,
    runtime: Option<&RuntimeContext>,
) -> Result<bool, ObserverError> {
    let history = read_work_item_contract_amendments(root, wi)?;
    let Some(tail) = history.last().filter(|r| r.delegated_review.is_some()) else {
        return Ok(false);
    };
    let contract = root.join(format!(".ai/work-items/active/{wi}.contract.json"));
    let current_contract = super::read_json(&contract)?;
    let current_policy = super::policy_document(root)?;
    if !delegated_policy_boundary_allows(root, &current_contract, current_policy.as_ref())? {
        return Ok(false);
    }
    Ok(
        super::contract_digest(&contract)? == tail.new_contract_digest
            && runtime.is_none_or(|r| {
                r.runtime_digest == tail.runtime_digest && r.runtime_version == tail.runtime_version
            }),
    )
}

#[cfg(test)]
mod tests;

mod activation_custody;
use activation_custody::{
    ActivationPathHistoryAnchor, ActivationSide, activation_differences,
    activation_path_history_anchor, continuity_record_directory,
};
pub(crate) use activation_custody::{
    commit_activation_transition, commit_custodied_activation, prepare_activation_transition,
    resume_custodied_activation, validate_transition_chain,
};

mod activation_recovery;
use activation_recovery::read_activation_recovery;
pub(crate) use activation_recovery::{
    activation_recovery_needs_fresh_review, activation_recovery_request_if_needed,
    observed_activation_owner,
};
pub use activation_recovery::{
    plan_activation_recovery, record_activation_recovery, record_activation_recovery_from_input,
    render_activation_recovery_prompt,
};

mod amendment_history;
pub use amendment_history::read_work_item_contract_amendments;
use amendment_history::{
    journal_digest, load_history, load_history_with_predecessor, observed_inputs,
};
pub(crate) use amendment_history::{
    validated_amendment_predecessor, validated_contract_transition_chain_reaches,
};

mod resource_transition;
use resource_transition::{
    resource_transition_apply_resource, resource_transition_capture_owner,
    resource_transition_require_current_native_preflight, resource_transition_resource_request,
    resource_transition_valid_unreviewed_checkpoint, resource_transition_validate_owner,
};
pub(crate) use resource_transition::{
    resource_transition_bind_resource_locked, resource_transition_pending_retry_transition_matches,
    resource_transition_record_preflight_proof, resource_transition_resource_preflight_binding,
    resource_transition_verify_preflight_proof,
};

#[cfg(all(test, unix))]
use activation_custody::ACTIVATION_HISTORY_FAILURE;

#[cfg(test)]
use activation_recovery::{legacy_activation_boundary, recovery_directory};
