use vstd::prelude::*;

#[path = "../../src/authorization_rules.rs"]
mod rules;
use rules::{
    BatchAuthorityGate, PreflightDecisionEvidenceState, batch_authority_gate,
    classify_preflight_correction,
};

verus! {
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
    {
        classify_preflight_correction!(correction)
    }

    #[cfg(cockpit_verus_extra_negative)]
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

    #[cfg(cockpit_verus_extra_negative)]
    fn expired_member_can_inherit() {
        let result = batch_admission(true, true, true, true, true, false);
        proof {
            assert(result is Active);
        }
    }

    #[cfg(cockpit_verus_extra_negative)]
    fn expired_parent_can_inherit() {
        let result = batch_admission(true, true, true, true, false, true);
        proof {
            assert(result is Active);
        }
    }

    #[cfg(cockpit_verus_extra_negative)]
    fn corrected_review_can_remain_valid() {
        let result = preflight_correction(Ok(true));
        proof {
            assert(result is Valid);
        }
    }
}

fn main() {}
