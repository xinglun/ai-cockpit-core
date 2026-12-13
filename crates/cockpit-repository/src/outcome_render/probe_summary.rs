use cockpit_protocol::probe_outcome::ProbeOutcomeSummary;

pub(super) fn render(summary: &ProbeOutcomeSummary, language: &str) -> String {
    let facts = summary.facts();
    let observed = facts.observed.len();
    let updated = facts.updated.len();
    let remaining = facts.remaining.len();
    match language {
        "zh" => format!(
            "检查记录：发现 {observed} 项，记录更新 {updated} 项，记录仍有问题 {remaining} 项。"
        ),
        "ja" => format!(
            "確認記録: 検出 {observed} 件、更新の記録 {updated} 件、残件の記録 {remaining} 件。"
        ),
        _ => format!(
            "Probe evidence: {observed} observed, {updated} recorded updates, {remaining} recorded remaining."
        ),
    }
}
