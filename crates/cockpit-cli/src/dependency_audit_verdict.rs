pub(crate) enum DependencyAuditVerdict {
    Clean,
    Vulnerabilities(usize),
    InconsistentReport,
    StatusMismatch,
}

macro_rules! dependency_audit_verdict {
    ($advisory_count:expr, $finding_count:expr, $finding_list:expr, $findings:expr, $status:expr) => {{
        let advisory_count = $advisory_count;
        let finding_count = $finding_count;
        let findings = $findings;
        if advisory_count == 0
            || finding_count != $finding_list.len()
            || findings != (finding_count > 0)
        {
            DependencyAuditVerdict::InconsistentReport
        } else if findings {
            if matches!($status, Some(1)) {
                DependencyAuditVerdict::Vulnerabilities(finding_count)
            } else {
                DependencyAuditVerdict::StatusMismatch
            }
        } else if matches!($status, Some(0)) {
            DependencyAuditVerdict::Clean
        } else {
            DependencyAuditVerdict::StatusMismatch
        }
    }};
}

pub(crate) use dependency_audit_verdict;

macro_rules! dependency_audit_report_verdict {
    ($report:expr, $status:expr) => {{
        let report = $report;
        let findings = report.vulnerabilities;
        dependency_audit_verdict!(
            report.database.advisory_count,
            findings.count,
            findings.list.as_slice(),
            findings.found,
            $status
        )
    }};
}

pub(crate) use dependency_audit_report_verdict;
