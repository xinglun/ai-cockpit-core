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

proof fn actual_prepared_subject_and_configured_gate_bind_all_identity_values(
    file: u128, expected_file: u128, model: u128, expected_model: u128,
    work_item: u128, expected_work_item: u128, repo: u128, expected_repo: u128,
    endpoint: u128, expected_endpoint: u128, parent: u128, expected_parent: u128,
    rule: u128, expected_rule: u128, current: bool,
)
    ensures
        same_prepared_subject!(file, expected_file, model, expected_model, work_item, expected_work_item, repo, expected_repo)
            <==> (file == expected_file && model == expected_model && work_item == expected_work_item && repo == expected_repo),
        same_configured_review_gate!(repo, expected_repo, work_item, expected_work_item, file, expected_file,
            endpoint, expected_endpoint, parent, expected_parent, rule, expected_rule, current)
            <==> (repo == expected_repo && work_item == expected_work_item && file == expected_file
                && endpoint == expected_endpoint && parent == expected_parent && rule == expected_rule && current),
{
}

#[cfg(cockpit_verus_negative)]
proof fn a_copied_contract_can_prepare_for_a_different_work_item() {
    let admitted = same_prepared_subject!(true, false, true);
    assert(admitted);
}
}
