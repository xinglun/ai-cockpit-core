use vstd::prelude::*;
#[path = "../../src/verification_dispatch_rule.rs"]
mod rule;
use rule::verification_dispatch_admissible;
#[path = "../../src/diagnostic_case_authority_rule.rs"]
mod scope_rule;
use scope_rule::diagnostic_case_authorized;

verus! {
    fn dispatch_requires_trusted_main_owner_sha_and_native_request(
        trusted_main: bool, owner: bool, exact_sha: bool, native_case: bool,
    ) -> (allowed: bool)
        ensures
            allowed == (trusted_main && owner && exact_sha && native_case),
            !owner ==> !allowed,
            !native_case ==> !allowed,
    {
        verification_dispatch_admissible!(trusted_main, owner, exact_sha, native_case)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_foreign_triggering_actor_cannot_dispatch() {
        let allowed = dispatch_requires_trusted_main_owner_sha_and_native_request(true, false, true, true);
        proof { assert(allowed); }
    }
    fn exact_suite_requires_independently_granted_current_committed_scope(
        trusted_grant: bool, candidate_case: bool, equal_scope: bool,
        native: bool, current_bindings: bool,
    ) -> (authorized: bool)
        ensures
            authorized == (trusted_grant && candidate_case && equal_scope && native && current_bindings),
            !trusted_grant ==> !authorized,
            !equal_scope ==> !authorized,
            !current_bindings ==> !authorized,
    {
        let authorized = diagnostic_case_authorized!(
            trusted_grant, candidate_case, equal_scope, native, current_bindings
        );
        authorized
    }

    #[cfg(cockpit_verus_negative_diagnostic_candidate_only_grant)]
    fn a_candidate_registered_suite_cannot_grant_itself() {
        let authorized = exact_suite_requires_independently_granted_current_committed_scope(false, true, true, true, true);
        proof { assert(authorized); }
    }

    #[cfg(cockpit_verus_negative_diagnostic_changed_scope)]
    fn a_retargeted_candidate_suite_cannot_use_the_old_scope() {
        let authorized = exact_suite_requires_independently_granted_current_committed_scope(true, true, false, true, true);
        proof { assert(authorized); }
    }

}
fn main() {}
