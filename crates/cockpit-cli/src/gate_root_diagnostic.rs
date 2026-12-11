use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GateRootDiagnostic {
    pub(crate) code: &'static str,
    pub(crate) checkpoint: &'static str,
    pub(crate) gate_id: String,
    pub(crate) blocking_fact: String,
    pub(crate) root_cause: RootCause,
    pub(crate) authority_source: String,
    pub(crate) next_action: String,
    pub(crate) evidence_command: Option<Vec<String>>,
    pub(crate) verification_command: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum RootCause {
    Located { owner: &'static str, cause: String },
    NotLocated,
}

impl std::fmt::Display for GateRootDiagnostic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let encoded = serde_json::to_string(self).map_err(|_| std::fmt::Error)?;
        formatter.write_str(&encoded)
    }
}

impl std::error::Error for GateRootDiagnostic {}
