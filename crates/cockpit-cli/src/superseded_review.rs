use anyhow::{Context, Result};
use cockpit_agent::{
    hosted_review_api::HostedReviewCli,
    superseded_review::{
        CloseClaim, CloseOnlyHost, CloseOnlyResult, ObservationRecord, execute_closeout,
    },
};
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller, superseded_review::ReviewState};
use cockpit_repository::superseded_review::{
    ReviewPlanReason, SupersededReviewClaim, authorize_superseded_review_close,
    claim_superseded_review_attempt, record_superseded_review_observation, superseded_review_plan,
};
use serde_json::{Value, json};
use std::path::Path;

pub fn run(
    repo: &Path,
    id: &str,
    observe: bool,
    close: bool,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> Result<Value> {
    let plan = superseded_review_plan(repo, id).context("read superseded review closeout plan")?;
    let Some((old, successor)) = plan.targets() else {
        let next = match plan.reason() {
            ReviewPlanReason::ReplacementNotRecorded => {
                "Leave the original review unchanged until a successor is recorded."
            }
            ReviewPlanReason::ReplacementRecordInvalid
            | ReviewPlanReason::ReplacementObservationUnavailable => {
                "Inspect the existing replacement evidence and refresh the plan; do not recreate or overwrite its records."
            }
            ReviewPlanReason::ProviderContextMissing => {
                "Complete the normal provider binding for each Work Item, then refresh the plan."
            }
            ReviewPlanReason::HostNotSupported => {
                "Continue the Work Item. Use the host’s normal review workflow if the old review needs to be closed."
            }
            ReviewPlanReason::DifferentOrIdenticalTarget => {
                "Leave both reviews unchanged; the successor must have a different review on the same repository and development base."
            }
            ReviewPlanReason::RemoteBindingUnavailable => {
                "Check that the recorded base remote resolves locally to exactly one fetch URL for the same host and repository. Then refresh the plan."
            }
            ReviewPlanReason::CheckProviderStatus => {
                "Refresh the plan; no exact provider target was available."
            }
        };
        return Ok(json!({
            "plan": plan,
            "outcome": "no_remote_operation",
            "nextAction": next,
        }));
    };
    if !observe && !close {
        return Ok(json!({
            "plan": plan,
            "outcome": "plan_only",
            "nextAction": "Use --observe to confirm provider state. Closing requires the owner-bound close_superseded_review grant on the replacement Work Item.",
        }));
    }
    let observer = HostedReviewCli::read_only(repo, old);
    if !close {
        let observation = observer.observe(old);
        let mut recorded = false;
        if let Some(value) = &observation {
            recorded = record_superseded_review_observation(
                repo,
                &plan,
                &value.target,
                value.state,
                &value.head,
            )?;
        }
        return Ok(json!({
            "plan": plan,
            "outcome": observation.as_ref().map(|value| value.state).unwrap_or(ReviewState::Unknown),
            "terminalObservationRecorded": recorded,
            "nextAction": "Keep an unconfirmed request in tracking and refresh with --observe. Do not send another close just because the first response was lost.",
        }));
    }
    let caller = caller.context("Closing requires a caller covered by an owner-bound task grant. Use --observe without a grant.")?;
    let client = HostedReviewCli::close_only(repo, old);
    let (result, recorded) = execute_closeout(
        &client,
        old,
        successor,
        || authorize_superseded_review_close(repo, &plan, runtime, caller),
        |grant, head| {
            claim_superseded_review_attempt(repo, grant, head).map(|claim| match claim {
                SupersededReviewClaim::Acquired => CloseClaim::Acquired,
                SupersededReviewClaim::ExistingOrUncertain => CloseClaim::ExistingOrUncertain,
            })
        },
        |value| {
            record_superseded_review_observation(
                repo,
                &plan,
                &value.target,
                value.state,
                &value.head,
            )
        },
    );
    use CloseOnlyResult::*;
    let next_action = match result {
        ClosedNow | AlreadyClosed | AlreadyMerged => {
            "No further close is needed. History and branches are retained."
        }
        CloseUnconfirmed | RefreshWithoutReissuing | CheckProviderState => {
            "Use --observe to refresh the same review without reissuing the close. If it remains open and you cannot verify the old request, use the provider's review page to resolve it."
        }
        ReplacementUnavailable => {
            "Confirm the recorded replacement is open or merged before reconsidering closure."
        }
        AuthorizationDenied => {
            "Leave the review open and obtain or refresh the exact owner-bound grant."
        }
        AuthorizationUnavailable => {
            "Refresh the closeout plan and inspect the authorization inputs before trying again."
        }
        JournalUnavailable => {
            "No close was issued by this attempt. Restore access to the local Git records, then use --observe."
        }
        ReviewedHeadChanged | ScopeMismatch => {
            "Stop; refresh the exact replacement plan and review the changed identity or head before reconsidering closure."
        }
    };
    Ok(json!({
        "plan": plan,
        "outcome": result,
        "terminalObservationRecorded": recorded == ObservationRecord::Recorded,
        "terminalObservationRecordStatus": recorded,
        "nextAction": if recorded == ObservationRecord::JournalUnavailable {
            "The provider confirmed the terminal state but the local record could not be saved. Restore access to the local Git records and use --observe; do not close again."
        } else { next_action },
        "providerGuarantee": "The host does not support an atomic head precondition for closing. The active grant covers the exact review; fresh observations do not make the close conditional on a commit.",
    }))
}
