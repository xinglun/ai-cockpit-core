use super::{
    ConfiguredObjectPolicySession, ObjectRuleEnrollmentState,
    configured_policy_session::{LocalPolicyObservation, exact_project_rule_enrollment},
};
use crate::{ObserverError, governance::effective_project_rule::ConfiguredRuleReviewBase};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, GovernanceAction},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{ScopeRuleDecision, evaluate_registered_scope_rule},
        project_rule_draft::ProjectRuleSelector,
    },
};
use cockpit_protocol::{Contract, TaskAuthorizationPolicy};
use std::path::Path;

struct RegisteredScopeOperation {
    wire: &'static str,
    effect: Effect,
    selector: fn() -> ProjectRuleSelector,
}

const PROTECTED_SCOPE_OPERATIONS: &[RegisteredScopeOperation] = &[RegisteredScopeOperation {
    wire: "publish_branch",
    effect: Effect::Publish,
    selector: ProjectRuleSelector::configured_publication,
}];

pub(crate) struct ScopeRuleObservation<'a> {
    _observation: LocalPolicyObservation<'a>,
    authority_binding: Digest,
}

impl ScopeRuleObservation<'_> {
    pub(crate) fn identity(&self) -> &Digest {
        &self.authority_binding
    }
}

pub(crate) fn check_contract_scope<'a>(
    root: &Path,
    contract: &Contract,
    policy: Option<&'a ConfiguredObjectPolicySession>,
    preflight: bool,
) -> Result<Option<ScopeRuleObservation<'a>>, ObserverError> {
    let requested = contract.requested_operation.as_deref();
    let explicit = contract.operation.as_deref();
    let registered_operation = registered(requested).or_else(|| registered(explicit));
    let Some(entry) = registered_operation else {
        return Ok(None);
    };
    if requested
        .zip(explicit)
        .is_some_and(|(intent, operation)| intent != operation)
    {
        return Err(scope_error(
            root,
            entry.wire,
            "protected_scope_builtin_conflict: explicit Contract operation disagrees with the requested protected deliverable",
        ));
    }
    let intent = contract
        .task_authorization_policy()
        .map_err(|error| scope_error(root, entry.wire, &error))?;
    check_declared_scope(
        root,
        &contract.repository_id,
        Some(entry.wire),
        intent.as_ref(),
        policy,
        preflight,
    )
}

pub(crate) fn check_projected_scope<'a>(
    root: &Path,
    contract: &serde_json::Value,
    policy: Option<&'a ConfiguredObjectPolicySession>,
) -> Result<Option<ScopeRuleObservation<'a>>, ObserverError> {
    let operation = registered(contract["requestedOperation"].as_str())
        .or_else(|| registered(contract["operation"].as_str()));
    let Some(entry) = operation else {
        return Ok(None);
    };
    let typed = serde_json::from_value::<Contract>(contract.clone())
        .map_err(|e| scope_error(root, entry.wire, &e.to_string()))?;
    check_contract_scope(root, &typed, policy, false)
}

