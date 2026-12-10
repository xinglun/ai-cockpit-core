use vstd::prelude::*;

#[path = "../../src/lifecycle/finish_report_protection_rule.rs"]
mod finish_report_protection_rule;
use finish_report_protection_rule::{exact_recovery_projection, protect_unjournaled_finish_reports, verification_reconciles_projection};

verus! {
    proof fn unbound_reports_stop_finish_without_a_journal(reports: bool) {
        assert(protect_unjournaled_finish_reports!(false, reports, false) == reports);
    }

    proof fn an_owned_publication_has_no_additional_preservation_stop(journaled: bool, reports: bool) {
        assert(!protect_unjournaled_finish_reports!(journaled, reports, true));
        assert(!protect_unjournaled_finish_reports!(true, reports, false));
    }

    proof fn renewal_requires_the_exact_predecessor(
        identity: bool, recoverable: bool, evidence: bool, json: bool, markdown: bool,
    ) {
        assert(exact_recovery_projection!(identity, recoverable, evidence, json, markdown)
            == (identity && recoverable && evidence && json && markdown));
        assert(!exact_recovery_projection!(true, true, true, true, false));
    }

    proof fn ordinary_first_pass_only_reconciles_an_existing_projection(
        retry: bool, amendment: bool, rebound: bool, first_green: bool, present: bool,
    ) {
        assert(verification_reconciles_projection!(retry, amendment, rebound, first_green, present)
            == (retry || amendment || rebound || (first_green && present)));
        assert(!verification_reconciles_projection!(false, false, false, true, false));
        assert(verification_reconciles_projection!(true, false, false, false, false));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn an_unbound_report_can_be_replaced_without_a_journal() {
        let can_replace = !protect_unjournaled_finish_reports!(false, true, false)
            || exact_recovery_projection!(true, true, true, true, false)
            || verification_reconciles_projection!(false, false, false, true, false);
        assert(can_replace);
    }
}
