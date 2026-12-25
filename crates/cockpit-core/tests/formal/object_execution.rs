use vstd::prelude::*;

#[path = "../formal_support/object_selector_model.rs"]
mod selector_model;
use selector_model::{
    ProjectRule, ProjectRuleEffect, ProjectRuleRestriction, ProjectRuleSelector,
    exact_project_restriction, restriction_from,
};

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/project_rule_draft/candidate_certificate_rule.rs"]
mod effect_rule;
use effect_rule::protected_rule_effect;

#[path = "../../src/governance/governance_assurance/rule.rs"]
mod host_rule;
use host_rule::{effect_protection, host_assurance, host_project_rules_enabled, project_rule_enablement,
    protected_commit_check, strong_path};

#[path = "../../src/governance/object_execution/rule.rs"]
mod rule;
#[path = "../../src/governance/governance_rule_change/rule.rs"]
mod authority_rule;
use authority_rule::{exact_rule_authority_lineage, same_rule_authority};
use rule::{
    exact_object_execution_binding, exact_object_execution_rule_binding,
    object_execution_authority_decision, object_execution_early_decision,
    object_execution_early_typed, object_execution_exact_decision, project_rule_readback, typed_project_rule_readback,
};

#[cfg(any(cockpit_verus_negative, cockpit_verus_negative_object_rule_readback,
    cockpit_verus_negative_object_binding_digest_suffix, cockpit_verus_negative_object_rule_digest_suffix))]
macro_rules! exact_binding_fixture {
    () => {
        ObjectExecutionBinding {
            repository: "sha256:0000000000000000000000000000000000000000000000000000000000000001", work_item: "sha256:0000000000000000000000000000000000000000000000000000000000000002", actor: "sha256:0000000000000000000000000000000000000000000000000000000000000003", attempt: 4, scope: "sha256:0000000000000000000000000000000000000000000000000000000000000005", effect: Effect::Export,
            operation: "sha256:0000000000000000000000000000000000000000000000000000000000000006", object: "sha256:0000000000000000000000000000000000000000000000000000000000000007", destination: Some(ObjectExecutionDestination::Endpoint("sha256:0000000000000000000000000000000000000000000000000000000000000008")),
        }
    };
}

#[cfg(any(cockpit_verus_negative, cockpit_verus_negative_object_binding_digest_suffix,
    cockpit_verus_negative_object_rule_digest_suffix))]
macro_rules! exact_rule_fixture {
    () => {
        ObjectExecutionRuleBinding { product_policy: "sha256:0000000000000000000000000000000000000000000000000000000000000001", effective_project_rule: None,
            authority: RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000002" } }
    };
}

#[cfg(any(cockpit_verus_negative, cockpit_verus_negative_object_rule_readback,
    cockpit_verus_negative_object_binding_digest_suffix, cockpit_verus_negative_object_rule_digest_suffix))]
macro_rules! current_authority_fixture {
    ($admitted:expr, $reviewed:expr, $current:expr, $restriction:expr) => {
        ObjectExecutionAuthority::Current {
            admitted: $admitted, reviewed_rules: $reviewed, live_rules: $current,
            project_rules: $restriction,
        }
    };
}

