#[path = "../../src/governance/runtime/declared_rule_review/selection_rule.rs"]
mod selection_rule;
use selection_rule::prepare_project_rule_review;
use vstd::prelude::*;

verus! {
proof fn rule_review_path_requires_execution_and_current_scope(
    execution: bool, scope: bool,
)
    ensures prepare_project_rule_review!(execution, scope) ==> execution && scope,
        !prepare_project_rule_review!(false, scope),
        !prepare_project_rule_review!(execution, false),
{
}

enum ReviewPurpose { PlanOnly, Execute }
enum ScopeExclusion { Match, NoMatch, Unknown }
struct CurrentScopeObservation { included: bool, exclusion: ScopeExclusion }

proof fn typed_rule_review_trigger_requires_execute_and_included_scope(
    purpose: ReviewPurpose, scope: CurrentScopeObservation,
)
    ensures
        prepare_project_rule_review!(purpose => ReviewPurpose::Execute, scope)
            <==> (matches!(purpose, ReviewPurpose::Execute) && scope.included),
{}

#[cfg(cockpit_verus_negative)]
proof fn a_plan_only_run_never_opens_the_rule_review_path() {
    let admitted = prepare_project_rule_review!(false, true);
    assert(admitted);
}
}
