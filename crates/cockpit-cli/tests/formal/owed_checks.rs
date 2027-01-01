use vstd::prelude::*;

#[path = "../../src/workspace_package_runner/owed_checks_rule.rs"]
mod rule;
#[path = "../../src/workspace_package_runner/required_tests_rule.rs"]
mod name_rule;

use name_rule::name_verdict;
use rule::{judge_check, plan_check};

name_verdict!(verus);

verus! {

    enum OwedPlan {
        NotOwed,
        LeftToPackageRun,
        RunExact,
        NotRun,
    }

    enum CheckVerdict {
        Covered,
        Failed,
        NotRun,
    }

    spec fn every_name_passed(names: Seq<NameVerdict>) -> bool {
        names.len() > 0 && forall |i: int| 0 <= i < names.len() ==> names[i] is Passed
    }

    fn all_passed(names: &[NameVerdict]) -> (result: bool)
        ensures result <==> every_name_passed(names@),
    {
        let mut index = 0;
        while index < names.len()
            invariant
                0 <= index <= names.len(),
                forall |i: int| 0 <= i < index ==> names@[i] is Passed,
            decreases names.len() - index,
        {
            if !matches!(names[index], NameVerdict::Passed) { return false; }
            index += 1;
        }
        names.len() > 0
    }

    fn planned(matched: bool, selected: bool, prerequisites_passed: bool, host_applicable: bool) -> (plan: OwedPlan)
        ensures
            plan is NotOwed <==> !matched,
            plan is LeftToPackageRun <==> matched && host_applicable && selected,
            plan is RunExact <==> matched && host_applicable && !selected && prerequisites_passed,
    {
        plan_check!(matched, selected, prerequisites_passed, host_applicable)
    }

    fn judged(
        target_present: bool,
        prerequisites_proven: bool,
        started: bool,
        command_succeeded: bool,
        names: &[NameVerdict],
    ) -> (verdict: CheckVerdict)
        ensures
            verdict is Covered <==> target_present && prerequisites_proven && started
                && command_succeeded && every_name_passed(names@),
            !target_present ==> verdict is Failed,
            target_present && !started ==> verdict is NotRun,
            target_present && started ==> !(verdict is NotRun),
    {
        judge_check!(target_present, prerequisites_proven, started, command_succeeded, names, all_passed)
    }

    fn matched_applicable_duty_is_never_dropped(selected: bool, prerequisites_passed: bool)
    {
        let matched = planned(true, selected, prerequisites_passed, true);
        assert(!(matched is NotOwed));
        assert(selected ==> matched is LeftToPackageRun);
        let unmatched = planned(false, selected, prerequisites_passed, true);
        assert(unmatched is NotOwed);
    }

    fn covered_exactly_when_all_names_passed(
        target_present: bool,
        prerequisites_proven: bool,
        started: bool,
        command_succeeded: bool,
        names: &[NameVerdict],
    )
    {
        let ghost expected = target_present && prerequisites_proven && started && command_succeeded
            && every_name_passed(names@);
        let verdict = judged(target_present, prerequisites_proven, started, command_succeeded, names);
        assert(verdict is Covered <==> expected);
    }

    fn owed_rejections_hold()
    {
        let passed = [NameVerdict::Passed];
        let absent = judged(false, true, true, true, &passed);
        assert(absent is Failed);
        let unstarted = judged(true, true, false, true, &passed);
        assert(unstarted is NotRun);
        let unproven = judged(true, false, true, true, &passed);
        assert(unproven is Failed);
        let unsuccessful = judged(true, true, true, false, &passed);
        assert(unsuccessful is Failed);
        let empty: [NameVerdict; 0] = [];
        let nothing = judged(true, true, true, true, &empty);
        assert(nothing is Failed);
    }

    #[cfg(cockpit_verus_negative)]
    fn selection_or_partial_result_never_covers()
    {
        let names = [NameVerdict::Passed, NameVerdict::NotRun];
        let verdict = judged(true, true, true, true, &names);
        assert(verdict is Covered);
    }

    #[cfg(cockpit_verus_negative_owed_prerequisite)]
    fn unproven_prerequisite_never_covers()
    {
        let names = [NameVerdict::Passed];
        let verdict = judged(true, false, true, true, &names);
        assert(verdict is Covered);
    }

    #[cfg(cockpit_verus_negative_owed_absent_target)]
    fn absent_target_is_not_not_run()
    {
        let names: [NameVerdict; 0] = [];
        let verdict = judged(false, true, false, false, &names);
        assert(verdict is NotRun);
    }
}

fn main() {}
