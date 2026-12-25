use vstd::prelude::*;

#[path = "../../src/repository_gate_inventory/candidate_pr_base_rule.rs"]
mod rule;

verus! {
    spec fn lookup_ref<R, B>(resolved: Map<R, B>, requested: R) -> Option<B> {
        if resolved.dom().contains(requested) { Some(resolved[requested]) } else { None }
    }

    proof fn unobserved_pr_base_never_borrows_the_release_base<R, B>(
        explicit: Option<R>,
        resolved_refs: Map<R, B>,
        bound: Option<B>,
        release: B,
    ) -> (stages: [Option<B>; 2])
        ensures
            stages[1] == Some(release),
            explicit.is_none() ==> stages[0] == bound,
            explicit.is_some() && resolved_refs.dom().contains(explicit.unwrap()) ==>
                stages[0] == Some(resolved_refs[explicit.unwrap()]),
            explicit.is_some() && !resolved_refs.dom().contains(explicit.unwrap()) ==> stages[0].is_none(),
    {
        let pr = resolve_candidate_pr_base!(explicit, |requested_ref| lookup_ref(resolved_refs, requested_ref), bound);
        candidate_preflight_stages!(pr, release)
    }

    proof fn explicit_resolution_preserves_exact_result_and_never_falls_back<R, B, E>(
        explicit: Option<R>, observed: Map<R, Result<B, E>>, missing: E, bound: Result<B, E>,
    ) -> (selected: Result<B, E>)
        ensures selected == match explicit {
            Some(requested) => if observed.dom().contains(requested) { observed[requested] } else { Err(missing) },
            None => bound,
        },
    {
        resolve_candidate_pr_base!(explicit, |requested_ref| match lookup_ref(observed, requested_ref) {
            Some(result) => result, None => Err(missing),
        }, bound)
    }

    proof fn bound_merge_base_uses_exact_observed_tip_and_candidate(
        tip: Seq<u8>, candidate: Seq<u8>, observed_bases: Map<(Seq<u8>, Seq<u8>), Seq<u8>>,
    ) -> (base: Option<Seq<u8>>)
        ensures base == if observed_bases.dom().contains((tip, candidate)) {
            Some(observed_bases[(tip, candidate)])
        } else { None },
    {
        candidate_bound_merge_base!(tip, candidate,
            |observed_tip, observed_candidate| lookup_ref(observed_bases, (observed_tip, observed_candidate)))
    }

    #[cfg(cockpit_verus_negative)]
    proof fn missing_pr_evidence_cannot_reuse_release_base() {
        let stages = unobserved_pr_base_never_borrows_the_release_base(None::<Seq<u8>>, Map::empty(), None, 7u8);
        assert(stages[0] == Some(7u8));
    }
}

fn main() {}
