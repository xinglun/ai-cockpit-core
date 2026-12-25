use vstd::prelude::*;

#[path = "../../src/execution_checklist_preparation_rule.rs"]
mod rule;

use rule::{
    scope_affects_preparation, scope_membership_may_intersect, scope_membership_proves_exclusion,
    scope_relation_may_intersect, scope_witness_exists,
};

verus! {
    fn scope_selection_preserves_possible_unexcluded_impact(
        possible_intersection: bool,
        proven_excluded: bool,
    ) -> (selected: bool)
        ensures
            selected <==> possible_intersection && !proven_excluded,
    {
        scope_affects_preparation!(possible_intersection, proven_excluded)
    }

    enum ScopeRelation { Disjoint, Overlap, Unknown }

    proof fn concrete_membership_and_pattern_relation_preserve_unknown(
        membership: Option<bool>, relation: ScopeRelation,
    ) {
        assert(scope_membership_may_intersect!(membership) <==> membership != Some(false));
        assert(scope_membership_proves_exclusion!(membership) <==> membership == Some(true));
        assert(scope_relation_may_intersect!(relation => ScopeRelation::Disjoint)
            <==> !(relation is Disjoint));
        assert(scope_membership_may_intersect!(None::<bool>));
        assert(!scope_membership_proves_exclusion!(None::<bool>));
        assert(scope_relation_may_intersect!(ScopeRelation::Unknown => ScopeRelation::Disjoint));
    }

    spec fn any_impact_witness(prior: Seq<bool>) -> bool {
        exists|i: int| 0 <= i < prior.len() && #[trigger] prior[i]
    }

    proof fn scope_witness_fold_matches_exact_existential(prior: Seq<bool>, candidate: bool)
        ensures
            !any_impact_witness(Seq::empty()),
            scope_witness_exists!(any_impact_witness(prior), candidate)
                == any_impact_witness(prior.push(candidate)),
    {
        if any_impact_witness(prior) {
            let i = choose|i: int| 0 <= i < prior.len() && #[trigger] prior[i];
            assert(prior.push(candidate)[i] == prior[i]);
        } else if candidate {
            assert(prior.push(candidate)[prior.len() as int] == candidate);
        } else if any_impact_witness(prior.push(candidate)) {
            let i = choose|i: int| 0 <= i < prior.push(candidate).len() && #[trigger] prior.push(candidate)[i];
            if i < prior.len() {
                assert(prior.push(candidate)[i] == prior[i]);
            } else {
                assert(i == prior.len());
                assert(prior.push(candidate)[i] == candidate);
            }
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_exclusion_cannot_drop_possible_impact() {
        let selected = scope_selection_preserves_possible_unexcluded_impact(true, false);
        proof {
            assert(!selected);
        }
    }
}
