use super::{ConfiguredObjectPolicySession, configured_policy_session::LocalPolicyObservation};
use crate::{ObserverError, governance::effective_project_rule::ConfiguredRuleReviewBase};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::Effect,
        object_execution::{ScopeRuleDecision, evaluate_registered_scope_rule},
        project_rule_draft::{ProjectRuleEffect, ProjectRuleSelector},
    },
};
use cockpit_protocol::{Contract, TaskAuthorizationPolicy};
use std::path::Path;

struct RegisteredScopeOperation {
    wire: &'static str,
    effect: Effect,
    selector: fn() -> ProjectRuleSelector,
}

fn configured_publication_selector() -> ProjectRuleSelector {
    ProjectRuleSelector::new(
        ProjectRuleEffect::Publish,
        "repository-revision".parse().expect("built-in target"),
        Some("configured-branch".parse().expect("built-in destination")),
    )
    .expect("registered publish selector")
}

const PROTECTED_SCOPE_OPERATIONS: &[RegisteredScopeOperation] = &[RegisteredScopeOperation {
    wire: "publish_branch",
    effect: Effect::Publish,
    selector: configured_publication_selector,
}];

pub(crate) struct ScopeRuleObservation<'a>(LocalPolicyObservation<'a>);

impl ScopeRuleObservation<'_> {
    pub(crate) fn identity(&self) -> &Digest {
        self.0.identity()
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
        .and_then(|(repo, policy)| policy.observe_scope_rule(root, &repo));
    let Some(observed) = observed else {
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
        ScopeRuleDecision::Compatible => return Ok(Some(ScopeRuleObservation(observed))),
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
