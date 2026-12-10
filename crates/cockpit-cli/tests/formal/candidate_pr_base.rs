use vstd::prelude::*;

#[path = "../../src/repository_gate_inventory/candidate_pr_base_rule.rs"]
mod rule;

verus! {
    fn unobserved_pr_base_never_borrows_the_release_base(
        explicit: Option<u8>,
        explicit_valid: bool,
        bound: Option<u8>,
        release: u8,
    ) -> (stages: [Option<u8>; 2])
        ensures
            stages[1] == Some(release),
            explicit.is_none() ==> stages[0] == bound,
            explicit.is_some() && explicit_valid ==> stages[0] == explicit,
            explicit.is_some() && !explicit_valid ==> stages[0].is_none(),
    {
        let pr = resolve_candidate_pr_base!(
            explicit,
            |revision| if explicit_valid { Some(revision) } else { None },
            bound
        );
        candidate_preflight_stages!(pr, release)
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_pr_evidence_cannot_reuse_release_base() {
        let stages = unobserved_pr_base_never_borrows_the_release_base(None, false, None, 7);
        proof {
            assert(stages[0] == Some(7u8));
        }
    }
}

fn main() {}
