use std::{error::Error, fmt, fs, path::Path};

use cockpit_release::{
    acceptance::AcceptanceScope,
    resume::{PhaseReceiptStore, plan_for_phase},
};

const PLAN_REJECTED: &str = "close phase plan rejected the persisted receipt store";
const ACTION_MISSING: &str = "close phase is absent from the scoped acceptance plan";
const CLOSE_BLOCKED: &str = "close phase is blocked by an unrecovered prerequisite";
const CLOSE_RECORD_FAILED: &str = "could not persist identity-bound close phase receipt";

#[derive(Debug)]
pub(crate) struct CloseError {
    failure_reason: String,
    source: Option<Box<dyn Error>>,
}

impl CloseError {
    fn reason(failure_reason: impl Into<String>) -> Self {
        Self {
            failure_reason: failure_reason.into(),
            source: None,
        }
    }

    fn caused_by(failure_reason: &'static str, source: impl Error + 'static) -> Self {
        Self {
            failure_reason: failure_reason.to_owned(),
            source: Some(Box::new(source)),
        }
    }

    pub(crate) fn failure_reason(&self) -> &str {
        &self.failure_reason
    }

    pub(crate) fn source_error(&self) -> Option<&(dyn Error + 'static)> {
        self.source.as_deref()
    }
}

impl fmt::Display for CloseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.failure_reason)
    }
}

impl Error for CloseError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source_error()
    }
}

pub(crate) fn failure_injected_after_record(action: &str) -> bool {
    action == "recorded"
        && std::env::var("AI_COCKPIT_ACCEPTANCE_FAIL_AFTER_PHASE").as_deref() == Ok("close")
}

pub(crate) fn record(
    scope: AcceptanceScope,
    identity: &Path,
    receipts: &Path,
    output: &Path,
    evidence: &Path,
    attempt: u32,
) -> Result<&'static str, CloseError> {
    use cockpit_release::acceptance::ReleasePhase;
    use cockpit_release::recovery::{PhaseAction, RetryStrategy};
    use cockpit_release::resume::ReceiptError;

    let identity: cockpit_release::acceptance::ReleaseIdentity = serde_json::from_slice(
        &fs::read(identity).map_err(|error| CloseError::caused_by(PLAN_REJECTED, error))?,
    )
    .map_err(|error| CloseError::caused_by(PLAN_REJECTED, error))?;
    let phase = ReleasePhase::Close;
    let store = PhaseReceiptStore::load(receipts, &identity)
        .map_err(|error| CloseError::caused_by(PLAN_REJECTED, error))?;
    let plan = store
        .plan_for_scope(scope)
        .map_err(|error| CloseError::caused_by(PLAN_REJECTED, error))?;
    let document = serde_json::json!({
        "schemaVersion": 1,
        "scope": scope,
        "identityDigest": identity.digest(),
        "actions": plan.actions,
    });
    let encoded = serde_json::to_vec_pretty(&document)
        .map_err(|error| CloseError::caused_by(PLAN_REJECTED, error))?;
    fs::write(output, encoded).map_err(|error| CloseError::caused_by(PLAN_REJECTED, error))?;
    let action = plan_for_phase(&plan, phase).ok_or_else(|| CloseError::reason(ACTION_MISSING))?;
    match action {
        PhaseAction::Reuse { .. } | PhaseAction::NotApplicable { .. } => Ok("reused"),
        PhaseAction::Run { .. }
        | PhaseAction::Retry {
            strategy: RetryStrategy::RetryCleanupOnly,
            ..
        } => {
            PhaseReceiptStore::update_atomic(receipts, &identity, |store| {
                let current = store.plan_for_scope(scope)?;
                if plan_for_phase(&current, phase) != Some(action) {
                    return Err(ReceiptError::RecoveryPlan(
                        "close action changed while recording".into(),
                    ));
                }
                store.record_success(phase, attempt, phase.as_str(), evidence)
            })
            .map_err(|error| CloseError::caused_by(CLOSE_RECORD_FAILED, error))?;
            Ok("recorded")
        }
        PhaseAction::Blocked { .. } => Err(CloseError::reason(CLOSE_BLOCKED)),
        PhaseAction::Retry { strategy, .. } => Err(CloseError::reason(match strategy {
            RetryStrategy::RetryCurrentPhase | RetryStrategy::RestartFromPhase => {
                format!(
                    "close phase requires {} before it can be recorded",
                    retry_strategy_name(*strategy)
                )
            }
            RetryStrategy::RequireSuccessor | RetryStrategy::Block => {
                format!(
                    "close phase recovery strategy is not executable: {}",
                    retry_strategy_name(*strategy)
                )
            }
            RetryStrategy::RetryCleanupOnly => {
                "close phase recovery strategy is not executable: retry_cleanup_only".to_owned()
            }
        })),
    }
}

fn retry_strategy_name(strategy: cockpit_release::recovery::RetryStrategy) -> &'static str {
    use cockpit_release::recovery::RetryStrategy;
    match strategy {
        RetryStrategy::RetryCurrentPhase => "retry_current_phase",
        RetryStrategy::RetryCleanupOnly => "retry_cleanup_only",
        RetryStrategy::RestartFromPhase => "restart_from_phase",
        RetryStrategy::RequireSuccessor => "require_successor",
        RetryStrategy::Block => "block",
    }
}
