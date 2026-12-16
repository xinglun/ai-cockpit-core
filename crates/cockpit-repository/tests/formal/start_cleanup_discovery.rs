use vstd::prelude::*;

#[path = "../../../cockpit-git/src/observation_budget_rule.rs"]
mod observation_budget_rule;
#[path = "../../src/cleanup_recheck/page_visit_rule.rs"]
mod page_visit_rule;
#[path = "../../src/lifecycle/start_cleanup_rule.rs"]
mod rule;

use page_visit_rule::{PageVisit, cleanup_observation_page_visit};
use rule::{finish_start_and_schedule_cleanup, may_schedule_start_cleanup};

verus! {
    #[verifier::external_type_specification]
    struct ExPageVisit(PageVisit);

    fn cleanup_schedule_decision(prepare: bool, checkpointed: bool) -> (schedule: bool)
        ensures
            schedule == (prepare && checkpointed),
    {
        may_schedule_start_cleanup!(prepare, checkpointed)
    }

    fn current_start_reply_is_not_conditioned_on_cleanup(
        reply: u64, prepare: bool, checkpointed: bool,
    ) -> (out: (u64, bool))
        ensures
            out.0 == reply,
            out.1 == (prepare && checkpointed),
    {
        finish_start_and_schedule_cleanup!(reply, prepare, checkpointed)
    }

    fn expired_observation_cannot_spawn(has_time_remaining: bool) -> (can_spawn: bool)
        ensures can_spawn == has_time_remaining,
    {
        observation_budget_rule::observation_may_spawn!(has_time_remaining)
    }

    fn exhausted_cleanup_page_is_deferred(exhausted: bool, attempted: bool) -> (visit: PageVisit)
        ensures
            matches!(visit, PageVisit::Stop) == exhausted,
            matches!(visit, PageVisit::Attempted) == (!exhausted && attempted),
            matches!(visit, PageVisit::Continue) == (!exhausted && !attempted),
    {
        cleanup_observation_page_visit!(exhausted, attempted)
    }

    fn cleanup_scan_respects_locked_namespace(same_common_dir: bool, unexpired: bool) -> (may_read: bool)
        ensures
            may_read == (same_common_dir && unexpired),
    {
        page_visit_rule::cleanup_scan_may_read_locked_namespace!(same_common_dir, unexpired)
    }

    #[cfg(cockpit_verus_cleanup_locked_namespace_negative)]
    fn stale_or_expired_namespace_can_be_read() {
        let changed = cleanup_scan_respects_locked_namespace(false, true);
        let expired = cleanup_scan_respects_locked_namespace(true, false);
        proof {
            assert(changed || expired);
        }
    }

    #[cfg(cockpit_verus_cleanup_budget_negative)]
    fn expired_observation_can_spawn() {
        let can_spawn = expired_observation_cannot_spawn(false);
        let visit = exhausted_cleanup_page_is_deferred(true, false);
        proof {
            assert(can_spawn || matches!(visit, PageVisit::Continue));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_prepared_start_can_schedule_before_checkpoint() {
        let scheduled = cleanup_schedule_decision(true, false);
        let drafted = cleanup_schedule_decision(false, false);
        proof {
            assert(scheduled || drafted);
        }
    }
}

fn main() {}
