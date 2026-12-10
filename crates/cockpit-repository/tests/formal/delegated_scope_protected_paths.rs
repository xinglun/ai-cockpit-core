use vstd::prelude::*;

#[path = "../../src/archived_reopen/delegated_scope_rule.rs"]
mod delegated_scope_rule;
use delegated_scope_rule::may_delegate_scope_path;

verus! {
    proof fn delegated_review_requires_a_concrete_granted_nonprotected_path(
        concrete: bool,
        granted: bool,
        excluded: bool,
        proven_disjoint: bool,
    ) {
        assert(may_delegate_scope_path!(concrete, granted, excluded, proven_disjoint)
            == (concrete && granted && !excluded && proven_disjoint));
        assert(may_delegate_scope_path!(true, true, false, true));
        assert(!may_delegate_scope_path!(true, true, true, true));
        assert(!may_delegate_scope_path!(true, true, false, false));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn a_grant_can_review_a_path_not_proven_disjoint_from_protected_surfaces() {
        assert(may_delegate_scope_path!(true, true, false, false));
    }
}
