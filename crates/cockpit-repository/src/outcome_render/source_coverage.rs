use cockpit_protocol::source_coverage::{
    SourceCoverageAdvisory as Advisory, SourceCoverageUnavailable as Reason,
};

pub(super) fn render(advisory: &Advisory, language: &str) -> String {
    use std::fmt::Write as _;
    let mut body = String::new();
    let label = match language {
        "zh" => "源码覆盖率（参考）",
        "ja" => "ソースカバレッジ（参考）",
        _ => "Source coverage (advisory)",
    };
    let _ = write!(body, "\n\n{label}: ");
    let Advisory::Measured {
        workspace,
        packages,
        measured_changed_files,
        changed_files_with_gaps,
        gaps,
        elapsed_ms,
        required_scenarios_without_declared_check,
    } = advisory
    else {
        let Advisory::NotMeasured { reason } = advisory else {
            return body;
        };
        body.push_str(match (language, reason) {
            ("zh", Reason::NoRuntimeImpact) => "未测量（变更不在采集范围内）。",
            ("zh", Reason::NoMatchingVerification) => {
                "未测量（没有与当前源码和 Contract 匹配的本机采集）。"
            }
            ("zh", Reason::SourceUnconfirmed) => "未测量（源码存在未提交改动）。",
            ("zh", Reason::CollectionFailed) => "未测量（采集失败、工具不可用或超时）。",
            ("zh", Reason::InvalidReport) => "未测量（未取得有效覆盖率报告）。",
            ("ja", Reason::NoRuntimeImpact) => "未計測（変更は計測対象外）。",
            ("ja", Reason::NoMatchingVerification) => {
                "未計測（現ソースと Contract に一致するローカル計測なし）。"
            }
            ("ja", Reason::SourceUnconfirmed) => "未計測（コミットされていないソース変更あり）。",
            ("ja", Reason::CollectionFailed) => {
                "未計測（計測の失敗、ツール不在、またはタイムアウト）。"
            }
            ("ja", Reason::InvalidReport) => "未計測（有効なレポートなし）。",
            (_, Reason::NoRuntimeImpact) => "Not measured: changes not selected for coverage.",
            (_, Reason::NoMatchingVerification) => {
                "Not measured: no local collection matching the current source and Contract."
            }
            (_, Reason::SourceUnconfirmed) => "Not measured: source has uncommitted changes.",
            (_, Reason::CollectionFailed) => {
                "Not measured: collection failed, timed out, or the tool was unavailable."
            }
            (_, Reason::InvalidReport) => "Not measured: no valid coverage report.",
        });
        return body;
    };
    let packages = packages
        .iter()
        .take(32)
        .map(|name| safe_label(name, 64))
        .collect::<Vec<_>>()
        .join(", ");
    let scope = if *workspace {
        match language {
            "zh" => format!("工作区配置有影响，实测包：{packages}"),
            "ja" => format!("ワークスペース設定に影響、計測パッケージ: {packages}"),
            _ => format!("workspace configuration affected; measured packages: {packages}"),
        }
    } else {
        packages
    };
    match language {
        "zh" => {
            let _ = write!(
                body,
                "{scope}，变更文件实测 {measured_changed_files} 个，{changed_files_with_gaps} 个有未执行行或未测量，耗时 {elapsed_ms} ms。"
            );
        }
        "ja" => {
            let _ = write!(
                body,
                "{scope}、変更ファイル {measured_changed_files} 件を計測、未実行行または未計測のファイル {changed_files_with_gaps} 件、{elapsed_ms} ms。"
            );
        }
        _ => {
            let _ = write!(
                body,
                "{scope}; {measured_changed_files} changed files measured; {changed_files_with_gaps} with uncovered lines or unavailable data; {elapsed_ms} ms."
            );
        }
    }
    for gap in gaps.iter().take(5) {
        let path: String = gap
            .path
            .chars()
            .take(160)
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || "/._-".contains(ch) {
                    ch
                } else {
                    '?'
                }
            })
            .collect();
        match (language, gap.uncovered_lines) {
            ("zh", Some(n)) => {
                let _ = write!(body, "\n- {path}：文件内 {n} 行未执行。");
            }
            ("ja", Some(n)) => {
                let _ = write!(body, "\n- {path}: ファイルで {n} 行未実行。");
            }
            (_, Some(n)) => {
                let _ = write!(body, "\n- {path}: {n} unexecuted lines in the file.");
            }
            ("zh", None) => {
                let _ = write!(body, "\n- {path}：没有可用测量。");
            }
            ("ja", None) => {
                let _ = write!(body, "\n- {path}: 計測値なし。");
            }
            (_, None) => {
                let _ = write!(body, "\n- {path}: no measurement.");
            }
        }
    }
    if !required_scenarios_without_declared_check.is_empty() {
        body.push_str(match language {
            "zh" => "\nContract 中没有声明关联必需检查的场景：",
            "ja" => "\nContract で必須チェックに未関連のシナリオ：",
            _ => "\nContract scenarios without a declared required check:",
        });
        for scenario in required_scenarios_without_declared_check.iter().take(5) {
            let _ = write!(body, "\n- {}", safe_label(scenario, 120));
        }
    }
    if !gaps.is_empty() {
        body.push_str(match language {
            "zh" => "\n建议：对照本 WI Contract 的关键场景和预期结果，优先给受影响的授权、状态恢复和防重复执行路径补行为断言。文件覆盖不等于场景通过。",
            "ja" => "\n提案: WI の Contract にある重要シナリオと期待結果を照合し、影響を受ける権限・状態復旧・重複実行防止の動作をテストで検証する。ファイルの計測はシナリオ合格を意味しない。",
            _ => "\nSuggested review: compare these files with the WI Contract's critical scenarios and expected results. Add behavioral assertions where applicable for authorization, state recovery, or repeat prevention. File coverage does not establish scenario success.",
        });
    }
    body
}

fn safe_label(text: &str, limit: usize) -> String {
    text.chars()
        .take(limit)
        .map(|ch| {
            if ch.is_alphanumeric() || " ._-".contains(ch) {
                ch
            } else {
                char::from(32)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advisory_is_localized_and_never_changes_the_governance_signal() {
        let measured = Advisory::Measured {
            workspace: false,
            packages: vec!["cockpit-core".into()],
            measured_changed_files: 1,
            changed_files_with_gaps: 1,
            gaps: vec![cockpit_protocol::source_coverage::SourceCoverageGap {
                path: "crates/cockpit-core/src/recovery.rs".into(),
                uncovered_lines: Some(2),
            }],
            elapsed_ms: 1000,
            required_scenarios_without_declared_check: vec!["revoked authority".into()],
        };
        for lang in ["zh", "ja", "en"] {
            let text = render(&measured, lang);
            assert!(text.contains("recovery.rs") && text.contains("revoked authority"));
            assert!(!text.contains(['🟢', '🟡', '🔴']));
        }
        assert!(
            render(
                &Advisory::NotMeasured {
                    reason: Reason::InvalidReport
                },
                "zh"
            )
            .contains("未测量")
        );
    }
}
