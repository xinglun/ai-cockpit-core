use vstd::prelude::*;

#[path = "../../src/governance/runtime/managed_project_effect/object_effect_lifecycle_rule.rs"]
mod rule;
use rule::object_effect_step;

verus! {
    enum ObjectEffectStep<T> {
        Return(T),
        Invoke,
        Reconcile,
    }

    fn original_attempt_never_replays_and_exact_terminal_is_preserved(
        fresh_claim: bool, terminal: Option<bool>,
    ) -> (step: ObjectEffectStep<bool>)
        ensures
            (matches!(step, ObjectEffectStep::Invoke)) <==>
                fresh_claim && terminal.is_none(),
            (matches!(step, ObjectEffectStep::Reconcile)) <==>
                !fresh_claim && terminal.is_none(),
            match step {
                ObjectEffectStep::Return(original) => terminal == Some(original),
                _ => terminal.is_none(),
            },
            (step is Return) <==> terminal.is_some(),
    {
        object_effect_step!(fresh_claim, terminal)
    }

    fn exact_terminal_evidence_is_preserved<T>(
        fresh_claim: bool, terminal: Option<T>,
    ) -> (step: ObjectEffectStep<T>)
        ensures
            (step is Invoke) <==> fresh_claim && terminal.is_none(),
            (step is Reconcile) <==> !fresh_claim && terminal.is_none(),
            (step is Return) <==> terminal.is_some(),
            match step {
                ObjectEffectStep::Return(original) => terminal == Some(original),
                _ => terminal.is_none(),
            },
    {
        object_effect_step!(fresh_claim, terminal)
    }

    #[cfg(cockpit_verus_negative)]
    fn reopen_cannot_invoke_or_rewrite_terminal() {
        let unresolved = original_attempt_never_replays_and_exact_terminal_is_preserved(false, None);
        let rejected = original_attempt_never_replays_and_exact_terminal_is_preserved(false, Some(false));
        proof { assert(matches!(unresolved, ObjectEffectStep::Invoke) ||
            matches!(rejected, ObjectEffectStep::Return(true))); }
    }
}

fn main() {}
