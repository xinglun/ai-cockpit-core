use vstd::prelude::*;

#[path = "../../src/probe_outcome_publish_rule.rs"]
mod rule;
use rule::may_publish_probe_outcome;

verus! {
    proof fn publication_requires_current_unambiguous_nonempty_evidence(
        bound: bool, valid_subject: bool, evidence: bool, conflicts: bool,
    ) ensures
        may_publish_probe_outcome!(bound, valid_subject, evidence, conflicts)
            <==> bound && valid_subject && evidence && !conflicts,
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn stale_or_conflicting_evidence_can_be_published() {
        let stale = may_publish_probe_outcome!(false, true, true, false);
        let conflicting = may_publish_probe_outcome!(true, true, true, true);
        assert(stale || conflicting);
    }
}
