use vstd::prelude::*;

#[path = "../../src/executable_link/rule.rs"]
mod rule;
use rule::executable_link_admitted;

verus! {
    fn admitted(
        declared_inside: bool,
        target_inside: bool,
        target_installed: bool,
    ) -> (allowed: bool)
        ensures
            allowed && !declared_inside ==> !target_inside,
            allowed && declared_inside && !target_inside ==> target_installed,
            declared_inside == target_inside ==> allowed,
    {
        executable_link_admitted!(declared_inside, target_inside, target_installed)
    }

    fn a_link_never_crosses_the_boundary_unconfirmed() {
        let within = admitted(true, true, false);
        let installed_tool = admitted(true, false, true);
        proof {
            assert(within);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn an_outside_name_cannot_run_repository_content() {
        let allowed = admitted(false, true, true);
        proof {
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_executable_link_outward)]
    fn a_repository_link_cannot_reach_an_uninstalled_file() {
        let allowed = admitted(true, false, false);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