pub(crate) fn check_declared_scope<'a>(
    root: &Path,
    repository: &str,
    operation: Option<&str>,
    task: Option<&TaskAuthorizationPolicy>,
    policy: Option<&'a ConfiguredObjectPolicySession>,
    preflight: bool,
) -> Result<Option<ScopeRuleObservation<'a>>, ObserverError> {
    let Some(entry) = registered(operation) else {
        return Ok(None);
    };
    // The shipped entries have no synchronized session. An ordinary Contract
    // publishes through the managed branch publication, so it is reviewed
    // against the same current rules that entry enforces.
    if policy.is_none() && task.is_none() {
        let refusal = crate::governance::branch_publication::current_publication_rule(root)
            .map(|rule| rule.refuses_contract())
            .unwrap_or_else(Some);
        return match refusal {
            None => Ok(None),
            Some(reason) => Err(scope_error(root, entry.wire, reason)),
        };
    }
    let target = task
        .filter(|task| task.allowed_actions.iter().any(|action| action == entry.wire))
        .and_then(|task| task.public_target.as_ref())
        .filter(|target| target.provider == "git"
            && target.repository.parse::<Digest>().is_ok()
            && target.base_branch.starts_with("refs/heads/"))
        .ok_or_else(|| scope_error(root, entry.wire, "protected_scope_builtin_conflict: declare the existing typed operation and exact configured destination"))?;
    let observed = repository
        .parse::<Digest>()
        .ok()
        .zip(policy)
        .and_then(|(repo, policy)| {
            let trusted = policy.current_scope_authority()?;
            let observed = policy.observe_scope_rule(root, &repo)?;
            let observed_digest = match observed.base() {
                ConfiguredRuleReviewBase::Current { rules_digest, .. } => Some(rules_digest),
                ConfiguredRuleReviewBase::NoProjectRules { .. } => None,
            };
            if entry.effect.assess(trusted.host).action() != GovernanceAction::CheckAtCommit
                || (observed_digest.is_some() && !trusted.host.can_enable_project_rules())
                || !exact_project_rule_enrollment!(
                    Some(trusted.enrollment),
                    &repo,
                    observed.endpoint(),
                    observed.reference(),
                    &trusted.live_rules.authority,
                    observed_digest,
                    trusted.live_rules.effective_project_rule.as_ref(),
                    |left: &Digest, right: &Digest| left == right,
                    |left: &str, right: &str| left == right,
                    |left: &RuleAuthorityVersion, right: &RuleAuthorityVersion| left
                        .matches_current(right)
                )
            {
                return None;
            }
            let authority_binding = serde_json::to_vec(&(
                "cockpit-registered-scope-authority-v1",
                observed.identity(),
                &trusted.live_rules.product_policy,
                trusted.live_rules.authority.epoch,
                &trusted.live_rules.authority.snapshot,
                &trusted.live_rules.effective_project_rule,
            ))
            .ok()
            .map(|bytes| Digest::sha256_bytes(&bytes))?;
            Some((observed, authority_binding))
        });
    let Some((observed, authority_binding)) = observed else {
        return Err(scope_error(
            root,
            entry.wire,
            "protected_scope_policy_unavailable: synchronize the approved project rules in the managed Runtime; no action was authorized",
        ));
    };
    let project = match observed.base() {
        ConfiguredRuleReviewBase::Current { rules, .. } => Some(rules),
        ConfiguredRuleReviewBase::NoProjectRules { .. } => None,
    };
    let decision = evaluate_registered_scope_rule(
        entry.effect,
        &(entry.selector)(),
        observed.matches_configured_publication(target),
        Some(project),
        preflight,
    );
    let reason = match decision {
        ScopeRuleDecision::Compatible => {
            return Ok(Some(ScopeRuleObservation {
                _observation: observed,
                authority_binding,
            }));
        }
        ScopeRuleDecision::BuiltInConflict => {
            "protected_scope_builtin_conflict: choose the exact configured protected destination"
        }
        ScopeRuleDecision::PolicyUnavailable => {
            "protected_scope_policy_unavailable: no verified synchronized rule source"
        }
        ScopeRuleDecision::ProjectDenied => {
            "protected_scope_project_rule_denied: narrow the Scope or choose an allowed operation; approval cannot override the rule"
        }
        ScopeRuleDecision::ProjectReviewRequired => {
            "protected_scope_project_review_required: the exact protected operation requires a current rule review"
        }
    };
    Err(scope_error(root, entry.wire, reason))
}

fn registered(operation: Option<&str>) -> Option<&'static RegisteredScopeOperation> {
    PROTECTED_SCOPE_OPERATIONS
        .iter()
        .find(|entry| Some(entry.wire) == operation)
}

fn scope_error(root: &Path, operation: &str, reason: &str) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/work-items/active"),
        message: format!("{reason} ({operation})"),
    }
}
