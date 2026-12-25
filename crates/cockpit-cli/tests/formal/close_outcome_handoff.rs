use vstd::prelude::*;

#[path = "../../src/close_outcome_handoff_rule.rs"]
mod rule;
use rule::{committed_close_read_outcome_argv, return_committed_close_without_outcome};

macro_rules! exact_spec_eq {
    ($left:expr, $right:expr) => { spec_eq($left, $right) };
}

verus! {
    proof fn committed_close_route_preserves_exact_observation_error<T, E>(
        receipt_state: Seq<u8>, observed: Result<T, E>,
    ) -> (route: Result<Result<T,E>, E>)
        ensures route == match observed {
            Err(error) => if receipt_state == seq![b'c', b'l', b'o', b's', b'e', b'd'] {
                Err(error)
            } else { Ok(observed) },
            Ok(_) => Ok(observed),
        },
    {
        return_committed_close_without_outcome!(
            exact_spec_eq, receipt_state, seq![b'c', b'l', b'o', b's', b'e', b'd'], observed
        )
    }

    proof fn receipt_only_is_a_read_only_followup<T, E>(
        receipt_state: Seq<u8>, observed: Result<T, E>,
    ) -> (receipt_only: bool)
        ensures
            receipt_only <==> receipt_state == seq![b'c', b'l', b'o', b's', b'e', b'd'] && observed.is_err(),
            receipt_state != seq![b'c', b'l', b'o', b's', b'e', b'd'] ==> !receipt_only,
    {
        let route = committed_close_route_preserves_exact_observation_error(receipt_state, observed);
        route.is_err()
    }

    fn read_only_followup_preserves_exact_arguments<'a>(
        repo: &'a str, id: &'a str, language: &'a str,
    ) -> (argv: [&'a str; 11])
        ensures argv[0]@ == "work-item"@ && argv[1]@ == "outcome"@
            && argv[2]@ == "--repo"@ && argv[3]@ == repo@
            && argv[4]@ == "--id"@ && argv[5]@ == id@
            && argv[6]@ == "--view"@ && argv[7]@ == "summary"@
            && argv[8]@ == "--language"@ && argv[9]@ == language@
            && argv[10]@ == "--json"@,
    {
        committed_close_read_outcome_argv!(repo, id, language)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn a_failed_close_can_be_reported_as_committed() {
        let receipt_only = receipt_only_is_a_read_only_followup(
            seq![b'f', b'a', b'i', b'l', b'e', b'd'], Err::<(), u8>(7),
        );
        assert(receipt_only);
    }
}

fn main() {}
