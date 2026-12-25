use vstd::prelude::*;

#[path = "../../../../tests/ci/gate-plan-artifact/src/public_rerun_rule.rs"]
mod public_rerun_rule;
use public_rerun_rule::{FileObservation, FreshInstallRoute, first_source_release_eligible, fresh_install_route};

verus! {
    #[verifier::external_type_specification]
    pub struct FreshInstallRouteSpec(FreshInstallRoute);

    #[verifier::external_type_specification]
    pub struct FileObservationSpec(FileObservation);

    spec fn exact_first_release(mode: Option<&str>, from_tag: Option<&str>) -> bool {
        match (mode, from_tag) {
            (Some(mode), Some(from_tag)) =>
                mode@ == "source_only_release"@ && from_tag@.len() == 0,
            _ => false,
        }
    }

    fn public_install_rerun(
        mode: Option<&str>,
        from_tag: Option<&str>,
        identity: FileObservation,
        receipts: FileObservation,
    ) -> (route: FreshInstallRoute)
        ensures
            route is Resume <==> identity is Regular && receipts is Regular,
            route is Fresh <==> exact_first_release(mode, from_tag)
                && identity is Absent && receipts is Absent,
            route is Blocked <==> !(identity is Regular && receipts is Regular)
                && !(exact_first_release(mode, from_tag) && identity is Absent && receipts is Absent),
    {
        fresh_install_route!(mode, from_tag, identity, receipts)
    }

    fn missing_mode_or_predecessor_cannot_admit_fresh_install(
        mode: Option<&str>, from_tag: Option<&str>,
    )
        requires mode.is_none() || from_tag.is_none(),
    {
        let route = public_install_rerun(mode, from_tag, FileObservation::Absent, FileObservation::Absent);
        assert(route is Blocked);
    }

    #[cfg(cockpit_verus_negative)]
    fn partial_bound_progress_can_start_a_fresh_install() {
        let route = public_install_rerun(
            Some("source_only_release"), Some(""),
            FileObservation::Regular, FileObservation::Absent,
        );
        proof {
            assert(route is Fresh);
        }
    }
}
