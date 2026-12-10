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
            "nextAction": "Use --observe to confirm provider state. This adapter cannot close against an exact head; use the hosted review page if closure is needed.",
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
    let (result, recorded) = execute_closeout(
        &observer,
        old,
        successor,
        None,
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
        ClosedObservedWithoutAcknowledgement => {
            "The host reports the review closed, but this request was not acknowledged. Do not reissue it."
        }
        ExactHeadUnsupported => {
            "No close was requested. The built-in adapter cannot enforce an exact head when closing. Review the original PR/MR on its hosted page, and use --observe to refresh the result without sending a close."
        }
        ApprovedHeadUnavailable => {
            "No close was requested because no independently approved head was bound. Use the hosted review page and refresh with --observe."
        }
        AcknowledgedNeedsObservation
        | CloseUnconfirmed
        | RefreshWithoutReissuing
        | CheckProviderState => {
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
        "providerGuarantee": "The built-in adapter is observation-only. A task grant and fresh observations cannot make an unconditioned close safe.",
    }))
}

pub fn withdraw(
    repo: &Path,
    id: &str,
    apply: bool,
    confirm_url: Option<&str>,
    expected_head: Option<&str>,
    reason: Option<&str>,
) -> Result<Value> {
    use cockpit_agent::superseded_review::{ReviewCloseBasis, execute_review_closeout};
    use cockpit_repository::superseded_review::{
        archived_review_withdrawal_has_attempt, claim_archived_review_withdrawal,
        plan_archived_review_withdrawal, record_archived_review_withdrawal_observation,
    };
    let Some(plan) = plan_archived_review_withdrawal(repo, id)? else {
        return Ok(json!({
            "outcome": "no_remote_operation",
            "nextAction": "Review the archive, existing replacement or closure, and the configured Git fetch target. No hosted review was changed."
        }));
    };
    let target = plan.target();
    let observer = HostedReviewCli::read_only(repo, target);
    if !apply {
        let observation = observer
            .observe(target)
            .filter(|value| &value.target == target);
        let state = observation
            .as_ref()
            .map_or(ReviewState::Unknown, |value| value.state);
        let existing_attempt = if state == ReviewState::Open {
            archived_review_withdrawal_has_attempt(repo, &plan).ok()
        } else {
            None
        };
        let record = match observation
            .as_ref()
            .filter(|_| matches!(state, ReviewState::Closed | ReviewState::Merged))
        {
            Some(value) => match record_archived_review_withdrawal_observation(
                repo,
                &plan,
                &value.target,
                value.state,
                &value.head,
            ) {
                Ok(true) => ObservationRecord::Recorded,
                Ok(false) => ObservationRecord::NotRecorded,
                Err(_) => ObservationRecord::JournalUnavailable,
            },
            None => ObservationRecord::NotRecorded,
        };
        return Ok(json!({
            "plan": plan,
            "outcome": "plan_only",
            "providerState": state,
            "providerHead": observation.as_ref().map(|value| value.head.as_str()),
            "terminalObservationRecorded": record == ObservationRecord::Recorded,
            "terminalObservationRecordStatus": record,
            "nextAction": withdrawal_observation_next_action(state, existing_attempt, record),
        }));
    }
    let head = expected_head.context("The exact provider head is required.")?;
    let reason = reason.context("An explicit withdrawal reason is required.")?;
    if confirm_url != Some(target.url()) || reason.trim().is_empty() || reason.len() > 512 {
        return Ok(json!({
            "outcome": "scope_mismatch",
            "nextAction": "Use the exact review URL from the plan and give a brief withdrawal reason. No close was requested."
        }));
    }
    let (result, journal) = execute_review_closeout(
        &observer,
        target,
        ReviewCloseBasis::Withdrawn,
        Some(head),
        || {
            Ok::<_, cockpit_repository::ObserverError>(
                observer.withdrawal_actor(head, plan.base_branch()),
            )
        },
        |actor, observed| {
            if head != observed {
                return Ok(CloseClaim::AuthorizationDenied);
            }
            claim_archived_review_withdrawal(repo, &plan, head, *actor, reason).map(|claim| {
                match claim {
                    SupersededReviewClaim::Acquired => CloseClaim::Acquired,
                    SupersededReviewClaim::ExistingOrUncertain => CloseClaim::ExistingOrUncertain,
                }
            })
        },
        |observed| {
            record_archived_review_withdrawal_observation(
                repo,
                &plan,
                &observed.target,
                observed.state,
                &observed.head,
            )
        },
    );
    use CloseOnlyResult::*;
    let next_action = match result {
        ClosedNow | AlreadyClosed if journal == ObservationRecord::JournalUnavailable => {
            "The host confirmed closure but the local record could not be saved. Refresh the plan to recover the observation without reissuing the close."
        }
        ClosedNow | AlreadyClosed => {
            "The host reports the review closed. The archive and branch are unchanged."
        }
        AlreadyMerged => {
            "The review is already merged. Continue its normal merged-review workflow."
        }
        AuthorizationDenied | AuthorizationUnavailable => {
            "No close was requested. Verify the authenticated provider author and refresh the exact project, base and head."
        }
        ExactHeadUnsupported => {
            "No close was requested. The provider cannot enforce an exact head when closing. If you choose to withdraw, review and close the item on the provider page, then refresh the plan."
        }
        JournalUnavailable => {
            "No close was requested. Restore access to the local Git record before checking again."
        }
        _ => {
            "Refresh the same read-only plan. Never resend a close merely because its first result is unknown."
        }
    };
    Ok(
        json!({"plan":plan,"outcome":result,"terminalObservationRecordStatus":journal,"nextAction":next_action}),
    )
}

fn withdrawal_observation_next_action(
    state: ReviewState,
    existing_attempt: Option<bool>,
    record: ObservationRecord,
) -> &'static str {
    match state {
        ReviewState::Closed if record == ObservationRecord::JournalUnavailable => {
            "The host reports the review closed, but the local observation could not be saved. Refresh without applying; no further close is needed."
        }
        ReviewState::Closed => "The host reports the review closed. No further close is needed.",
        ReviewState::Merged => {
            "The host reports the review merged. Continue its normal merged-review workflow; do not request a close."
        }
        ReviewState::Unknown => {
            "The provider state is unknown. Refresh without applying; do not request a close until the current state is known."
        }
        ReviewState::Open if existing_attempt == Some(false) => {
            "The provider cannot enforce an exact head when closing. If you choose to withdraw, review and close the item on the provider page, then refresh this plan without applying."
        }
        ReviewState::Open => {
            "A prior attempt may exist. Keep tracking this review without applying; if it remains open, inspect the provider record for the original request."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn withdrawal_refresh_only_offers_apply_for_a_confirmed_open_review_without_an_attempt() {
        use ObservationRecord::{JournalUnavailable, NotRecorded, Recorded};
        use ReviewState::{Closed, Merged, Open, Unknown};
        for record in [Recorded, NotRecorded, JournalUnavailable] {
            assert!(
                withdrawal_observation_next_action(Closed, None, record)
                    .contains("further close is needed")
            );
            assert!(
                withdrawal_observation_next_action(Merged, None, record)
                    .contains("normal merged-review workflow")
            );
            assert!(
                withdrawal_observation_next_action(Unknown, None, record)
                    .contains("Refresh without applying")
            );
        }
        assert!(
            withdrawal_observation_next_action(Open, Some(false), NotRecorded)
                .contains("cannot enforce an exact head")
        );
        for attempt in [Some(true), None] {
            assert!(
                withdrawal_observation_next_action(Open, attempt, NotRecorded)
                    .contains("without applying")
            );
        }
    }
}
