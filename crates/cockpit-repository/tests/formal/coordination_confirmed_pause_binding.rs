use vstd::prelude::*;

#[path = "../../src/collaboration/coordination_confirmed_pause_rule.rs"]
mod rule;

use rule::{may_record_pause_for_current_owner, pause_after_exact_stop_receipt};

verus! {
    fn route_only_validated_stop_for_current_owner(
        validated_stop: Result<u64, u64>,
        exact_attempt: bool,
        current_owner: bool,
    ) -> (publication: Result<Option<u64>, u64>)
        ensures
            publication == match validated_stop {
                Err(error) => Err(error),
                Ok(receipt) => Ok(if exact_attempt && current_owner { Some(receipt) } else { None }),
            },
            matches!(publication, Ok(Some(_))) ==>
                validated_stop.is_ok() && exact_attempt && current_owner,
    {
        pause_after_exact_stop_receipt!(validated_stop, receipt => Ok(
            if may_record_pause_for_current_owner!(exact_attempt, current_owner) {
                Some(receipt)
            } else {
                None
            }
        ))
    }

    #[cfg(cockpit_verus_negative)]
    fn unconfirmed_stop_cannot_publish_a_confirmed_pause() {
        let publication = route_only_validated_stop_for_current_owner(Err(1), true, true);
        proof {
            assert(matches!(publication, Ok(Some(_))));
        }
    }
}

fn main() {}
