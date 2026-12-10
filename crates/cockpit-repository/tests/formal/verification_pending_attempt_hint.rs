use vstd::prelude::*;

#[allow(unused_macros)]
#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod publication;
#[path = "../../src/lifecycle/verification_pending_hint_rule.rs"]
mod hint;

use publication::{ReadMode, publication_read_can_recover, publication_read_must_try_lock};
use hint::show_exact_pending_attempt;

verus! {
    #[verifier::external_type_specification]
    struct ExReadMode(ReadMode);

    fn hint_would_repair() -> (recover: bool)
        ensures !recover,
    {
        publication_read_can_recover!(ReadMode::PendingStatusHint)
    }

    fn hint_uses_try_lock(nested: bool) -> (try_lock: bool)
        ensures try_lock,
    {
        publication_read_must_try_lock!(nested, ReadMode::PendingStatusHint)
    }

    fn show_hint(authorized_reader: bool, exact_recording: bool) -> (show: bool)
        ensures show == (authorized_reader && exact_recording),
    {
        show_exact_pending_attempt!(authorized_reader, exact_recording)
    }

    fn current_exact_recording_is_visible_only_from_the_observation_route() {
        let repair = hint_would_repair();
        let bounded_read = hint_uses_try_lock(false);
        let exact = show_hint(true, true);
        let foreign = show_hint(false, true);
        let stale = show_hint(true, false);
        proof {
            assert(!repair && bounded_read && exact && !foreign && !stale);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_recording_does_not_supply_a_hint() {
        let stale = show_hint(true, false);
        proof {
            assert(stale);
        }
    }
}

fn main() {}
