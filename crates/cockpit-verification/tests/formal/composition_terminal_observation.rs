use vstd::prelude::*;

#[allow(unused_macros)]

#[path = "../../src/composition_outcome_rule.rs"]
mod rule;

use rule::{composition_node_terminal_unknown, composition_retain_process_custody, composition_runtime_result_unavailable};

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

    enum ObservedCommandResult {
        Succeeded,
        Failed,
        Unknown,
    }

    fn runtime_record_preserves_exact_terminal_observations(
        spawned: bool,
        start_observed: bool,
        timed_out: bool,
        signal: Option<i32>,
        exit_code: Option<i32>,
        result: Option<ObservedCommandResult>,
        passed: bool,
        cleanup_uncertain: bool,
    ) -> (unresolved: bool)
        ensures
            unresolved <==> !timed_out && signal.is_none()
                && (exit_code.is_none() || exit_code == Some(0)) && (
                    ((spawned || start_observed) && (exit_code.is_none() || matches!(result, Some(ObservedCommandResult::Unknown))))
                    || (!(spawned || start_observed) && cleanup_uncertain)
                    || (exit_code == Some(0) && !passed && cleanup_uncertain)),
            timed_out || signal.is_some() || (exit_code.is_some() && exit_code != Some(0)) ==> !unresolved,
            !timed_out && signal.is_none() && exit_code.is_none() && (spawned || start_observed) ==> unresolved,
    {
        composition_runtime_result_unavailable!(spawned, start_observed, timed_out, signal, exit_code, result, passed, cleanup_uncertain)
    }

    #[cfg(cockpit_verus_negative_runtime_terminal)]
    fn observed_start_without_terminal_status_cannot_be_conclusive() {
        let unresolved = runtime_record_preserves_exact_terminal_observations(
            false, true, false, None, None, None, false, false,
        );
        proof { assert(!unresolved); }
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
