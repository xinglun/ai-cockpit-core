use vstd::prelude::*;

#[path = "../../src/incremental_impact/skip_rule.rs"]
mod rule;

use rule::{
    exact_hosted_identity, hosted_impact_quality_stage, hosted_impact_revision_binding, matches_hosted_impact_route,
    may_accept_unchanged_native_gate, may_use_hosted_workspace_subset, present_hosted_identity,
    unchanged_native_witness,
};

verus! {
    fn unchanged_gate_requires_verified_quality_scope(
        quality_route: bool,
        independently_verified: bool,
        is_selected: bool,
    ) -> (may_skip: bool)
        ensures may_skip <==> (quality_route && independently_verified && !is_selected),
                is_selected ==> !may_skip,
    {
        may_accept_unchanged_native_gate!(quality_route, independently_verified, is_selected)
    }

    fn only_matching_events_can_use_hosted_impact(
        pr_event: bool, pr_stage: bool, push_event: bool, merge_stage: bool,
    ) -> (matched: bool)
        ensures matched <==> ((pr_event && pr_stage) || (push_event && merge_stage)),
                !pr_stage && !merge_stage ==> !matched,
    {
        matches_hosted_impact_route!(pr_event, pr_stage, push_event, merge_stage)
    }

    fn hosted_workspace_requires_reconfirmed_ordinary_quality_scope(
        source_quality_route: bool, exact_ordinary_gate: bool, same_tested_scope: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (source_quality_route && exact_ordinary_gate && same_tested_scope),
                !source_quality_route || !same_tested_scope ==> !admitted,
    {
        may_use_hosted_workspace_subset!(source_quality_route, exact_ordinary_gate, same_tested_scope)
    }

    fn unaffected_gate_preserves_exact_observed_witness<T>(
        quality_route: bool, is_selected: bool, witness: Option<T>,
    ) -> (accepted: Option<T>)
        ensures accepted == if quality_route && !is_selected { witness } else { None },
    {
        unchanged_native_witness!(quality_route, is_selected, witness)
    }

    spec fn raw_hosted_identity_nonempty(value: Seq<u8>) -> bool {
        value.len() > 0
    }

    spec fn raw_hosted_identity_equal(left: Seq<u8>, right: Seq<u8>) -> bool {
        left == right
    }

    spec fn required_hosted_identity_present(value: Option<Seq<u8>>) -> bool {
        match value {
            Some(value) => value.len() > 0,
            None => false,
        }
    }

    spec fn required_hosted_identity_matches(
        observed: Option<Seq<u8>>, expected: Option<Seq<u8>>,
    ) -> bool {
        match (observed, expected) {
            (Some(observed), Some(expected)) =>
                observed.len() > 0 && expected.len() > 0 && observed == expected,
            _ => false,
        }
    }

    proof fn hosted_impact_revision_and_manifest_are_exact(
        matching_push: bool,
        observed_base: Option<Seq<u8>>, expected_base: Option<Seq<u8>>,
        tested: Option<Seq<u8>>, head: Option<Seq<u8>>, source_head: Option<Seq<u8>>,
        tested_manifest: Option<Seq<u8>>, manifest: Option<Seq<u8>>,
        tested_tree: Option<Seq<u8>>, receipt_digest: Option<Seq<u8>>,
    ) -> (bound: bool)
        ensures bound <==> (
            required_hosted_identity_present(tested)
            && required_hosted_identity_present(tested_tree)
            && required_hosted_identity_present(receipt_digest)
            && required_hosted_identity_matches(source_head, head)
            && required_hosted_identity_matches(tested_manifest, manifest)
            && (!matching_push || (required_hosted_identity_matches(observed_base, expected_base)
                && required_hosted_identity_matches(tested, head)))
        ),
    {
        hosted_impact_revision_binding!(
            matching_push, observed_base, expected_base, tested, head, source_head,
            tested_manifest, manifest, tested_tree, receipt_digest,
            raw_hosted_identity_nonempty, raw_hosted_identity_equal
        )
    }

    spec fn exact_route_text(left: &str, right: &str) -> bool { left@ == right@ }

    proof fn exact_hosted_event_stage_and_revision_are_bound(
        event: &str, stage: &str,
        observed_base: Option<Seq<u8>>, expected_base: Option<Seq<u8>>,
        tested: Option<Seq<u8>>, head: Option<Seq<u8>>, source_head: Option<Seq<u8>>,
        tested_manifest: Option<Seq<u8>>, manifest: Option<Seq<u8>>,
        tested_tree: Option<Seq<u8>>, receipt_digest: Option<Seq<u8>>,
    ) -> (bound: bool)
        ensures bound <==> (
            ((event@ == "pull_request"@ && stage@ == "pull_request"@) || (event@ == "push"@ && stage@ == "merge"@))
            && required_hosted_identity_present(tested) && required_hosted_identity_present(tested_tree)
            && required_hosted_identity_present(receipt_digest) && required_hosted_identity_matches(source_head, head)
            && required_hosted_identity_matches(tested_manifest, manifest)
            && (!(event@ == "push"@ && stage@ == "merge"@) || (required_hosted_identity_matches(observed_base, expected_base)
                && required_hosted_identity_matches(tested, head)))
        ),
    {
        hosted_impact_revision_binding!(event, stage, observed_base, expected_base, tested, head, source_head,
            tested_manifest, manifest, tested_tree, receipt_digest, exact_route_text, raw_hosted_identity_nonempty, raw_hosted_identity_equal, route)
    }

    spec fn contains_exact_gate(ids: Set<Seq<char>>, id: Seq<char>) -> bool { ids.contains(id) }

    proof fn exact_requested_gate_selects_its_observed_unchanged_witness<T>(
        quality: bool, impact: Option<(Set<Seq<char>>, T)>, id: Seq<char>,
    ) -> (accepted: Option<T>)
        ensures accepted == match impact {
            Some((ids, witness)) => if quality && ids.contains(id) { Some(witness) } else { None },
            None => None,
        },
    {
        unchanged_native_witness!(quality, impact, id, contains_exact_gate)
    }

    fn exact_stage_text(left: &str, right: &str) -> (same: bool)
        ensures same <==> left@ == right@,
    { left == right }

    fn actual_source_scope_requires_absent_contract_and_allowed_risk<P, D>(
        stage: &str, path: Option<P>, digest: Option<D>, risk: Option<&str>,
    ) -> (admitted: bool)
        ensures admitted <==> (stage@ == "pull_request"@ || stage@ == "merge"@)
            && path.is_none() && digest.is_none()
            && (match risk { Some(risk) => risk@ == "low"@ || risk@ == "medium"@ || risk@ == "normal"@, None => false }),
    {
        may_use_hosted_workspace_subset!(stage, path, digest, risk, exact_stage_text, source)
    }

    spec fn same_tested_scope<T>(current: T, expected: T) -> bool { current == expected }

    proof fn actual_workspace_subset_requires_exact_reobserved_scope<T, P, D, E>(
        stage: &str, path: Option<P>, digest: Option<D>, current: Result<T, E>, expected: T,
    ) -> (admitted: bool)
        ensures admitted <==> (stage@ == "pull_request"@ || stage@ == "merge"@) && path.is_none() && digest.is_none() && current == Ok(expected),
    {
        may_use_hosted_workspace_subset!(stage, path, digest, current, expected, same_tested_scope, exact_route_text, observed)
    }

    proof fn wrong_gate_and_reobserved_scope_cannot_be_accepted() {
        let selected = seq!['g','a'];
        let wrong = seq!['g','b'];
        assert(selected[1] == 'a' && wrong[1] == 'b');
        assert(selected != wrong);
        let ids = Set::empty().insert(selected);
        assert(!ids.contains(wrong));
        let witness = exact_requested_gate_selects_its_observed_unchanged_witness(true, Some((ids, 7u8)), wrong);
        let scope = actual_workspace_subset_requires_exact_reobserved_scope("merge", None::<u8>, None::<u8>, Ok::<_,u8>(wrong), selected);
        let unknown = actual_workspace_subset_requires_exact_reobserved_scope("merge", None::<u8>, None::<u8>, Err::<Seq<char>,_>(1u8), selected);
        assert(witness.is_none() && !scope && !unknown);
    }

    #[cfg(cockpit_verus_negative_hosted_revision_identity)]
    proof fn same_head_with_other_manifest_cannot_bind_native_impact() {
        let base = Some(seq![1u8]);
        let head = Some(seq![2u8]);
        let bound = hosted_impact_revision_and_manifest_are_exact(
            true, base, base, head, head, head,
            Some(seq![3u8]), Some(seq![4u8]), Some(seq![5u8]), Some(seq![6u8]),
        );
        assert(bound);
    }

    #[cfg(cockpit_verus_negative_missing_hosted_identity)]
    proof fn both_missing_or_empty_hosted_identity_cannot_admit_impact() {
        let id = Some(seq![1u8]);
        let empty = Some(Seq::<u8>::empty());
        let missing_head = hosted_impact_revision_and_manifest_are_exact(
            false, None, None, id, None, None, id, id, id, id,
        );
        let empty_manifest = hosted_impact_revision_and_manifest_are_exact(
            false, None, None, id, id, id, empty, empty, id, id,
        );
        let absent_tested = hosted_impact_revision_and_manifest_are_exact(
            false, None, None, None, id, id, id, id, id, id,
        );
        let empty_tree = hosted_impact_revision_and_manifest_are_exact(
            false, None, None, id, id, id, id, id, empty, id,
        );
        let missing_receipt = hosted_impact_revision_and_manifest_are_exact(
            false, None, None, id, id, id, id, id, id, None,
        );
        let empty_push_base = hosted_impact_revision_and_manifest_are_exact(
            true, empty, empty, id, id, id, id, id, id, id,
        );
        assert(missing_head || empty_manifest || absent_tested || empty_tree || missing_receipt || empty_push_base);
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_scope_cannot_skip_native_gate() {
        let may_skip = unchanged_gate_requires_verified_quality_scope(true, false, false);
        proof {
            assert(may_skip);
        }
    }
}

fn main() {}
