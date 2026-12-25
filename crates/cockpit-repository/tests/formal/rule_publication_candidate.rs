use vstd::prelude::*;

#[path = "../../src/governance/rule_publication/rule.rs"]
mod rule;
use rule::bind_candidate;

verus! {
    enum CandidateRejection {
        Draft(u8),
        BytesChanged,
    }

    fn check_candidate(draft: Result<(), u8>, exact: bool) -> (result: Result<(), CandidateRejection>)
        ensures
            result is Ok <==> draft is Ok && exact,
            result == match draft {
                Err(error) => Err(CandidateRejection::Draft(error)),
                Ok(()) if !exact => Err(CandidateRejection::BytesChanged),
                Ok(()) => Ok(()),
            },
    {
        bind_candidate!(draft, exact)
    }

    #[cfg(cockpit_verus_negative)]
    fn exact_bytes_do_not_rescue_an_invalid_draft() {
        let selected = check_candidate(Err(1), true);
        proof { assert(selected is Ok); }
    }
}

fn main() {}
