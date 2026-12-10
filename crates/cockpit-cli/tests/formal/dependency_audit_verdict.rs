use vstd::prelude::*;

#[path = "../../src/dependency_audit_verdict.rs"]
mod rule;

use rule::dependency_audit_verdict;

verus! {
    fn conclude(consistent: bool, findings: bool, status: Option<i32>) -> (answer: Option<bool>)
        ensures
            answer == Some(true) <==> consistent && !findings && status == Some(0),
            answer == Some(false) <==> consistent && findings && status == Some(1),
            findings ==> answer != Some(true),
    {
        dependency_audit_verdict!(consistent, findings, status)
    }

    #[cfg(cockpit_verus_negative)]
    fn finding_can_be_reported_clean() {
        let answer = conclude(true, true, Some(1));
        proof {
            assert(answer == Some(true));
        }
    }
}

fn main() {}
