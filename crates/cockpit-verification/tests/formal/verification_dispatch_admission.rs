use vstd::prelude::*;
#[path = "../../src/verification_dispatch_rule.rs"]
mod rule;
use rule::verification_dispatch_admissible;

verus! {
    fn dispatch_requires_trusted_main_owner_sha_and_native_case(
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
        let allowed = dispatch_requires_trusted_main_owner_sha_and_native_case(true, false, true, true);
        proof { assert(allowed); }
    }
}
fn main() {}
