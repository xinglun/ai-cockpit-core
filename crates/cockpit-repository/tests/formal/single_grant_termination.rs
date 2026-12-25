use vstd::prelude::*;

#[path = "../../src/task_authorization/single_grant_termination_rule.rs"]
mod rule;

use rule::single_grant_termination_route;

verus! {
    fn classify_single_grant_termination(
        exact_grant: Result<(), u64>,
        stored: Result<Option<u64>, u64>,
        same_request: bool,
    ) -> (result: Result<(bool, Option<u64>), u64>)
        ensures
            result == match (exact_grant, stored) {
                (Err(code), _) => Err(code),
                (Ok(()), Err(code)) => Err(code),
                (Ok(()), Ok(None)) => Ok((true, None)),
                (Ok(()), Ok(Some(original))) => Ok((false,
                    if same_request { Some(original) } else { None })),
            },
    {
        single_grant_termination_route!(exact_grant, stored, _existing => same_request)
    }

    fn only_the_bound_grant_can_be_terminated_once() {
        let foreign = classify_single_grant_termination(Err(7), Ok(None), false);
        let first = classify_single_grant_termination(Ok(()), Ok(None), false);
        let exact = classify_single_grant_termination(Ok(()), Ok(Some(13)), true);
        let conflict = classify_single_grant_termination(Ok(()), Ok(Some(13)), false);
        let bad_read = classify_single_grant_termination(Ok(()), Err(9), true);
        proof {
            assert(foreign == Err(7) && bad_read == Err(9));
            assert(first == Ok((true, None)));
            assert(exact == Ok((false, Some(13))));
            assert(conflict == Ok((false, None)));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_foreign_grant_cannot_publish_termination() {
        let route = classify_single_grant_termination(Err(7), Ok(None), false);
        proof {
            assert(route == Ok((true, None)));
        }
    }
}

fn main() {}
