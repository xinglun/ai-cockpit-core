use cockpit_core::file_size_policy::FileSizeDisposition;
use cockpit_protocol::RepositoryFileSizeReport;
use std::fmt::Write;

pub(super) fn render(report: &RepositoryFileSizeReport, language: &str) -> String {
    let heading = match language {
        "zh" => "文件大小检查",
        "ja" => "ファイルサイズ検査",
        _ => "File size check",
    };
    if let Some(reason) = &report.unavailable {
        return match language {
            "zh" => format!("{heading}：无法完成（仅报告，未阻断）：{reason}"),
            "ja" => format!("{heading}：実施できません（報告のみ、ブロックなし）：{reason}"),
            _ => format!("{heading}: unavailable (report only, not blocked): {reason}"),
        };
    }

    let mut text = if report.blocked == 0 {
        match language {
            "zh" => format!(
                "{heading}：{} 项警告，{} 项超限仅报告，{} 项既有豁免；未阻断。",
                report.warnings, report.advisory_red, report.grandfathered
            ),
            "ja" => format!(
                "{heading}：警告 {} 件、超過の報告のみ {} 件、既存の適用除外 {} 件。ブロックなし。",
                report.warnings, report.advisory_red, report.grandfathered
            ),
            _ => format!(
                "{heading}: {} warnings, {} over-limit (report only), {} existing exemptions; not blocked.",
                report.warnings, report.advisory_red, report.grandfathered
            ),
        }
    } else {
        match language {
            "zh" => format!(
                "🔴 {heading}已阻断（{} 项）；拆分相关文件，并在同一工作项重新运行。",
                report.blocked
            ),
            "ja" => format!(
                "🔴 {heading}でブロック（{} 件）。対象ファイルを分割し、同じ作業項目で再実行してください。",
                report.blocked
            ),
            _ => format!(
                "🔴 {heading} blocked ({} findings); split the affected files and rerun the same work item.",
                report.blocked
            ),
        }
    };
    for finding in &report.findings {
        let path = &finding.path;
        let bytes = finding.bytes;
        let limit = finding.limit_bytes;
        let green = finding.green_max_bytes;
        let status = disposition_label(finding.disposition, language);
        let _ = match language {
            "zh" => write!(
                text,
                "\n- {path}：{bytes} 字节（上限 {limit}，绿灯目标 ≤ {green}；{status}）"
            ),
            "ja" => write!(
                text,
                "\n- {path}：{bytes} バイト（上限 {limit}、緑の目標 ≤ {green}、{status}）"
            ),
            _ => write!(
                text,
                "\n- {path}: {bytes} bytes (limit {limit}, green target ≤ {green}; {status})"
            ),
        };
    }
    text
}

fn disposition_label(disposition: FileSizeDisposition, language: &str) -> &'static str {
    use FileSizeDisposition::*;
    match (language, disposition) {
        ("zh", Green) => "通过",
        ("zh", Yellow) => "警告",
        ("zh", RedReported) => "超限，仅报告",
        ("zh", RedGrandfathered) => "超限，既有豁免",
        ("zh", RedBlocking) => "超限，已阻断",
        ("ja", Green) => "合格",
        ("ja", Yellow) => "警告",
        ("ja", RedReported) => "超過、報告のみ",
        ("ja", RedGrandfathered) => "超過、既存の適用除外",
        ("ja", RedBlocking) => "超過、ブロック",
        (_, Green) => "passed",
        (_, Yellow) => "warning",
        (_, RedReported) => "over limit, report only",
        (_, RedGrandfathered) => "over limit, existing exemption",
        (_, RedBlocking) => "over limit, blocked",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_core::{Digest, file_size_policy::FileSizeDisposition};
    use cockpit_protocol::RepositoryFileSizeFinding;

    fn report() -> RepositoryFileSizeReport {
        RepositoryFileSizeReport {
            candidate: "candidate".into(),
            comparison_base: "base".into(),
            policy_digest: Digest::sha256_bytes(b"test policy"),
            unavailable: None,
            blocked: 0,
            warnings: 1,
            advisory_red: 1,
            grandfathered: 1,
            findings: vec![RepositoryFileSizeFinding {
                path: "docs/example.md".into(),
                bytes: 120,
                limit_bytes: 100,
                green_max_bytes: 79,
                disposition: FileSizeDisposition::RedReported,
            }],
        }
    }

    #[test]
    fn file_size_report_localizes_status_and_limits_without_changing_facts() {
        let report = report();
        for (language, heading, status, advice, limit) in [
            (
                "en",
                "File size check",
                "report only",
                "not blocked",
                "green target",
            ),
            ("zh", "文件大小检查", "仅报告", "未阻断", "绿灯目标"),
            (
                "ja",
                "ファイルサイズ検査",
                "報告のみ",
                "ブロックなし",
                "緑の目標",
            ),
        ] {
            let text = render(&report, language);
            for expected in [
                heading,
                status,
                advice,
                limit,
                "docs/example.md",
                "120",
                "100",
                "79",
            ] {
                assert!(
                    text.contains(expected),
                    "missing {expected:?} for {language}: {text}"
                );
            }
            assert!(!text.contains("RedReported"), "{text}");
        }
    }

    #[test]
    fn file_size_report_localizes_blocking_and_unavailable_outcomes() {
        let mut report = report();
        report.blocked = 1;
        report.findings[0].disposition = FileSizeDisposition::RedBlocking;
        for (language, warning, retry, unavailable) in [
            ("en", "blocked", "same work item", "unavailable"),
            ("zh", "已阻断", "同一工作项", "无法完成"),
            ("ja", "ブロック", "同じ作業項目", "実施できません"),
        ] {
            report.unavailable = None;
            let blocked = render(&report, language);
            for expected in ["🔴", warning, retry] {
                assert!(
                    blocked.contains(expected),
                    "missing {expected:?}: {blocked}"
                );
            }
            report.unavailable = Some("synthetic diagnostic".into());
            let unknown = render(&report, language);
            assert!(
                unknown.contains(unavailable) && unknown.contains("synthetic diagnostic"),
                "{unknown}"
            );
            assert!(!unknown.contains("🔴"), "{unknown}");
        }
    }
}