verus! {
    enum Refusal {
        ReferenceDoesNotAuthorize, UnknownEffect, EnforcementUnavailable, AuthenticatedTaskRequired,
        DestinationRequired, AuthorityWithdrawn, AuthorityUnverified, BindingMismatch,
        RuleVersionChanged, PolicyDenied, PolicyReviewRequired, PolicyUnverified,
    }
    enum ObjectExecutionDecision { ContinueIndependent, PermitExact, Blocked(Refusal) }
    enum ObjectExecutionOrigin { AuthenticatedTask, NoTask, UntrustedReference }
    #[derive(Clone, Copy)]
    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }
    enum GovernanceAction { ContinueIndependent, CheckAtCommit, PauseProtectedAction }
    #[derive(Clone, Copy)]
    enum ExecutionPath { Enforced, Audited, Unmanaged }
    #[derive(Clone, Copy)]
    enum RuleAuthority { BuiltIn, Enforced, Audited, Unverified }
    #[derive(Clone, Copy)]
    enum HostEvidence { Current { execution: ExecutionPath, rule_authority: RuleAuthority }, Unverified }
    enum Assurance { Enforced, Detection, Unsupported }

    spec fn host_rules_current(host: HostEvidence) -> bool {
        matches!(host, HostEvidence::Current { execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced })
    }

    impl HostEvidence {
        fn can_enable_project_rules(self) -> (enabled: bool)
            ensures enabled == host_rules_current(self),
        { host_project_rules_enabled!(self) }
    }

    spec fn protected_host_current(host: HostEvidence) -> bool {
        matches!(host, HostEvidence::Current { execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::BuiltIn | RuleAuthority::Enforced })
    }

    spec fn effect_action_spec(effect: Effect, host: HostEvidence) -> GovernanceAction {
        if effect == Effect::Independent {
            GovernanceAction::ContinueIndependent
        } else if effect != Effect::Unknown && protected_host_current(host) {
            GovernanceAction::CheckAtCommit
        } else {
            GovernanceAction::PauseProtectedAction
        }
    }

    fn observed_effect_action(effect: Effect, host: HostEvidence) -> (action: GovernanceAction)
        ensures action == effect_action_spec(effect, host),
    {
        let (_, action) = effect_protection!(effect, host_assurance!(host));
        action
    }
    enum ObjectExecutionDestination<'a> { Repository(&'a str), Endpoint(&'a str) }
    struct ObjectExecutionBinding<'a> {
        repository: &'a str, work_item: &'a str, actor: &'a str, attempt: u128, scope: &'a str,
        effect: Effect, operation: &'a str, object: &'a str, destination: Option<ObjectExecutionDestination<'a>>,
    }
    struct RuleAuthorityVersion<'a> { epoch: u64, snapshot: &'a str }
    struct ObjectExecutionRuleBinding<'a> {
        product_policy: &'a str, effective_project_rule: Option<&'a str>, authority: RuleAuthorityVersion<'a>,
    }
    enum ObjectExecutionAuthority<'a> {
        Current {
            admitted: &'a ObjectExecutionBinding<'a>,
            reviewed_rules: &'a ObjectExecutionRuleBinding<'a>,
            live_rules: &'a ObjectExecutionRuleBinding<'a>,
            project_rules: ObjectExecutionProjectRules<'a>,
        },
        Withdrawn,
        Unverified,
    }

    use ProjectRuleRestriction::*;
    use Refusal::*;
    use ObjectExecutionDecision::*;

    fn only_managed_current_protected_paths_reach_binding_check(
        origin: ObjectExecutionOrigin, effect: Effect, host: HostEvidence,
        destination: Option<&ObjectExecutionDestination>,
    ) -> (early: Option<ObjectExecutionDecision>)
        ensures early == if origin == ObjectExecutionOrigin::UntrustedReference {
            Some(Blocked(ReferenceDoesNotAuthorize))
        } else if effect == Effect::Independent {
            Some(ContinueIndependent)
        } else if effect == Effect::Unknown {
            Some(Blocked(UnknownEffect))
        } else if effect_action_spec(effect, host) != GovernanceAction::CheckAtCommit {
            Some(Blocked(EnforcementUnavailable))
        } else if origin != ObjectExecutionOrigin::AuthenticatedTask {
            Some(Blocked(AuthenticatedTaskRequired))
        } else if (effect == Effect::Export || effect == Effect::Publish) && destination.is_none() {
            Some(Blocked(DestinationRequired))
        } else {
            None
        },
    {
        object_execution_early_typed!(origin, effect, observed_effect_action(effect, host), destination)
    }

    spec fn same_optional_digest(left: Option<&str>, right: Option<&str>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => left@ == right@,
            _ => false,
        }
    }

    spec fn same_object_destination(
        left: Option<ObjectExecutionDestination>, right: Option<ObjectExecutionDestination>,
    ) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(ObjectExecutionDestination::Repository(left)), Some(ObjectExecutionDestination::Repository(right)))
            | (Some(ObjectExecutionDestination::Endpoint(left)), Some(ObjectExecutionDestination::Endpoint(right))) =>
                left@ == right@,
            _ => false,
        }
    }

    spec fn same_object_binding(admitted: &ObjectExecutionBinding, actual: &ObjectExecutionBinding) -> bool {
        admitted.repository@ == actual.repository@ && admitted.work_item@ == actual.work_item@
            && admitted.actor@ == actual.actor@ && admitted.attempt == actual.attempt
            && admitted.scope@ == actual.scope@ && admitted.effect == actual.effect
            && admitted.operation@ == actual.operation@ && admitted.object@ == actual.object@
            && same_object_destination(admitted.destination, actual.destination)
    }

    spec fn same_object_rule_binding(reviewed: &ObjectExecutionRuleBinding, live: &ObjectExecutionRuleBinding) -> bool {
        reviewed.product_policy@ == live.product_policy@
            && same_optional_digest(reviewed.effective_project_rule, live.effective_project_rule)
            && reviewed.authority.epoch != 0 && reviewed.authority.epoch == live.authority.epoch
            && reviewed.authority.snapshot@ == live.authority.snapshot@
    }

    fn exact_current_effect_and_review_must_agree(
        actual: &ObjectExecutionBinding, authority: ObjectExecutionAuthority, host: HostEvidence,
    ) -> (decision: ObjectExecutionDecision)
        ensures decision == match authority {
            ObjectExecutionAuthority::Withdrawn => Blocked(AuthorityWithdrawn),
            ObjectExecutionAuthority::Unverified => Blocked(AuthorityUnverified),
            ObjectExecutionAuthority::Current { admitted, reviewed_rules, live_rules, project_rules } => {
                if !same_object_binding(admitted, actual) {
                    Blocked(BindingMismatch)
                } else if !same_object_rule_binding(reviewed_rules, live_rules) {
                    Blocked(RuleVersionChanged)
                } else {
                    match exact_readback_spec(project_rules, live_rules.effective_project_rule,
                        host, protected_effect_spec(actual.effect)) {
                        Err(_) => Blocked(PolicyUnverified),
                        Ok(Some(Deny)) => Blocked(PolicyDenied),
                        Ok(Some(RequireReview)) => Blocked(PolicyReviewRequired),
                        Ok(None) => PermitExact,
                    }
                }
            },
        },
        decision != ContinueIndependent,
    {
        object_execution_authority_decision!(authority, actual, host, actual.effect)
    }

    spec fn protected_effect_spec(effect: Effect) -> Option<ProjectRuleEffect> {
        match effect {
            Effect::ReadProtected => Some(ProjectRuleEffect::ReadProtected),
            Effect::Write => Some(ProjectRuleEffect::Write),
            Effect::Export => Some(ProjectRuleEffect::Export),
            Effect::Publish => Some(ProjectRuleEffect::Publish),
            Effect::Delete => Some(ProjectRuleEffect::Delete),
            _ => None,
        }
    }

    fn protected_effect(effect: Effect) -> (selected: Option<ProjectRuleEffect>)
        ensures selected == protected_effect_spec(effect),
    {
        protected_rule_effect!(effect)
    }

    enum ObjectExecutionProjectRules<'a> {
        VerifiedAbsent,
        Current { digest: &'a &'a str, rules: &'a [ProjectRule<'a>], selector: &'a ProjectRuleSelector<'a> },
        Unavailable,
    }

    spec fn exact_readback_spec(
        evidence: ObjectExecutionProjectRules, configured: Option<&str>, host: HostEvidence,
        effect: Option<ProjectRuleEffect>,
    ) -> Result<Option<ProjectRuleRestriction>, ()> {
        match evidence {
            ObjectExecutionProjectRules::VerifiedAbsent =>
                if configured.is_none() { Ok(None) } else { Err(()) },
            ObjectExecutionProjectRules::Current { digest, rules, selector } =>
                if host_rules_current(host) && same_optional_digest(configured, Some(*digest)) && effect == Some(selector.effect) {
                    Ok(restriction_from(rules@, *selector, 0))
                } else { Err(()) },
            ObjectExecutionProjectRules::Unavailable => Err(()),
        }
    }

    fn effective_rule_readback_requires_exact_current_evidence(
        evidence: ObjectExecutionProjectRules, configured: Option<&&str>, host: HostEvidence,
        effect: Option<ProjectRuleEffect>,
    ) -> (readback: Result<Option<ProjectRuleRestriction>, ()>)
        ensures readback == exact_readback_spec(evidence, match configured {
            Some(value) => Some(*value), None => None,
        }, host, effect),
    {
        typed_project_rule_readback!(evidence, configured, host, effect, ())
    }

    fn project_restriction(
        host: HostEvidence, current: &ObjectExecutionRuleBinding, effect: Effect,
        evidence: ObjectExecutionProjectRules,
    ) -> (readback: Result<Option<ProjectRuleRestriction>, ()>)
        ensures readback == exact_readback_spec(evidence, current.effective_project_rule,
            host, protected_effect_spec(effect)),
    {
        effective_rule_readback_requires_exact_current_evidence(
            evidence, current.effective_project_rule.as_ref(), host, protected_effect(effect))
    }

    #[cfg(cockpit_verus_negative_object_rule_readback)]
    fn stale_or_unverified_readback_cannot_clear_project_restriction() {
        let actual = exact_binding_fixture!();
        let host = HostEvidence::Current { execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced };
        let rules = ObjectExecutionRuleBinding {
            product_policy: "sha256:0000000000000000000000000000000000000000000000000000000000000001", effective_project_rule: Some("sha256:0000000000000000000000000000000000000000000000000000000000000001"),
            authority: RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000002" },
        };
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-a") };
        let wrong_effect = ProjectRuleSelector { effect: ProjectRuleEffect::Publish, target: "resource-a", destination: Some("receiver-a") };
        let actual_rules = [ProjectRule { selector, restriction: Deny }];
        let absent = ObjectExecutionProjectRules::VerifiedAbsent;
        let stale = ObjectExecutionProjectRules::Current { digest: &"sha256:0000000000000000000000000000000000000000000000000000000000000002", rules: &actual_rules, selector: &selector };
        let effect = ObjectExecutionProjectRules::Current { digest: &"sha256:0000000000000000000000000000000000000000000000000000000000000001", rules: &actual_rules, selector: &wrong_effect };
        let host_unavailable = ObjectExecutionProjectRules::Current { digest: &"sha256:0000000000000000000000000000000000000000000000000000000000000001", rules: &actual_rules, selector: &selector };
        let unavailable = ObjectExecutionProjectRules::Unavailable;
        let exact_denied = ObjectExecutionProjectRules::Current { digest: &"sha256:0000000000000000000000000000000000000000000000000000000000000001", rules: &actual_rules, selector: &selector };
        let admits = matches!(exact_current_effect_and_review_must_agree(
                &actual, current_authority_fixture!(&actual, &rules, &rules, absent), host), PermitExact)
            || matches!(exact_current_effect_and_review_must_agree(
                &actual, current_authority_fixture!(&actual, &rules, &rules, stale), host), PermitExact)
            || matches!(exact_current_effect_and_review_must_agree(
                &actual, current_authority_fixture!(&actual, &rules, &rules, effect), host), PermitExact)
            || matches!(exact_current_effect_and_review_must_agree(
                &actual, current_authority_fixture!(&actual, &rules, &rules, host_unavailable), HostEvidence::Current {
                    execution: ExecutionPath::Enforced, rule_authority: RuleAuthority::BuiltIn }), PermitExact)
            || matches!(exact_current_effect_and_review_must_agree(
                &actual, current_authority_fixture!(&actual, &rules, &rules, unavailable), host), PermitExact)
            || matches!(exact_current_effect_and_review_must_agree(
                &actual, current_authority_fixture!(&actual, &rules, &rules, exact_denied), host), PermitExact);
        proof {
            assert(!admits);
            assert(admits);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn reference_or_stale_rule_cannot_authorize_a_protected_execution() {
        let host = HostEvidence::Current { execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced };
        let early = only_managed_current_protected_paths_reach_binding_check(
            ObjectExecutionOrigin::UntrustedReference, Effect::Export, host,
            Some(&ObjectExecutionDestination::Endpoint("sha256:0000000000000000000000000000000000000000000000000000000000000008")),
        );
        let actual = exact_binding_fixture!();
        let rules = exact_rule_fixture!();
        let changed = ObjectExecutionRuleBinding { product_policy: "sha256:0000000000000000000000000000000000000000000000000000000000000003", effective_project_rule: None,
            authority: RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000002" } };
        let stale = exact_current_effect_and_review_must_agree(
            &actual, current_authority_fixture!(&actual, &rules, &changed, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let unknown = exact_current_effect_and_review_must_agree(
            &actual, current_authority_fixture!(&actual, &rules, &rules, ObjectExecutionProjectRules::Unavailable), host);
        let configured = ObjectExecutionRuleBinding {
            product_policy: "sha256:0000000000000000000000000000000000000000000000000000000000000001", effective_project_rule: Some("sha256:0000000000000000000000000000000000000000000000000000000000000001"),
            authority: RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000002" },
        };
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-a") };
        let deny_rules = [ProjectRule { selector, restriction: Deny }];
        let review_rules = [ProjectRule { selector, restriction: RequireReview }];
        let denied = exact_current_effect_and_review_must_agree(
            &actual, current_authority_fixture!(&actual, &configured, &configured,
                ObjectExecutionProjectRules::Current { digest: &"sha256:0000000000000000000000000000000000000000000000000000000000000001", rules: &deny_rules, selector: &selector }), host);
        let requires_review = exact_current_effect_and_review_must_agree(
            &actual, current_authority_fixture!(&actual, &configured, &configured,
                ObjectExecutionProjectRules::Current { digest: &"sha256:0000000000000000000000000000000000000000000000000000000000000001", rules: &review_rules, selector: &selector }), host);
        let admitted = early.is_none() || matches!(stale, PermitExact)
            || matches!(unknown, PermitExact) || matches!(denied, PermitExact)
            || matches!(requires_review, PermitExact);
        proof {
            assert(!admitted);
            assert(admitted);
        }
    }
    #[cfg(cockpit_verus_negative_object_binding_digest_suffix)]
    fn any_changed_object_binding_digest_suffix_cannot_permit_exact() {
        let host = HostEvidence::Current { execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced };
        let actual = exact_binding_fixture!();
        let rules = exact_rule_fixture!();
        let other = "sha256:0000000000000000000000000000000000000000000000000000000000000009";
        let wrong_repository = ObjectExecutionBinding { repository: other, ..exact_binding_fixture!() };
        let repository = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_repository, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let wrong_work_item = ObjectExecutionBinding { work_item: other, ..exact_binding_fixture!() };
        let work_item = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_work_item, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let wrong_actor = ObjectExecutionBinding { actor: other, ..exact_binding_fixture!() };
        let actor = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_actor, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let wrong_scope = ObjectExecutionBinding { scope: other, ..exact_binding_fixture!() };
        let scope = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_scope, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let wrong_operation = ObjectExecutionBinding { operation: other, ..exact_binding_fixture!() };
        let operation = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_operation, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let wrong_object = ObjectExecutionBinding { object: other, ..exact_binding_fixture!() };
        let object = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_object, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let wrong_destination = ObjectExecutionBinding { destination: Some(ObjectExecutionDestination::Endpoint(other)), ..exact_binding_fixture!() };
        let destination = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&wrong_destination, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let exact = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&actual, &rules, &rules, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let admitted = matches!(repository, PermitExact) || matches!(work_item, PermitExact)
            || matches!(actor, PermitExact) || matches!(scope, PermitExact)
            || matches!(operation, PermitExact) || matches!(object, PermitExact)
            || matches!(destination, PermitExact);
        proof {
            assert(matches!(exact, PermitExact));
            assert(!admitted);
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_object_rule_digest_suffix)]
    fn any_changed_object_rule_digest_suffix_cannot_permit_exact() {
        let host = HostEvidence::Current { execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced };
        let actual = exact_binding_fixture!();
        let rules = exact_rule_fixture!();
        let other = "sha256:0000000000000000000000000000000000000000000000000000000000000009";
        let policy = ObjectExecutionRuleBinding { product_policy: other, ..exact_rule_fixture!() };
        let lineage = ObjectExecutionRuleBinding {
            authority: RuleAuthorityVersion { epoch: rules.authority.epoch, snapshot: other }, ..exact_rule_fixture!()
        };
        let policy = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&actual, &rules, &policy, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let lineage = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&actual, &rules, &lineage, ObjectExecutionProjectRules::VerifiedAbsent), host);
        let configured = ObjectExecutionRuleBinding { effective_project_rule: Some(rules.product_policy), ..exact_rule_fixture!() };
        let changed_configured = ObjectExecutionRuleBinding { effective_project_rule: Some(other), ..exact_rule_fixture!() };
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-a") };
        let empty_rules: [ProjectRule; 0] = [];
        let project_rules = ObjectExecutionProjectRules::Current { digest: &rules.product_policy, rules: &empty_rules, selector: &selector };
        let changed = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&actual, &configured, &changed_configured, project_rules), host);
        let project_rules = ObjectExecutionProjectRules::Current { digest: &other, rules: &empty_rules, selector: &selector };
        let readback = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&actual, &configured, &configured, project_rules), host);
        let project_rules = ObjectExecutionProjectRules::Current { digest: &rules.product_policy, rules: &empty_rules, selector: &selector };
        let exact = exact_current_effect_and_review_must_agree(&actual,
            current_authority_fixture!(&actual, &configured, &configured, project_rules), host);
        let admitted = matches!(policy, PermitExact) || matches!(lineage, PermitExact)
            || matches!(changed, PermitExact) || matches!(readback, PermitExact);
        proof {
            assert(matches!(exact, PermitExact));
            assert(!admitted);
            assert(admitted);
        }
    }

}
