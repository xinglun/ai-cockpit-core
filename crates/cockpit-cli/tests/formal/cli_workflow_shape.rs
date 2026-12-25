use vstd::prelude::*;

#[path = "../../src/repository_gate_inventory/cli_workflow_shape_rule.rs"]
mod rule;

verus! {
    enum Enrollment {
        Current(Seq<u8>),
        Retired { sha: Seq<u8>, exact_evidence: bool },
    }

    spec fn exact_digest(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

    proof fn changed_cli_shape_requires_reviewed_baseline_and_exact_evidence(
        reviewed: bool,
        current_digest: Seq<u8>,
        legacy_digest: Option<Seq<u8>>,
        new_binding: Option<Enrollment>,
        native_exact: bool,
        proof_registered: bool,
        observed_current: Option<Seq<u8>>,
    ) -> (result: (bool, bool))
        ensures
            !reviewed ==> !result.0 && !result.1,
            reviewed && new_binding.is_none() ==> (result.0 == (legacy_digest == Some(current_digest))),
            reviewed && new_binding.is_some() ==>
                (result.0 == (new_binding == Some(Enrollment::Current(current_digest))
                    && native_exact && proof_registered)),
            result.1 == (reviewed && observed_current.is_none() && legacy_digest == Some(current_digest)
                && native_exact && proof_registered),
    {
        let exact_evidence = cli_workflow_exact_evidence!(native_exact, proof_registered);
        let allowed = if new_binding.is_some() && !exact_evidence {
            false
        } else {
            cli_workflow_shape_admission!(reviewed, current_digest, legacy_digest, new_binding, exact_digest)
        };
        (
            allowed,
            cli_workflow_shape_retirement!(reviewed, observed_current, legacy_digest, current_digest,
                exact_evidence, exact_digest),
        )
    }

    #[cfg(cockpit_verus_negative)]
    proof fn changed_shape_without_proof_cannot_use_legacy_fallback() {
        let hash = Seq::<u8>::new(64, |i: int| 97u8);
        let (allowed, _) = changed_cli_shape_requires_reviewed_baseline_and_exact_evidence(
            true, hash, Some(hash), Some(Enrollment::Current(hash)), true, false, Some(hash),
        );
        assert(allowed);
    }

    #[cfg(cockpit_verus_negative_cli_shape_retirement)]
    proof fn a_present_cli_shape_cannot_be_retired() {
        let hash = Seq::<u8>::new(64, |i: int| 97u8);
        let (_, retired) = changed_cli_shape_requires_reviewed_baseline_and_exact_evidence(
            true, hash, Some(hash), None, true, true, Some(hash),
        );
        assert(retired);
    }
}

fn main() {}
