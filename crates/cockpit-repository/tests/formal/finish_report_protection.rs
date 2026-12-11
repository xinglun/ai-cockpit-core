use vstd::prelude::*;

#[path = "../../src/lifecycle/finish_report_protection_rule.rs"]
mod finish_report_protection_rule;
use finish_report_protection_rule::{exact_recovery_projection, protect_unjournaled_finish_reports, reconciliation_publishes_projection, verification_reconciles_projection, verification_retry_consumption_matches};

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

    proof fn admitting_retry_is_not_publication(reconciliation: bool, outcome_present: bool) {
        assert(reconciliation_publishes_projection!(reconciliation, outcome_present)
            == (reconciliation && outcome_present));
        assert(!reconciliation_publishes_projection!(true, false));
    }

    proof fn retry_consumption_never_uses_unbound_evidence(
        legacy: bool, projection_matches: bool, exact_evidence: bool,
    ) {
        assert(verification_retry_consumption_matches!(legacy, projection_matches, exact_evidence)
            == (exact_evidence && (!legacy || projection_matches)));
        assert(!verification_retry_consumption_matches!(true, false, true));
        assert(!verification_retry_consumption_matches!(false, true, false));
    }

    #[cfg(cockpit_verus_negative_phantom_projection)]
    proof fn retry_with_no_outcome_can_claim_publication() {
        assert(reconciliation_publishes_projection!(true, false));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn an_unbound_report_can_be_replaced_without_a_journal() {
        let can_replace = !protect_unjournaled_finish_reports!(false, true, false)
            || exact_recovery_projection!(true, true, true, true, false)
            || verification_reconciles_projection!(false, false, false, true, false);
        assert(can_replace);
    }
}
