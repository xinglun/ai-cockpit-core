#[path = "../../src/governance/runtime/ordinary_git/readback_rule.rs"]
mod readback_rule;
use readback_rule::{managed_rule_confirmed_readback, retain_confirmed_rule_readback};
use vstd::prelude::*;

verus! {
enum LocalOrdinaryGitSend { Confirmed, Refused, Unconfirmed }

fn report_retained_receipt(sent: LocalOrdinaryGitSend, retained: bool)
    -> (reported: LocalOrdinaryGitSend)
    ensures
        (reported == LocalOrdinaryGitSend::Confirmed) <==>
            sent == LocalOrdinaryGitSend::Confirmed && retained,
        sent == LocalOrdinaryGitSend::Refused ==> reported == LocalOrdinaryGitSend::Refused,
        sent == LocalOrdinaryGitSend::Unconfirmed ==> reported == LocalOrdinaryGitSend::Unconfirmed,
{
    retain_confirmed_rule_readback!(sent, retained)
}

#[cfg(cockpit_verus_negative_receipt)]
fn receipt_write_outage_cannot_report_confirmed() {
    let reported = report_retained_receipt(LocalOrdinaryGitSend::Confirmed, false);
    proof { assert(reported == LocalOrdinaryGitSend::Confirmed); }
}

proof fn confirmed_typed_readback_requires_exact_tip_raw_bytes_and_destination(
    tip: bool, bytes: bool, endpoint: bool, repository: bool, reference: bool,
)
    ensures
        managed_rule_confirmed_readback!(tip, bytes, endpoint, repository, reference)
            == (tip && bytes && endpoint && repository && reference),
        !managed_rule_confirmed_readback!(tip, false, endpoint, repository, reference),
{
}

proof fn actual_rule_readback_values_require_the_exact_tip_bytes_and_destination(
    tip: u128, expected_tip: u128, bytes: u128, expected_bytes: u128,
    endpoint: u128, expected_endpoint: u128, repository: u128, expected_repository: u128,
    reference: u128, expected_reference: u128,
)
    ensures
        managed_rule_confirmed_readback!(tip, expected_tip, bytes, expected_bytes, endpoint, expected_endpoint,
            repository, expected_repository, reference, expected_reference)
            <==> (tip == expected_tip && bytes == expected_bytes && endpoint == expected_endpoint
                && repository == expected_repository && reference == expected_reference),
{
}

#[cfg(cockpit_verus_negative)]
proof fn exact_tip_alone_can_confirm_wrong_rule_bytes() {
    let confirmed = managed_rule_confirmed_readback!(true, false, true, true, true);
    assert(confirmed);
}
}
