use super::{
    DeclaredVerificationPreflightInput, DeclaredVerificationPurpose,
    QualifiedLocalRuleRefusal as Reason, QualifiedLocalRuleSubmission as Outcome,
    submit_configured_ordinary_project_rule,
};
use cockpit_core::governance::project_rule_draft::candidate_certificate::acceptance_cases::RULE_MAINTENANCE_EFFECT;
use cockpit_protocol::RuntimeContext;
use std::path::Path;

pub fn submit_configured_ordinary_project_rule_report(
    repo: &Path,
    work_item: &str,
    runtime: &RuntimeContext,
    caller_supplied: bool,
) -> serde_json::Value {
    if caller_supplied {
        return report_refusal(
            "ordinary_work_item_required",
            "Remove caller metadata; this entry does not admit delegated work.",
        );
    }
    if crate::validate_work_item_id(work_item).is_err() {
        return report_refusal(
            "invalid_work_item",
            "Select the active Work Item that owns the staged project rule.",
        );
    }
    let Ok(snapshot) = crate::verification_input_snapshot(repo, Some(work_item)) else {
        return report_refusal(
            "checkout_snapshot_unavailable",
            "Check the active Work Item and its linked checkout before proceeding.",
        );
    };
    match submit_configured_ordinary_project_rule(DeclaredVerificationPreflightInput {
        purpose: DeclaredVerificationPurpose::Execute,
        root: repo,
        work_item_id: work_item,
        runtime,
        snapshot: &snapshot,
        caller: None,
    }) {
        Outcome::Published(revision) => {
            serde_json::json!({
                "state":"published",
                "effect":RULE_MAINTENANCE_EFFECT,
                "ordinaryPublishAuthorityGranted":false,
                "revision":revision,
                "assurance":"managed_candidate_check_and_git_readback",
                "approvalAssurance":"self_declared",
                "independentApprovalVerified":false,
                "hostAccessControl":false,
                "projectRuleActivation":false,
                "projectRuleActivationStatus":"not_verified_by_this_route"
            })
        }
        Outcome::AwaitingApproval(pending) => serde_json::json!({
            "state":"awaiting_approval",
            "effect":RULE_MAINTENANCE_EFFECT,
            "reason":"rule_change_awaits_approval",
            "request":pending.request,
            "change":pending.change,
            "approvalAssurance":"self_declared",
            "independentApprovalVerified":false,
            "next":"Stop. Show this change to the person responsible for the project rules and wait for their instruction. Do not approve it yourself. They record their decision for this request with `work-item rule-change-decision`; after approval, submit the unchanged rule again.",
        }),
        Outcome::AwaitingObservation => report_refusal(
            "submission_outcome_unconfirmed",
            "Inspect the configured branch before taking further action. Do not resubmit while the outcome is unknown.",
        ),
        Outcome::Refused(reason) => {
            let (code, next) = match reason {
                Reason::CurrentAuthority(refusal) => {
                    ("ordinary_work_item_required", refusal.guidance())
                }
                Reason::MissingSubmissionScope => (
                    "ordinary_work_item_required",
                    "Use the active authorized ordinary Work Item for this rule; this entry does not admit delegated work.",
                ),
                Reason::BudgetExhausted => (
                    "publication_budget_exhausted",
                    "The approved parent already used its publication allowance.",
                ),
                Reason::BudgetOriginUnverified => (
                    "publication_budget_origin_unverified",
                    "Check the original approved plan and this Work Item's exact grant; no publication was attempted.",
                ),
                Reason::BudgetEffectUnavailable => (
                    "publication_budget_effect_unavailable",
                    "The plan was verified, but this runtime cannot execute a shared-budget publication.",
                ),
                Reason::ProjectCannotControlRuleMaintenance => (
                    "rule_maintenance_reserved",
                    "Remove the reserved rule-maintenance selector from the staged rule. Project rules can restrict ordinary publication, but only AI Cockpit can review and authorize rule maintenance.",
                ),
                Reason::CandidateGateUnavailable => (
                    "candidate_check_unavailable",
                    "Check the Work Item preflight, current configured branch and exact staged rule cases.",
                ),
                Reason::CurrentConfiguredTargetUnavailable | Reason::DestinationChanged => (
                    "configured_target_unavailable",
                    "Check the configured branch and its access. Supported destinations are an exact local Git path or canonical SSH with a trusted host key and an existing SSH agent.",
                ),
                Reason::LocalCommitUnavailable | Reason::NativeRuleCommitDeclined(_) => (
                    "local_commit_unavailable",
                    "Check the linked Work Item checkout, checkpoint and exact rule-only staged change.",
                ),
                Reason::FinalCommitUnverified => (
                    "final_commit_unverified",
                    "Inspect the local commit before attempting any further change.",
                ),
                Reason::ApprovalRecordUnavailable => (
                    "rule_approval_records_unavailable",
                    "Inspect the repository's rule approval records; do not publish without them.",
                ),
                Reason::RuleChangeRejected => (
                    "rule_change_rejected",
                    "This exact change was rejected. Do not retry it; change the rule only as the responsible person asks.",
                ),
                Reason::AttemptJournalUnavailable => (
                    "submission_journal_unavailable",
                    "Inspect the Work Item's submission records; do not bypass the attempt journal.",
                ),
            };
            report_refusal(code, next)
        }
    }
}

fn report_refusal(code: &str, next: &str) -> serde_json::Value {
    serde_json::json!({"state":"blocked","effect":RULE_MAINTENANCE_EFFECT,"reason":code,"next":next})
}
