use vstd::prelude::*;

#[path = "../../src/dependency_audit_verdict.rs"]
mod rule;
use rule::{dependency_audit_report_verdict, dependency_audit_verdict};

verus! {
    enum DependencyAuditVerdict {
        Clean,
        Vulnerabilities(usize),
        InconsistentReport,
        StatusMismatch,
    }

    fn audit_report_verdict<T>(
        advisory_count: usize, finding_count: usize, finding_list: &[T],
        findings: bool, status: Option<i32>,
    ) -> (answer: DependencyAuditVerdict)
        ensures
            (answer is Clean) <==> advisory_count != 0 && finding_count == finding_list@.len()
                && findings == (finding_count > 0) && !findings && status == Some(0),
            (answer is Vulnerabilities) <==> advisory_count != 0 && finding_count == finding_list@.len()
                && findings == (finding_count > 0) && findings && status == Some(1),
            answer is Vulnerabilities ==> answer->Vulnerabilities_0 == finding_count,
            (answer is InconsistentReport) <==> advisory_count == 0 || finding_count != finding_list@.len()
                || findings != (finding_count > 0),
            (answer is StatusMismatch) <==> advisory_count != 0 && finding_count == finding_list@.len()
                && findings == (finding_count > 0)
                && (if findings { status != Some(1) } else { status != Some(0) }),
    {
        dependency_audit_verdict!(advisory_count, finding_count, finding_list, findings, status)
    }

    fn conclude<T>(
        advisory_count: usize, finding_count: usize, finding_list: &[T],
        findings: bool, status: Option<i32>,
    ) -> (answer: Option<bool>)
        ensures
            answer == Some(true) <==> advisory_count != 0 && finding_count == finding_list@.len()
                && findings == (finding_count > 0) && !findings && status == Some(0),
            answer == Some(false) <==> advisory_count != 0 && finding_count == finding_list@.len()
                && findings == (finding_count > 0) && findings && status == Some(1),
            findings || finding_count > 0 || finding_list@.len() > 0 ==> answer != Some(true),
            advisory_count == 0 || finding_count != finding_list@.len()
                || findings != (finding_count > 0) ==> answer.is_none(),
    {
        match audit_report_verdict(advisory_count, finding_count, finding_list, findings, status) {
            DependencyAuditVerdict::Clean => Some(true),
            DependencyAuditVerdict::Vulnerabilities(_) => Some(false),
            _ => None,
        }
    }

    struct AdvisoryDatabase { advisory_count: usize }

    struct Vulnerabilities<T> {
        found: bool,
        count: usize,
        list: Vec<T>,
    }

    struct AuditReport<T> {
        database: AdvisoryDatabase,
        vulnerabilities: Vulnerabilities<T>,
    }

    fn typed_report_verdict<T>(report: AuditReport<T>, status: Option<i32>) -> (answer: DependencyAuditVerdict)
        ensures
            (answer is Clean) <==> report.database.advisory_count > 0
                && report.vulnerabilities.count == 0
                && report.vulnerabilities.list@.len() == 0
                && !report.vulnerabilities.found && status == Some(0),
            (answer is Vulnerabilities) <==> report.database.advisory_count > 0
                && report.vulnerabilities.count > 0
                && report.vulnerabilities.count == report.vulnerabilities.list@.len()
                && report.vulnerabilities.found && status == Some(1),
            answer is Vulnerabilities ==> answer->Vulnerabilities_0 == report.vulnerabilities.count,
            (answer is InconsistentReport) <==> report.database.advisory_count == 0
                || report.vulnerabilities.count != report.vulnerabilities.list@.len()
                || report.vulnerabilities.found != (report.vulnerabilities.count > 0),
            (answer is StatusMismatch) <==> report.database.advisory_count > 0
                && report.vulnerabilities.count == report.vulnerabilities.list@.len()
                && report.vulnerabilities.found == (report.vulnerabilities.count > 0)
                && (if report.vulnerabilities.count > 0 { status != Some(1) } else { status != Some(0) }),
    {
        dependency_audit_report_verdict!(report, status)
    }

    fn sample_report(advisory_count: usize, count: usize, found: bool, one_finding: bool)
        -> (report: AuditReport<u8>)
        ensures report.database.advisory_count == advisory_count,
            report.vulnerabilities.count == count,
            report.vulnerabilities.found == found,
            report.vulnerabilities.list@.len() == if one_finding { 1nat } else { 0nat },
    {
        let mut list = Vec::<u8>::new();
        if one_finding { list.push(7); }
        AuditReport { database: AdvisoryDatabase { advisory_count },
            vulnerabilities: Vulnerabilities { found, count, list } }
    }

    fn actual_typed_report_classifies_consistent_and_inconsistent_inputs() {
        let clean = typed_report_verdict(sample_report(2, 0, false, false), Some(0));
        let found = typed_report_verdict(sample_report(2, 1, true, true), Some(1));
        let empty = typed_report_verdict(sample_report(0, 0, false, false), Some(0));
        let too_short = typed_report_verdict(sample_report(2, 1, true, false), Some(1));
        let too_long = typed_report_verdict(sample_report(2, 0, false, true), Some(0));
        let false_found = typed_report_verdict(sample_report(2, 1, false, true), Some(0));
        let true_found = typed_report_verdict(sample_report(2, 0, true, false), Some(1));
        let wrong_clean_exit = typed_report_verdict(sample_report(2, 0, false, false), Some(1));
        let wrong_finding_exit = typed_report_verdict(sample_report(2, 1, true, true), Some(0));
        let missing_exit = typed_report_verdict(sample_report(2, 0, false, false), None);
        let other_exit = typed_report_verdict(sample_report(2, 1, true, true), Some(2));
        assert(clean is Clean);
        assert(found is Vulnerabilities && found->Vulnerabilities_0 == 1);
        assert(empty is InconsistentReport);
        assert(too_short is InconsistentReport);
        assert(too_long is InconsistentReport);
        assert(false_found is InconsistentReport);
        assert(true_found is InconsistentReport);
        assert(wrong_clean_exit is StatusMismatch);
        assert(wrong_finding_exit is StatusMismatch);
        assert(missing_exit is StatusMismatch);
        assert(other_exit is StatusMismatch);
    }

    #[cfg(cockpit_verus_negative_audit_empty_database)]
    fn empty_database_can_be_reported_clean() {
        let answer = typed_report_verdict(sample_report(0, 0, false, false), Some(0));
        assert(answer is Clean);
    }

    #[cfg(cockpit_verus_negative_audit_count_list)]
    fn inconsistent_count_list_can_be_reported_clean_or_vulnerable() {
        let too_short = typed_report_verdict(sample_report(2, 1, true, false), Some(1));
        let too_long = typed_report_verdict(sample_report(2, 0, false, true), Some(0));
        assert((too_short is Vulnerabilities) || (too_long is Clean));
    }

    #[cfg(cockpit_verus_negative_audit_found_flag)]
    fn inconsistent_found_flag_can_be_reported_clean_or_vulnerable() {
        let false_found = typed_report_verdict(sample_report(2, 1, false, true), Some(0));
        let true_found = typed_report_verdict(sample_report(2, 0, true, false), Some(1));
        assert((false_found is Clean) || (true_found is Vulnerabilities));
    }

    #[cfg(cockpit_verus_negative_audit_exit_mismatch)]
    fn inconsistent_exit_can_be_reported_clean_or_vulnerable() {
        let wrong_clean_exit = typed_report_verdict(sample_report(2, 0, false, false), Some(1));
        let wrong_finding_exit = typed_report_verdict(sample_report(2, 1, true, true), Some(0));
        let missing_exit = typed_report_verdict(sample_report(2, 0, false, false), None);
        let other_exit = typed_report_verdict(sample_report(2, 1, true, true), Some(2));
        assert((wrong_clean_exit is Clean) || (wrong_finding_exit is Vulnerabilities)
            || (missing_exit is Clean) || (other_exit is Vulnerabilities));
    }

    #[cfg(cockpit_verus_negative)]
    fn finding_can_be_reported_clean() {
        let answer = conclude(1, 1, &[1u8], true, Some(1));
        proof {
            assert(answer == Some(true));
        }
    }
}

fn main() {}
