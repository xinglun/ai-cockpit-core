use vstd::prelude::*;

#[path = "../../src/lifecycle/finish_report_protection_rule.rs"]
mod finish_report_protection_rule;
use finish_report_protection_rule::protect_finish_reports_after_reopen;

verus! {
    proof fn reopened_reports_are_only_admitted_as_exact_predecessors(
        journal: bool,
        reports: bool,
        reconciled_projection: bool,
        exact_reopen: bool,
    ) {
        let protected = protect_finish_reports_after_reopen!(
            journal,
            reports,
            reconciled_projection,
            exact_reopen
        );
        if !journal && reports && !reconciled_projection {
            assert(protected == !exact_reopen);
        }
        if journal || !reports || reconciled_projection {
            assert(!protected);
        }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unbound_reopened_reports_cannot_admit_a_new_finish() {
        assert(!protect_finish_reports_after_reopen!(false, true, false, false));
    }
}
