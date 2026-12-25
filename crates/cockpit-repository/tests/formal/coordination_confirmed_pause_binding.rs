use vstd::prelude::*;

#[path = "../../src/collaboration/coordination_confirmed_pause_rule.rs"]
mod rule;

use rule::{may_record_pause_for_current_owner, pause_after_exact_stop_receipt};

verus! {
    enum PausePublicationError {
        StopValidation(u64),
        RecoveryRequired,
    }

    fn route_only_validated_stop_for_current_owner(
        validated_stop: Result<u64, u64>,
        exact_attempt: bool,
        current_owner: bool,
    ) -> (publication: Result<Option<u64>, PausePublicationError>)
        ensures
            publication == match validated_stop {
                Err(error) => Err(PausePublicationError::StopValidation(error)),
                Ok(receipt) => if exact_attempt && current_owner {
                    Ok(Some(receipt))
                } else {
                    Err(PausePublicationError::RecoveryRequired)
                },
            },
            matches!(publication, Ok(Some(_))) ==>
                validated_stop.is_ok() && exact_attempt && current_owner,
            !matches!(publication, Ok(None)),
    {
        let validated = match validated_stop {
            Ok(receipt) => Ok(receipt),
            Err(error) => Err(PausePublicationError::StopValidation(error)),
        };
        pause_after_exact_stop_receipt!(validated, receipt =>
            match may_record_pause_for_current_owner!(
                exact_attempt => true, current_owner, PausePublicationError::RecoveryRequired
            ) {
                Ok(()) => Ok(Some(receipt)),
                Err(error) => Err(error),
            }
        )
    }

    proof fn typed_pause_owner_binding_requires_recovery_error_for_mismatch(
        observed_attempt: u64, expected_attempt: u64, current_owner: bool,
    )
        ensures
            may_record_pause_for_current_owner!(
                observed_attempt => expected_attempt, current_owner, PausePublicationError::RecoveryRequired
            ) == if observed_attempt == expected_attempt && current_owner {
                Ok(())
            } else {
                Err(PausePublicationError::RecoveryRequired)
            },
    {}


    #[cfg(cockpit_verus_negative)]
    fn unconfirmed_stop_cannot_publish_a_confirmed_pause() {
        let publication = route_only_validated_stop_for_current_owner(Err(1), true, true);
        proof {
            assert(matches!(publication, Ok(Some(_))));
        }
    }

    #[cfg(cockpit_verus_negative_pause_owner_binding)]
    fn stale_pause_owner_cannot_return_successful_noop() {
        let publication = route_only_validated_stop_for_current_owner(Ok(7), true, false);
        proof {
            assert(matches!(publication, Ok(None)));
        }
    }
}

fn main() {}
