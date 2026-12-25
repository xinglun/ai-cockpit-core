use vstd::prelude::*;

#[path = "../../src/archived_reopen/delegated_scope_rule.rs"]
mod delegated_scope_rule;
use delegated_scope_rule::{may_delegate_scope_path, protected_scope_relation_stays_disjoint};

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

    enum Membership { Match, NoMatch, Unknown }
    struct ScopeObservation { included: bool, exclusion: Membership }

    proof fn typed_delegation_requires_concrete_included_no_exclusion_and_protected_disjointness(
        concrete: bool, scope: ScopeObservation, protected_disjoint: bool,
    )
        ensures
            may_delegate_scope_path!(concrete, scope => Membership::NoMatch, protected_disjoint)
                <==> (concrete && scope.included && scope.exclusion is NoMatch && protected_disjoint),
    {}

    enum ProtectedRelation { Disjoint, Overlap, Unknown }

    spec fn every_protected_relation_disjoint(relations: Seq<ProtectedRelation>) -> bool {
        forall|i: int| 0 <= i < relations.len() ==> #[trigger] relations[i] is Disjoint
    }

    proof fn typed_protected_relation_fold_preserves_exact_disjointness(
        relations: Seq<ProtectedRelation>, next: ProtectedRelation,
    )
        ensures
            every_protected_relation_disjoint(Seq::empty()),
            protected_scope_relation_stays_disjoint!(every_protected_relation_disjoint(relations), next => ProtectedRelation::Disjoint)
                == every_protected_relation_disjoint(relations.push(next)),
            !protected_scope_relation_stays_disjoint!(false, next => ProtectedRelation::Disjoint),
    {
        if every_protected_relation_disjoint(relations) && next is Disjoint {
            assert forall|i: int| 0 <= i < relations.push(next).len() implies #[trigger] relations.push(next)[i] is Disjoint by {
                if i < relations.len() {
                    assert(relations.push(next)[i] == relations[i]);
                } else {
                    assert(i == relations.len());
                    assert(relations.push(next)[i] == next);
                }
            }
        } else if every_protected_relation_disjoint(relations.push(next)) {
            assert forall|i: int| 0 <= i < relations.len() implies #[trigger] relations[i] is Disjoint by {
                assert(relations.push(next)[i] == relations[i]);
            }
            assert(relations.push(next)[relations.len() as int] == next);
            assert(next is Disjoint);
            assert(every_protected_relation_disjoint(relations));
        }
    }

    #[cfg(cockpit_verus_negative_delegated_unknown_protected_relation)]
    proof fn unknown_protected_relation_cannot_be_treated_as_disjoint() {
        let admitted = protected_scope_relation_stays_disjoint!(true, ProtectedRelation::Unknown => ProtectedRelation::Disjoint);
        assert(admitted);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn a_grant_can_review_a_path_not_proven_disjoint_from_protected_surfaces() {
        assert(may_delegate_scope_path!(true, true, false, false));
    }
}
