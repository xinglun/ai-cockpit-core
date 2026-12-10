use vstd::prelude::*;

#[path = "../../src/repository_gate_inventory/cli_workflow_shape_rule.rs"]
mod rule;

verus! {
    fn changed_cli_shape_requires_reviewed_baseline_and_exact_evidence(
        reviewed: bool,
        legacy_exact: bool,
        new_binding: Option<bool>,
        native_exact: bool,
        proof_registered: bool,
        absent: bool,
    ) -> (result: (bool, bool))
        ensures
            !reviewed ==> !result.0 && !result.1,
            reviewed && new_binding.is_none() ==> (result.0 == legacy_exact),
            reviewed && new_binding.is_some() ==>
                (result.0 == (new_binding == Some(true) && native_exact && proof_registered)),
            result.1 == (reviewed && absent && legacy_exact && native_exact && proof_registered),
    {
        let binding = match new_binding {
            Some(exact_shape) => Some(exact_shape && cli_workflow_exact_evidence!(native_exact, proof_registered)),
            None => None,
        };
        (
            cli_workflow_shape_admission!(reviewed, legacy_exact, binding),
            cli_workflow_shape_retirement!(reviewed, absent, legacy_exact,
                cli_workflow_exact_evidence!(native_exact, proof_registered)),
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_shape_without_proof_cannot_use_legacy_fallback() {
        let (allowed, _) = changed_cli_shape_requires_reviewed_baseline_and_exact_evidence(
            true, true, Some(true), true, false, false,
        );
        proof {
            assert(allowed);
        }
    }
    #[cfg(cockpit_verus_negative_cli_shape_retirement)]
    fn a_present_cli_shape_cannot_be_retired() {
        let (_, retired) = changed_cli_shape_requires_reviewed_baseline_and_exact_evidence(
            true, true, None, true, true, false,
        );
        proof {
            assert(retired);
        }
    }

}

fn main() {}
