#[path = "../../src/local_candidate/scope_rule.rs"]
mod scope_rule;
use scope_rule::candidate_source_path_allowed;
use vstd::prelude::*;

verus! {
proof fn local_rule_custody_cannot_expand_ordinary_material_or_rule_scope(
    rule_only: bool, managed: bool, exact_rule_path: bool,
)
    ensures
        candidate_source_path_allowed!(rule_only, managed, exact_rule_path)
            <==> if rule_only { exact_rule_path } else { !managed },
        !candidate_source_path_allowed!(false, true, true),
        !candidate_source_path_allowed!(true, true, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn ordinary_material_may_freeze_the_project_rule() {
    let admitted = candidate_source_path_allowed!(false, true, true);
    assert(admitted);
}
}
