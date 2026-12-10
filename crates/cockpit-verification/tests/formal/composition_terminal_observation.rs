use vstd::prelude::*;

#[allow(unused_macros)]

#[path = "../../src/composition_outcome_rule.rs"]
mod rule;

use rule::{composition_node_terminal_unknown, composition_retain_process_custody};

verus! {
    fn terminal_evidence_unresolved(
        observed_failure: bool,
        terminal_exit_present: bool,
        may_have_started: bool,
        explicit_unknown: bool,
        success_with_cleanup_only: bool,
        cleanup_unconfirmed: bool,
    ) -> (answer: (bool, bool))
        ensures
            answer.0 <==> !observed_failure && (
                explicit_unknown || (may_have_started && !terminal_exit_present)
                    || success_with_cleanup_only),
            observed_failure ==> !answer.0,
            !observed_failure && may_have_started && !terminal_exit_present ==> answer.0,
            !observed_failure && success_with_cleanup_only ==> answer.0,
            answer.1 <==> answer.0 || cleanup_unconfirmed,
            observed_failure && cleanup_unconfirmed ==> !answer.0 && answer.1,
    {
        let unresolved = composition_node_terminal_unknown!(
            observed_failure,
            terminal_exit_present,
            may_have_started,
            explicit_unknown,
            success_with_cleanup_only
        );
        let retained = composition_retain_process_custody!(unresolved, cleanup_unconfirmed);
        (unresolved, retained)
    }

    #[cfg(cockpit_verus_negative)]
    fn started_without_terminal_exit_can_be_conclusive() {
        let (unresolved, _) = terminal_evidence_unresolved(false, false, true, false, false, false);
        proof {
            assert(!unresolved);
        }
    }
}

fn main() {}
