use vstd::prelude::*;

#[path = "../../src/verification_attempt_advisory_rule.rs"]
mod rule;

use rule::project_attempt_advisory;

verus! {
    enum VerificationAttemptAdvisory {
        Observed(bool),
        Unavailable,
    }

    fn project(binding: Result<bool, bool>, scan: Result<bool, ()>)
        -> (result: Result<VerificationAttemptAdvisory, bool>)
        ensures
            binding == Err(true) ==> result == Err(true),
            binding == Err(false) ==> result == Err(false),
            binding is Ok && scan is Err ==> result == Ok(VerificationAttemptAdvisory::Unavailable),
            binding is Ok && scan == Ok(true) ==> result == Ok(VerificationAttemptAdvisory::Observed(true)),
            binding is Ok && scan == Ok(false) ==> result == Ok(VerificationAttemptAdvisory::Observed(false)),
    {
        project_attempt_advisory!(binding, |_binding| scan)
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_authoritative_binding_still_produces_advisory_state() {
        let result = project(Err(true), Err(()));
        proof {
            assert(result is Ok);
        }
    }
}

fn main() {}
