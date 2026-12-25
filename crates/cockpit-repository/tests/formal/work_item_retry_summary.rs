use vstd::prelude::*;

#[path = "../../src/lifecycle/retry_summary_rule.rs"]
mod rule;

use rule::{work_item_retry_summary_route, finish_gate_prefix, retry_preflight_non_red, typed_work_item_retry_summary_route};

verus! {
    fn retry_summary_route(
        checkpointed: bool,
        finish_ready: bool,
        finish_retry_admitted: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (checkpointed || (finish_ready && finish_retry_admitted)),
            route.1 == (finish_ready && finish_retry_admitted),
            route.1 ==> route.0,
    {
        work_item_retry_summary_route!(checkpointed, finish_ready, finish_retry_admitted)
    }

    fn retry_pending_requires_the_current_admitted_summary_state() {
        let checkpointed = retry_summary_route(true, false, false);
        let eligible_finish = retry_summary_route(false, true, true);
        let ineligible_finish = retry_summary_route(false, true, false);
        let other = retry_summary_route(false, false, true);
        proof {
            assert(checkpointed.0 && !checkpointed.1);
            assert(eligible_finish.0 && eligible_finish.1);
            assert(!ineligible_finish.0 && !ineligible_finish.1);
            assert(!other.0 && !other.1);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn ineligible_finish_can_admit_retry() {
        let ineligible_finish = retry_summary_route(false, true, false);
        proof {
            assert(ineligible_finish.0);
        }
    }

    enum ActiveWorkItemSummaryState {
        NotReady,
        ImplementationActive,
        Checkpointed,
        FinishReady,
    }

    spec fn literal_gate_prefix(gate: Option<&[u8]>) -> bool {
        match gate {
            Some(gate) => gate@.len() >= 7 &&
                gate@.subrange(0,7) == seq![102u8,105u8,110u8,105u8,115u8,104u8,46u8],
            None => false,
        }
    }

    spec fn literal_non_red(preflight: Option<&[u8]>) -> bool {
        match preflight {
            Some(value) => value@ == seq![103u8,114u8,101u8,101u8,110u8]
                || value@ == seq![121u8,101u8,108u8,108u8,111u8,119u8],
            None => false,
        }
    }

    spec fn literal_checkpointed(state: Option<ActiveWorkItemSummaryState>) -> bool {
        matches!(state, Some(ActiveWorkItemSummaryState::Checkpointed))
    }

    spec fn literal_finish_ready(state: Option<ActiveWorkItemSummaryState>) -> bool {
        matches!(state, Some(ActiveWorkItemSummaryState::FinishReady))
    }

    fn typed_retry_summary_route(
        state: Option<ActiveWorkItemSummaryState>,
        count: Option<u64>,
        preflight: Option<&[u8]>,
        failed_gate: Option<&[u8]>,
    ) -> (route: (bool,bool))
        ensures
            route.1 == (literal_finish_ready(state) && count == Some(1u64)
                && (literal_non_red(preflight) || literal_gate_prefix(failed_gate))),
            route.0 == (literal_checkpointed(state) || route.1),
            route.1 ==> route.0,
    {
        let route = typed_work_item_retry_summary_route!(state,count,preflight,failed_gate);
        proof {
            reveal(literal_gate_prefix);
            reveal(literal_non_red);
            if let Some(gate) = failed_gate {
                if gate@.len() >= 7 {
                    assert(gate@.subrange(0,7) =~= seq![102u8,105u8,110u8,105u8,115u8,104u8,46u8]
                      <==> (gate@[0] == 102u8 && gate@[1] == 105u8 && gate@[2] == 110u8
                        && gate@[3] == 105u8 && gate@[4] == 115u8 && gate@[5] == 104u8 && gate@[6] == 46u8));
                }
            }
            if let Some(value) = preflight {
                assert(value@ =~= seq![103u8,114u8,101u8,101u8,110u8]
                  <==> (value@.len() == 5 && value@[0] == 103u8 && value@[1] == 114u8
                    && value@[2] == 101u8 && value@[3] == 101u8 && value@[4] == 110u8));
                assert(value@ =~= seq![121u8,101u8,108u8,108u8,111u8,119u8]
                  <==> (value@.len() == 6 && value@[0] == 121u8 && value@[1] == 101u8
                    && value@[2] == 108u8 && value@[3] == 108u8 && value@[4] == 111u8 && value@[5] == 119u8));
            }
        }
        route
    }

    #[cfg(cockpit_verus_negative_typed_retry)]
    fn invalid_checkpoint_count_cannot_admit_finish_retry() {
        let route = typed_retry_summary_route(
            Some(ActiveWorkItemSummaryState::FinishReady), Some(2u64), None, None);
        proof {
            assert(!route.0 && !route.1);
            assert(route.0);
        }
    }

    fn literal_finish_gate_and_preflight_cases() {
        let prefix: [u8; 7] = [102,105,110,105,115,104,46];
        let green: [u8; 5] = [103,114,101,101,110];
        let shortened: [u8; 6] = [102,105,110,105,115,104];
        proof {
            assert(prefix@ =~= seq![102u8,105u8,110u8,105u8,115u8,104u8,46u8]);
            assert(green@ =~= seq![103u8,114u8,101u8,101u8,110u8]);
            assert(shortened@.len() == 6);
        }
        let prefix_slice = prefix.as_slice();
        let green_slice = green.as_slice();
        let shortened_slice = shortened.as_slice();
        proof {
            assert(prefix_slice@ =~= prefix@);
            assert(green_slice@ =~= green@);
            assert(shortened_slice@ =~= shortened@);
            assert(prefix_slice@.subrange(0,7) =~= seq![102u8,105u8,110u8,105u8,115u8,104u8,46u8]);
            assert(literal_gate_prefix(Some(prefix_slice)));
            assert(literal_non_red(Some(green_slice)));
            assert(!literal_gate_prefix(Some(shortened_slice)));
        }
        let bare_gate = typed_retry_summary_route(
            Some(ActiveWorkItemSummaryState::FinishReady), Some(1u64), None, Some(prefix_slice));
        let non_red = typed_retry_summary_route(
            Some(ActiveWorkItemSummaryState::FinishReady), Some(1u64), Some(green_slice), None);
        let short_gate = typed_retry_summary_route(
            Some(ActiveWorkItemSummaryState::FinishReady), Some(1u64), None, Some(shortened_slice));
        let checkpoint = typed_retry_summary_route(
            Some(ActiveWorkItemSummaryState::Checkpointed), None, None, None);
        proof {
            assert(bare_gate.0 && bare_gate.1);
            assert(non_red.0 && non_red.1);
            assert(!short_gate.0 && !short_gate.1);
            assert(checkpoint.0 && !checkpoint.1);
        }
    }

    #[cfg(cockpit_verus_negative_gate_prefix)]
    fn non_finish_gate_cannot_admit_finish_retry() {
        let wrong: [u8; 8] = [102,105,110,105,115,104,58,120];
        proof { assert(wrong@[6] == 58u8); }
        let route = typed_retry_summary_route(
            Some(ActiveWorkItemSummaryState::FinishReady), Some(1u64), None, Some(&wrong));
        proof {
            assert(!route.0 && !route.1);
            assert(route.0);
        }
    }
}

fn main() {}
