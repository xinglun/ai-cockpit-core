#[path = "../../src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs"]
mod prepared_rule;
use prepared_rule::{same_configured_review_gate, same_prepared_subject};
use vstd::prelude::*;

verus! {
proof fn prepared_review_requires_exact_current_work_item(
    contract: bool, work_item: bool, repository: bool,
    subject: bool, destination: bool, candidate: bool, current: bool,
)
    ensures same_prepared_subject!(contract, work_item, repository) == (contract && work_item && repository),
        !same_prepared_subject!(false, work_item, repository),
        !same_prepared_subject!(contract, false, repository),
        !same_prepared_subject!(contract, work_item, false),
        same_configured_review_gate!(subject, destination, candidate, current)
            <==> subject && destination && candidate && current,
        !same_configured_review_gate!(true, true, true, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn a_copied_contract_can_prepare_for_a_different_work_item() {
    let admitted = same_prepared_subject!(true, false, true);
    assert(admitted);
}
}
