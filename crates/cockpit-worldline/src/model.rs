use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflinePlan {
    pub work_item: String,
    pub approval: String,
    pub contract_digest: String,
    pub rule_digest: String,
    pub agent: String,
    pub operation: String,
    pub base: String,
    pub target_ref: String,
    pub document: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_rule_remote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_rule_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_rule_tip: Option<String>,
    pub max_bytes: u64,
    pub expires_at_unix: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectBinding {
    pub work_item: String,
    pub approval: String,
    pub contract_digest: String,
    pub rule_digest: String,
    pub agent: String,
    pub operation: String,
    pub branch: String,
    pub base: String,
    pub target_ref: String,
    pub document_digest: String,
    pub byte_count: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Prepared,
    Started,
    Applied,
    NotApplied,
    Uncertain,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub phase: Phase,
    pub operation: String,
    pub old_oid: String,
    pub new_oid: Option<String>,
    pub reason: String,
    pub human_action_required: bool,
}

#[derive(Debug, Error)]
pub enum WorldlineError {
    #[error("invalid offline plan: {0}")]
    InvalidPlan(&'static str),
    #[error("operation binding does not match the current WI and candidate")]
    BindingMismatch,
    #[error("effect is revoked, expired, or over budget")]
    AdmissionDenied,
    #[error("the target ref no longer points at the approved base")]
    StaleBase,
    #[error("operation already has a different durable identity")]
    OperationConflict,
    #[error("operation outcome is uncertain; reconcile before another effect")]
    Uncertain,
    #[error("offline container isolation unavailable: {0}")]
    IsolationUnavailable(String),
    #[error("filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("state encoding failed: {0}")]
    Encoding(#[from] serde_json::Error),
    #[error("Git {operation} failed: {detail}")]
    Git {
        operation: &'static str,
        detail: String,
    },
}
