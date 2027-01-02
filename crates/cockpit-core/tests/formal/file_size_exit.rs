use vstd::prelude::*;

#[path = "../../src/file_size_exit_rule.rs"]
mod rule;

use rule::{
    classify_file_size, core_identity_observed, core_identity_paths, file_size_exit,
    retains_core_size_policy,
};

verus! {
    enum FileSizeRedAction { ReportOnly, Block }

    enum FileSizeDisposition {
        Green,
        Yellow,
        RedReported,
        RedGrandfathered,
        RedBlocking,
    }

    spec fn same_path_debt_covers(previous: Option<u64>, current: u64) -> bool {
        match previous {
            Some(bytes) => bytes >= current,
            None => false,
        }
    }

    fn classify_file_size(
        yellow: u64,
        red: u64,
        current: u64,
        previous: Option<u64>,
        action: FileSizeRedAction,
    ) -> (disposition: FileSizeDisposition)
        requires 0 < yellow < red,
        ensures
            (disposition is Green) <==> current < yellow,
            (disposition is Yellow) <==> yellow <= current <= red,
            (disposition is RedGrandfathered) <==> current > red
                && same_path_debt_covers(previous, current),
            (disposition is RedReported) <==> current > red
                && !same_path_debt_covers(previous, current)
                && action == FileSizeRedAction::ReportOnly,
            (disposition is RedBlocking) <==> current > red
                && !same_path_debt_covers(previous, current)
                && action == FileSizeRedAction::Block,
            action == FileSizeRedAction::ReportOnly ==> !(disposition is RedBlocking),
    {
        classify_file_size!(yellow, red, current, previous, action)
    }

    enum FileSizeExit {
        Continue,
        RetryObservation,
        RepairAndRetry,
    }

    fn select_file_size_exit(action: FileSizeRedAction, unavailable: Option<&str>, blocked: usize) -> (exit: FileSizeExit)
        ensures
            (exit is RetryObservation) <==> action == FileSizeRedAction::Block && unavailable.is_some(),
            (exit is RepairAndRetry) <==> action == FileSizeRedAction::Block && unavailable.is_none() && blocked != 0,
            (exit is Continue) <==> action == FileSizeRedAction::ReportOnly || (unavailable.is_none() && blocked == 0),
    {
        file_size_exit!(action, unavailable, blocked)
    }

    fn either_committed_identity_retains_the_fixed_core_budget(
        baseline_is_core: bool,
        candidate_is_core: bool,
    ) -> (required: bool)
        ensures
            baseline_is_core ==> required,
            candidate_is_core ==> required,
            required ==> baseline_is_core || candidate_is_core,
    {
        retains_core_size_policy!(baseline_is_core, candidate_is_core)
    }

    enum ObservedKind { Regular, Other, Missing }

    spec fn is_regular(observed: Map<Seq<char>, ObservedKind>, path: Seq<char>) -> bool {
        observed.dom().contains(path) && observed[path] is Regular
    }

    spec fn committed_core_identity(observed: Map<Seq<char>, ObservedKind>) -> bool {
        is_regular(observed, "crates/cockpit-cli/Cargo.toml"@)
            && is_regular(observed, "crates/cockpit-verification/Cargo.toml"@)
    }

    fn committed_core_from_observed_paths<F: Fn(&'static str) -> bool>(
        observer: F, Ghost(observed): Ghost<Map<Seq<char>, ObservedKind>>,
    ) -> (core: bool)
        requires
            forall|path: &'static str| observer.requires((path,)),
            forall|path: &'static str, result: bool| observer.ensures((path,), result)
                ==> result == is_regular(observed, path@),
        ensures core == committed_core_identity(observed),
    {
        let paths = core_identity_paths!();
        core_identity_observed!(paths, observer)
    }

    fn either_typed_committed_identity_retains_budget<F: Fn(&'static str) -> bool, G: Fn(&'static str) -> bool>(
        baseline: F, candidate: G,
        Ghost(baseline_observed): Ghost<Map<Seq<char>, ObservedKind>>,
        Ghost(candidate_observed): Ghost<Map<Seq<char>, ObservedKind>>,
    ) -> (required: bool)
        requires
            forall|path: &'static str| baseline.requires((path,)),
            forall|path: &'static str| candidate.requires((path,)),
            forall|path: &'static str, result: bool| baseline.ensures((path,), result)
                ==> result == is_regular(baseline_observed, path@),
            forall|path: &'static str, result: bool| candidate.ensures((path,), result)
                ==> result == is_regular(candidate_observed, path@),
        ensures required == (committed_core_identity(baseline_observed)
            || committed_core_identity(candidate_observed)),
    {
        let before = committed_core_from_observed_paths(baseline, Ghost(baseline_observed));
        let after = committed_core_from_observed_paths(candidate, Ghost(candidate_observed));
        retains_core_size_policy!(before, after)
    }

    #[cfg(cockpit_verus_negative_core_identity_missing)]
    fn a_missing_second_identity_can_be_core() {
        let observer = |path: &'static str| -> (regular: bool)
            ensures regular == (path@ == "crates/cockpit-cli/Cargo.toml"@),
        {
            let kind = if path == "crates/cockpit-cli/Cargo.toml" {
                Some(ObservedKind::Regular)
            } else { None };
            match kind { Some(ObservedKind::Regular) => true, _ => false }
        };
        let paths = core_identity_paths!();
        let core = core_identity_observed!(paths, observer);
        assert(!core);
        assert(core);
    }

    #[cfg(cockpit_verus_negative_core_identity_nonregular)]
    fn a_nonregular_second_identity_can_be_core() {
        let observer = |path: &'static str| -> (regular: bool)
            ensures regular == (path@ == "crates/cockpit-cli/Cargo.toml"@),
        {
            let kind = if path == "crates/cockpit-cli/Cargo.toml" {
                Some(ObservedKind::Regular)
            } else if path == "crates/cockpit-verification/Cargo.toml" {
                Some(ObservedKind::Other)
            } else { None };
            match kind { Some(ObservedKind::Regular) => true, _ => false }
        };
        let paths = core_identity_paths!();
        let core = core_identity_observed!(paths, observer);
        assert(!core);
        assert(core);
    }

    fn a_repaired_file_can_continue_in_the_same_flow() {
        let initial = select_file_size_exit(FileSizeRedAction::Block, None, 1);
        let repaired = select_file_size_exit(FileSizeRedAction::Block, None, 0);
        let recovered = select_file_size_exit(FileSizeRedAction::Block, None, 0);
        proof {
            assert(initial is RepairAndRetry);
            assert(repaired is Continue);
            assert(recovered is Continue);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn an_unobserved_hard_gate_can_continue() {
        let exit = select_file_size_exit(FileSizeRedAction::Block, Some("observation unavailable"), 0);
        proof {
            assert(exit is Continue);
        }
    }
}

fn main() {}
