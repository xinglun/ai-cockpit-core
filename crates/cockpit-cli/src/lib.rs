pub mod candidate_version;
pub mod cross_wi_acceptance;
pub mod isolation_checkout;
#[path = "native_gate_execution/cargo_configuration.rs"]
pub mod release_cargo_configuration;

use anyhow::{Context, Result, ensure};
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller};
use cockpit_repository::{
    DelegatedReopenObservationPort, DelegatedReopenTargetIntent,
    prepare_delegated_archived_reopen_with_observer,
    resume_delegated_archived_reopen_with_observer,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io::Read, path::Path};

pub const PUBLIC_CLI_REFERENCE_COMMAND: &str = "__public-cli-reference";
pub const INTERFACE_REFERENCE_BINARY_ENV: &str = "AI_COCKPIT_INTERFACE_DESCRIPTION_BIN";
pub const PUBLIC_CLI_INVENTORY_BEGIN: &str = "<!-- AI_COCKPIT_PUBLIC_CLI:BEGIN -->";
pub const PUBLIC_CLI_INVENTORY_END: &str = "<!-- AI_COCKPIT_PUBLIC_CLI:END -->";

const MAX_REOPEN_REQUEST_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelegatedReopenCliMode {
    Prepare,
    Resume,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PrepareRequest {
    target_intent: DelegatedReopenTargetIntent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResumeRequest {
    target_intent: DelegatedReopenTargetIntent,
    decision_bytes: String,
}

pub fn run_delegated_reopen_cli(
    mode: DelegatedReopenCliMode,
    repo: &Path,
    id: &str,
    mut request: impl Read,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
    observer: Option<&dyn DelegatedReopenObservationPort>,
) -> Result<Value> {
    let mut bytes = Vec::new();
    request
        .by_ref()
        .take(MAX_REOPEN_REQUEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("read delegated reopen request")?;
    ensure!(
        bytes.len() as u64 <= MAX_REOPEN_REQUEST_BYTES,
        "delegated reopen request exceeds the input limit"
    );
    match mode {
        DelegatedReopenCliMode::Prepare => {
            let request: PrepareRequest =
                serde_json::from_slice(&bytes).context("parse delegated reopen prepare request")?;
            let plan = prepare_delegated_archived_reopen_with_observer(
                repo,
                id,
                &request.target_intent,
                runtime,
                caller,
                observer,
            )?;
            let decision_bytes = std::str::from_utf8(plan.decision_bytes())
                .context("native delegated reopen decision is not UTF-8")?;
            Ok(json!({
                "state":"prepared",
                "decisionBytes": decision_bytes,
                "approvalPlan": plan.approval_plan(),
            }))
        }
        DelegatedReopenCliMode::Resume => {
            let request: ResumeRequest =
                serde_json::from_slice(&bytes).context("parse delegated reopen resume request")?;
            Ok(resume_delegated_archived_reopen_with_observer(
                repo,
                id,
                &request.target_intent,
                request.decision_bytes.as_bytes(),
                runtime,
                caller,
                observer,
            )?)
        }
    }
}
