use vstd::prelude::*;

#[path = "../../src/workspace_package_runner/required_tests_rule.rs"]
mod rule;

use rule::{judge_name, name_verdict, obligation_met};

name_verdict!(verus);

verus! {
    #[derive(Clone, Copy)]
    enum TargetState {
        Absent,
        NotStarted,
        Unlaunched,
        Started,
    }


    #[derive(Clone, Copy)]
    enum Attribution {
        Release,
        Formal,
        Unattributed,
    }

    #[derive(Clone, Copy)]
    enum Context {
        Release,
        Formal,
    }

    struct NameFacts {
        obligated: bool,
        unique: bool,
        state: TargetState,
        binding_matches: bool,
        record_complete: bool,
        ok_lines: u64,
        other_lines: u64,
    }

    spec fn bound_complete_single_ok(facts: NameFacts) -> bool {
        &&& facts.obligated
        &&& facts.unique
        &&& facts.state is Started
        &&& facts.binding_matches
        &&& facts.record_complete
        &&& facts.ok_lines == 1
        &&& facts.other_lines == 0
    }

    fn judged(facts: NameFacts) -> (verdict: NameVerdict)
        ensures
            verdict is Passed <==> bound_complete_single_ok(facts),
            !facts.unique ==> verdict is Failed,
            facts.state is Absent ==> verdict is Failed,
            facts.unique && facts.obligated && facts.state is NotStarted ==> verdict is NotRun,
            facts.unique && facts.state is Unlaunched ==> verdict is Unproven,
            facts.unique && !facts.obligated && facts.state is NotStarted
                ==> verdict is NotApplicable,
            facts.unique && facts.state is Started
                && (facts.ok_lines != 1 || facts.other_lines != 0) ==> verdict is Failed,
            facts.unique && facts.state is Started && facts.ok_lines == 1 && facts.other_lines == 0
                && (!facts.binding_matches || !facts.record_complete) ==> verdict is Unproven,
    {
        judge_name!(
            facts.obligated,
            facts.unique,
            facts.state,
            facts.binding_matches,
            facts.record_complete,
            facts.ok_lines,
            facts.other_lines
        )
    }

    fn met(verdict: NameVerdict, attribution: Attribution, required: Context) -> (result: bool)
        ensures
            result <==> verdict is Passed
                && ((attribution is Release && required is Release)
                    || (attribution is Formal && required is Formal)),
            attribution is Unattributed ==> !result,
    {
        obligation_met!(verdict, attribution, required)
    }

    fn passed_exactly_when_bound_complete_single_ok(facts: NameFacts)
    {
        let ghost expected = bound_complete_single_ok(facts);
        let verdict = judged(facts);
        assert(verdict is Passed <==> expected);
    }

    fn rejections_and_presence_hold(ok_lines: u64, other_lines: u64)
    {
        let absent = judged(NameFacts {
            obligated: true, unique: true, state: TargetState::Absent,
            binding_matches: true, record_complete: true, ok_lines, other_lines,
        });
        assert(absent is Failed);
        let unstarted = judged(NameFacts {
            obligated: true, unique: true, state: TargetState::NotStarted,
            binding_matches: true, record_complete: true, ok_lines, other_lines,
        });
        assert(unstarted is NotRun);
        let duplicated = judged(NameFacts {
            obligated: true, unique: false, state: TargetState::Started,
            binding_matches: true, record_complete: true, ok_lines, other_lines,
        });
        assert(duplicated is Failed);
        let complete = judged(NameFacts {
            obligated: true, unique: true, state: TargetState::Started,
            binding_matches: true, record_complete: true, ok_lines: 1, other_lines: 0,
        });
        assert(complete is Passed);
        let unattributed = met(complete, Attribution::Unattributed, Context::Release);
        assert(!unattributed);
        let release_as_formal = met(complete, Attribution::Release, Context::Formal);
        assert(!release_as_formal);
        let formal_as_release = met(complete, Attribution::Formal, Context::Release);
        assert(!formal_as_release);
        let release = met(complete, Attribution::Release, Context::Release);
        assert(release);
    }

    #[cfg(cockpit_verus_negative)]
    fn defective_evidence_never_passes()
    {
        let verdict = judged(NameFacts {
            obligated: true, unique: true, state: TargetState::Started,
            binding_matches: true, record_complete: false, ok_lines: 1, other_lines: 0,
        });
        assert(verdict is Passed);
    }

    #[cfg(cockpit_verus_negative_required_test_absent_target)]
    fn unstarted_is_not_run_but_absent_target_fails()
    {
        let verdict = judged(NameFacts {
            obligated: true, unique: true, state: TargetState::Absent,
            binding_matches: true, record_complete: true, ok_lines: 0, other_lines: 0,
        });
        assert(verdict is NotRun);
    }
}

fn main() {}
