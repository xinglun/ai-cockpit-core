use vstd::prelude::*;

#[path = "../../../../tests/ci/gate-plan-artifact/src/hosted_active_advisory_rule.rs"]
mod rule;

use rule::hosted_active_advisory;

verus! {
    fn exact_active_notice_preserves_availability_boundary(
        current_selection: bool,
        active_binding: bool,
        unavailable_reason: Option<u8>,
    ) -> (notice: Option<u8>)
        ensures notice == if current_selection && active_binding { unavailable_reason } else { None },
    {
        hosted_active_advisory!(current_selection, active_binding, unavailable_reason)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_selection_cannot_report_active_provider_unavailable() {
        let notice = exact_active_notice_preserves_availability_boundary(false, true, Some(1));
        proof {
            assert(notice == Some(1u8));
        }
    }
}

fn main() {}
