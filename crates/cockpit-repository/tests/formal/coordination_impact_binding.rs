use vstd::prelude::*;

#[path = "../../src/coordination_impact_binding_rule.rs"]
mod rule;

use rule::may_record_bound_impact;

verus! {
    fn admit_reported_impact(
        repository_matches: bool,
        current_generation: bool,
        digest_not_supplied: bool,
        digests_match: bool,
    ) -> (admitted: bool)
        ensures
            admitted <==> (
                repository_matches && current_generation && (digest_not_supplied || digests_match)
            ),
            admitted ==> repository_matches && current_generation,
            admitted && !digest_not_supplied ==> digests_match,
    {
        may_record_bound_impact!(
            repository_matches,
            current_generation,
            digest_not_supplied,
            digests_match
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_provider_cannot_report_even_with_matching_evidence() {
        let admitted = admit_reported_impact(true, false, false, true);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}
