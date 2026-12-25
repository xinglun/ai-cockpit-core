use vstd::prelude::*;

#[path = "../../src/authorization_rules.rs"]
mod rules;
use rules::{
    BatchAuthorityGate, PreflightDecisionEvidenceState, batch_authority_gate,
    classify_preflight_correction, batch_expiry_reached, batch_parent_expiry_reached,
};

#[path = "../../../cockpit-core/src/governance/parent_effect_budget/rule.rs"]
mod parent_spend;
use parent_spend::parent_spend_decision;

verus! {
    enum ParentSlotFact { InstalledHere, ExactExisting, OtherOperation, Unknown }
    enum ParentSpendDecision { InvokeOnce, ObserveOnly, Exhausted, Unavailable, NotEnrolled }

    fn parent_debit_route(enrolled: bool, slot: ParentSlotFact) -> (result: ParentSpendDecision)
        ensures
            (result is InvokeOnce) <==> enrolled && slot is InstalledHere,
            enrolled && slot is ExactExisting ==> result is ObserveOnly,
            (result is ObserveOnly) <==> (enrolled && slot is ExactExisting),
            (result is Exhausted) <==> (enrolled && slot is OtherOperation),
            (result is Unavailable) <==> (enrolled && slot is Unknown),
            (result is NotEnrolled) <==> !enrolled,
    {
        parent_spend_decision!(enrolled, slot)
    }

    #[cfg(cockpit_verus_negative_parent_restart)]
    fn prior_debit_must_not_reinvoke_on_restart() {
        let route = parent_debit_route(true, ParentSlotFact::ExactExisting);
        proof { assert(route is InvokeOnce); }
    }

    #[verifier::external_type_specification]
    struct BatchAuthorityGateSpec(BatchAuthorityGate);

    #[verifier::external_type_specification]
    struct PreflightDecisionEvidenceStateSpec(PreflightDecisionEvidenceState);

    fn batch_admission(
        grant_matches: bool,
        scope_matches: bool,
        caller_matches: bool,
        parent_active: bool,
        member_expired: bool,
        parent_expired: bool,
    ) -> (result: BatchAuthorityGate)
        ensures
            result is Active <==> grant_matches && scope_matches && caller_matches
                && parent_active && !member_expired && !parent_expired,
            (result is BindingChanged) <==> !(grant_matches && scope_matches && caller_matches),
            (result is ParentInactive) <==> (grant_matches && scope_matches && caller_matches && !parent_active),
            (result is Expired) <==> (grant_matches && scope_matches && caller_matches && parent_active && member_expired),
            (result is ParentExpired) <==> (grant_matches && scope_matches && caller_matches
                && parent_active && !member_expired && parent_expired),
    {
        batch_authority_gate!(
            grant_matches,
            scope_matches,
            caller_matches,
            parent_active,
            member_expired,
            parent_expired
        )
    }

    fn preflight_correction(correction: Result<bool, ()>) -> (result: PreflightDecisionEvidenceState)
        ensures
            result is Valid <==> correction == Ok(false),
            correction == Ok(true) ==> result is Corrected,
            correction is Err ==> result is Invalid,
            (result is Corrected) <==> correction == Ok(true),
            (result is Invalid) <==> correction is Err,
            !(result is Missing),
    {
        classify_preflight_correction!(correction)
    }

    enum ParentState { Active, Inactive }

    fn parent_state_is_active(state: &ParentState) -> (active: bool)
        ensures active <==> state is Active,
    {
        matches!(state, ParentState::Active)
    }
    struct Projection {
        grant_id: Option<u64>,
        scope_digest: Option<u64>,
        state: ParentState,
    }
    struct Member {
        parent_grant_id: u64,
        scope_digest: u64,
        actor: u64,
        authority_source: u64,
        expires_at: i64,
    }
    struct Policy {
        agent_actor: u64,
        authority_source: u64,
        expires_at: Option<i64>,
    }

    fn typed_batch_authority_requires_exact_inherited_bindings_and_live_expiries(
        projection: Projection, member: Member, policy: Policy, now_member: i64, now_parent: i64,
    ) {
        let result = batch_authority_gate!(
            projection => member,
            policy,
            parent_state_is_active,
            batch_expiry_reached!(member.expires_at, now_member),
            batch_parent_expiry_reached!(policy.expires_at, observed => batch_expiry_reached!(observed, now_parent))
        );
        proof {
            let exact_binding = projection.grant_id == Some(member.parent_grant_id)
                && projection.scope_digest == Some(member.scope_digest)
                && policy.agent_actor == member.actor
                && policy.authority_source == member.authority_source;
            let parent_live = policy.expires_at.is_none() || policy.expires_at.unwrap() > now_parent;
            assert((result is BindingChanged) <==> !exact_binding);
            assert((result is ParentInactive) <==> exact_binding && !(projection.state is Active));
            assert((result is Expired) <==> exact_binding && projection.state is Active
                && member.expires_at <= now_member);
            assert((result is ParentExpired) <==> exact_binding && projection.state is Active
                && member.expires_at > now_member && !parent_live);
            assert((result is Active) <==> exact_binding && projection.state is Active
                && member.expires_at > now_member && parent_live);
        }
    }

    #[cfg(cockpit_verus_negative_inheritance_scope)]
    fn mismatched_scope_can_inherit() {
        let result = batch_admission(true, false, true, true, false, false);
        proof {
            assert(result is Active);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn withdrawn_parent_can_inherit() {
        let result = batch_admission(true, true, true, false, false, false);
        proof {
            assert(result is Active);
        }
    }

    #[cfg(cockpit_verus_negative_inheritance_member_expired)]
    fn expired_member_can_inherit() {
        let result = batch_admission(true, true, true, true, true, false);
        proof {
            assert(result is Active);
        }
    }

    #[cfg(cockpit_verus_negative_inheritance_parent_expired)]
    fn expired_parent_can_inherit() {
        let result = batch_admission(true, true, true, true, false, true);
        proof {
            assert(result is Active);
        }
    }

    #[cfg(cockpit_verus_negative_inheritance_corrected_review)]
    fn corrected_review_can_remain_valid() {
        let result = preflight_correction(Ok(true));
        proof {
            assert(result is Valid);
        }
    }
}

fn main() {}
