use vstd::prelude::*;

#[path = "../../../../tests/ci/gate-plan-artifact/src/public_rerun_rule.rs"]
mod public_rerun_rule;
use public_rerun_rule::{FreshInstallRoute, fresh_install_route};

verus! {
    #[verifier::external_type_specification]
    pub struct FreshInstallRouteSpec(FreshInstallRoute);

    fn public_install_rerun(exact_first_release: bool, identity: bool, receipts: bool)
        -> (route: FreshInstallRoute)
        ensures
            route is Resume <==> identity && receipts,
            route is Fresh <==> exact_first_release && !identity && !receipts,
            route is Blocked <==> !(identity && receipts)
                && !(exact_first_release && !identity && !receipts),
    {
        fresh_install_route!(exact_first_release, identity, receipts)
    }

    #[cfg(cockpit_verus_negative)]
    fn partial_bound_progress_can_start_a_fresh_install() {
        let route = public_install_rerun(true, true, false);
        proof {
            assert(route is Fresh);
        }
    }
}
