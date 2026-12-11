use super::*;

fn append_delivery_continuity(
    body: String,
    projection: Option<&DeliveryContinuityProjection>,
    language: &str,
) -> String {
    let Some(projection) = projection else {
        return body;
    };
    let section = if projection.state == "unknown" {
        match language {
            "zh" => format!(
                "交付连续性 v{}\n- 前任关联未验证；不推断完成或已交付。\n- 整体交付状态：未知。",
                projection.schema_version
            ),
            "ja" => format!(
                "引き継ぎ継続性 v{}\n- predecessor の関連付けを検証できません。完了または納品済みとは推定しません。\n- 全体の納品状態：不明。",
                projection.schema_version
            ),
            _ => format!(
                "Delivery continuity v{}\n- Predecessor lineage is unverified; no completion or delivery claim is inferred.\n- Overall delivery: unknown.",
                projection.schema_version
            ),
        }
    } else {
        let predecessor = projection
            .predecessor_work_item_id
            .as_deref()
            .unwrap_or("unknown");
        let next = projection
            .runtime_admitted_next_action
            .as_deref()
            .unwrap_or("unknown");
        let predecessor_fact = if projection.predecessor_archive_state == "replaced_not_verified" {
            match language {
                "zh" => format!(
                    "- 已替代前任：{predecessor}；not_verified。原始记录已保留，替代不表示验证通过。"
                ),
                "ja" => format!(
                    "- replaced の predecessor：{predecessor}；not_verified。元の記録を保持し、検証済みとはみなしません。"
                ),
                _ => format!(
                    "- Replaced predecessor: {predecessor}; not_verified. Original records are preserved; replacement does not assert verification."
                ),
            }
        } else {
            match language {
                "zh" => format!("- 前任本地归档：{predecessor} 已验证并保留。"),
                "ja" => format!(
                    "- predecessor のローカル archive：{predecessor} は検証済みで保持されています。"
                ),
                _ => {
                    format!("- Predecessor local archive: {predecessor} is verified and preserved.")
                }
            }
        };
        match language {
            "zh" => format!(
                "交付连续性 v{}\n{predecessor_fact}\n- 外部验证：待完成（尚无已验证的 provider/CI 结果）。\n- 当前修复状态：{}。\n- Runtime 允许的下一步：{next}。\n- 整体交付状态：进行中。",
                projection.schema_version, projection.successor_lifecycle_state
            ),
            "ja" => format!(
                "引き継ぎ継続性 v{}\n{predecessor_fact}\n- 外部検証：保留中（検証済み provider/CI 結果はありません）。\n- 現在の修復状態：{}。\n- Runtime が許可する次の操作：{next}。\n- 全体の納品状態：進行中。",
                projection.schema_version, projection.successor_lifecycle_state
            ),
            _ => format!(
                "Delivery continuity v{}\n{predecessor_fact}\n- External validation: pending (no verified provider/CI result is bound).\n- Active repair: {}.\n- Runtime-admitted next action: {next}.\n- Overall delivery: in progress.",
                projection.schema_version, projection.successor_lifecycle_state
            ),
        }
    };
    let material_reference = projection
        .material_review_reference
        .as_ref()
        .map(|reference| render_material_review_reference(reference, language));
    match material_reference {
        Some(reference) => format!("{body}\n\n{section}\n\n{reference}"),
        None => format!("{body}\n\n{section}"),
    }
}

fn render_material_review_reference(
    reference: &MaterialReviewReferenceProjection,
    language: &str,
) -> String {
    let matching = reference.same_content_blobs.len();
    let current_unknowns = reference.current_unknown_codes.len();
    let context = if reference.context_differences.is_empty() {
        "context equivalence is not established".to_owned()
    } else {
        reference.context_differences.join(", ")
    };
    match language {
        "zh" => format!(
            "前任材料审阅参考 v{}（{}）\n- 已核实相同的已提交文件字节：{matching} 项；这是内容参照，不表示扫描器或审阅上下文相同。\n- 上下文差异：{context}。\n- 前次 hunk 身份未保留，scanner 身份未由回执证明，policy 身份未保留。\n- 仅供只读参考；不授权或满足当前审阅。当前 Findings：{} 项；当前 Unknown：{current_unknowns} 项。",
            reference.schema_version,
            reference.predecessor_work_item_id,
            reference.current_finding_codes.len()
        ),
        "ja" => format!(
            "前任の材料レビュー参照 v{}（{}）\n- 同一のコミット済みファイル bytes を確認：{matching} 件。これは内容の参照であり、scanner やレビュー context が同じことを意味しません。\n- context の差異：{context}。\n- 前回の hunk identity は保存されておらず、scanner identity は receipt で証明されず、policy identity も保存されていません。\n- 読み取り専用の参考情報です。現在のレビューを許可も充足もしません。現在の Finding：{} 件、Unknown：{current_unknowns} 件。",
            reference.schema_version,
            reference.predecessor_work_item_id,
            reference.current_finding_codes.len()
        ),
        _ => format!(
            "Prior material review reference v{} ({})\n- Same committed file bytes verified: {matching}; this is content context only and does not establish the same scanner or review context.\n- Context differences: {context}.\n- Prior hunk identity was not retained; scanner identity is not attested by the receipt; policy identity was not retained.\n- Read-only reference only; it does not authorize the current review or satisfy it. Current Findings: {}; current Unknowns remain: {current_unknowns}.",
            reference.schema_version,
            reference.predecessor_work_item_id,
            reference.current_finding_codes.len()
        ),
    }
}

pub(super) fn render_summary_outcome(
    input: &OutcomeRenderInput,
    language: &str,
    finish_usage_reference: bool,
) -> String {
    let outcome = &input.outcome;
    let language = normalized_language(language);
    let historical_kind = outcome.historical_status.as_deref();
    let historical = historical_kind.is_some();
    let superseded = historical_kind == Some("superseded");
    let (marker, status) = if superseded {
        match language {
            "zh" => ("🟡", "历史已替代"),
            "ja" => ("🟡", "履歴として置換済み"),
            _ => ("🟡", "Superseded historical item"),
        }
    } else {
        outcome_status(&outcome.state, outcome.decision_state.as_ref(), language)
    };
    let report = &outcome.human_benefit_report;
    let task_report = outcome.task_outcome_report.as_ref();
    let not_recorded = match language {
        "zh" => "未记录",
        "ja" => "未記録",
        _ => "Not recorded",
    };
    let (result_title, key_changes, uncertainty, next_action, status_labels) = match language {
        "zh" => (
            "结果",
            "关键变化",
            "剩余不确定性",
            "人的下一步",
            ("验证状态", "生命周期状态", "人工决定状态", "治理信号"),
        ),
        "ja" => (
            "結果",
            "主な変更",
            "残る不確実性",
            "人間の次のアクション",
            (
                "検証状態",
                "ライフサイクル状態",
                "人間の判断状態",
                "ガバナンスシグナル",
            ),
        ),
        _ => (
            "Result",
            "Key changes",
            "Remaining uncertainty",
            "Human next step",
            (
                "Verification",
                "Lifecycle",
                "Human decision",
                "Governance signal",
            ),
        ),
    };
    let lifecycle = localized_lifecycle_status(input.lifecycle_status.clone(), language);
    let human_decision_status = localized_human_decision_status(&input.human_decision, language);
    let governance_signal = localized_governance_signal(outcome.decision_state.as_ref(), language);
    let localized_summary = if historical {
        if superseded {
            match language {
                "zh" => {
                    "该 Work Item 已作为历史 predecessor 被显式替代；原始证据未被重写，也未按当前 Runtime 重验证。"
                }
                "ja" => {
                    "この Work Item は履歴 predecessor として明示的に置換されました。元の evidence は書き換えず、現在の Runtime では再検証していません。"
                }
                _ => {
                    "This Work Item was explicitly superseded as a historical predecessor; original evidence was not rewritten or revalidated under the current Runtime."
                }
            }
        } else {
            match language {
                "zh" => "历史验证证据未按当前 Runtime 重新验证；这不是当前失败。",
                "ja" => {
                    "履歴の検証 evidence は現在の Runtime で再検証されていません。現在の失敗ではありません。"
                }
                _ => {
                    "Historical verification evidence was not revalidated under the current Runtime; this is not a current failure."
                }
            }
        }
    } else {
        localized_outcome_summary(&outcome.state, outcome.decision_state.as_ref(), language)
    };

    let mut result_items = vec![
        format!("{}: {status}", status_labels.0),
        format!("{}: {lifecycle}", status_labels.1),
        format!("{}: {human_decision_status}", status_labels.2),
        format!("{}: {governance_signal}", status_labels.3),
        localized_summary.to_string(),
    ];
    result_items.push(localized_evidence_refs(
        &outcome.evidence_refs,
        language,
        not_recorded,
    ));

    let mut key_change_items = task_report
        .map(|report| {
            let delivered = report
                .sections
                .delivered_changes
                .iter()
                .filter(|claim| !claim.text.starts_with("Changed path:")
                    && !claim.text.starts_with("Observed source path:"))
                .cloned()
                .collect::<Vec<_>>();
            let mut items = summary_claims_with_evidence(&delivered, language, "change");
            if items.is_empty() && !historical && outcome.state == OutcomeState::Verified {
                let observed = report.sections.delivered_changes.iter().filter_map(|claim| {
                    if claim.inference || claim.evidence_refs.is_empty() {
                        return None;
                    }
                    let path = claim.text.strip_prefix("Observed source path: ")?;
                    (!path.is_empty() && !path.starts_with(".ai/") && path != ".ai"
                        && !path.chars().any(char::is_control))
                        .then_some((path, claim.evidence_refs.as_slice()))
                }).collect::<std::collections::BTreeMap<_, _>>();
                if let Some((_, evidence)) = observed.first_key_value() {
                    let examples = observed.keys().take(3).copied().collect::<Vec<_>>().join(", ");
                    let count = observed.len();
                    let label = match language {
                        "zh" => format!("本次验证记录的源码变更：{count} 个路径（最多列 3 个）"),
                        "ja" => format!("今回の検証で記録されたソース変更：{count} パス（最大 3 件を表示）"),
                        _ => format!("Source changes recorded for this verification: {count} paths (up to 3 shown)"),
                    };
                    items.push(format!("{label}: {examples} [{}]", localized_evidence_refs(evidence, language, "Not recorded")));
                }
            }
            items
        })
        .unwrap_or_default();
    if let Some(release) = task_report.and_then(|report| report.release.as_ref()) {
        key_change_items.push(localized_release_projection(release, language));
    }
    if let Some(cleanup) = input.finalization.cleanup.as_ref() {
        key_change_items.extend(localized_cleanup_items(
            cleanup,
            &input.finalization,
            language,
        ));
    }
    let key_change_items = if key_change_items.is_empty() {
        vec![not_recorded.to_string()]
    } else {
        key_change_items
    };

    let not_ready = localized_not_ready_status(outcome, &input.reason_keys, language);
    let failed_gate = if historical {
        None
    } else {
        outcome
            .failed_gate
            .as_deref()
            .or_else(|| task_report.and_then(|report| report.failed_gate.as_deref()))
    };
    let failed_gate_item = failed_gate.map(|gate| {
        let label = match language {
            "zh" => "失败 gate",
            "ja" => "失敗した gate",
            _ => "Failed gate",
        };
        format!("{label}: {gate}")
    });
    let recovery_action = failed_gate.map(|gate| {
        let label = match language {
            "zh" => "恢复条件",
            "ja" => "復旧条件",
            _ => "Recovery condition",
        };
        format!("{label}: {}", localized_recovery_action(gate, language))
    });
    let mut uncertainty_items = Vec::new();
    let mut stop_items = task_report
        .map(|report| claim_texts(&report.sections.forced_stops))
        .unwrap_or_default();
    if historical {
        stop_items.clear();
    } else if stop_items.is_empty()
        && matches!(
            outcome.state,
            OutcomeState::NotReady | OutcomeState::Unknown
        )
    {
        stop_items.push(not_ready.clone());
    }
    uncertainty_items.extend(stop_items);
    if !historical {
        for reason in &input.reason_keys {
            push_unique(
                &mut uncertainty_items,
                localized_governance_reason(reason, language),
            );
        }
    }
    if let Some(item) = failed_gate_item {
        push_unique(&mut uncertainty_items, item);
    }
    if let Some(action) = recovery_action {
        push_unique(&mut uncertainty_items, action);
    }
    if let Some(report) = task_report {
        for claim in report
            .sections
            .risks
            .iter()
            .chain(report.sections.warnings.iter())
            .chain(report.sections.residual_risks.iter())
        {
            for item in summary_claims_with_evidence(std::slice::from_ref(claim), language, "risk")
            {
                push_unique(&mut uncertainty_items, item);
            }
        }
        for claim in &report.sections.limitations {
            for item in
                summary_claims_with_evidence(std::slice::from_ref(claim), language, "limitation")
            {
                push_unique(&mut uncertainty_items, item);
            }
        }
    }
    let mut unknowns_all = outcome.unknowns.clone();
    unknowns_all.extend(report.unknowns.iter().cloned());
    unknowns_all.sort();
    unknowns_all.dedup();
    uncertainty_items.extend(unknowns_all);
    if report.user_visible_changes.is_empty() && report.affected_users.is_empty() {
        let no_benefit = match language {
            "zh" => "用户可见收益尚未声明。",
            "ja" => "ユーザー向けの効果はまだ宣言されていません。",
            _ => "User-visible benefit has not been declared.",
        };
        push_unique(&mut uncertainty_items, no_benefit.to_string());
    }
    if uncertainty_items.is_empty() {
        uncertainty_items.push(localized_risk_absence(task_report, language));
    } else if !uncertainty_items.iter().any(|item| {
        item.starts_with("Risk findings:")
            || item.starts_with("风险评估：")
            || item.starts_with("リスク評価：")
    }) {
        push_unique(
            &mut uncertainty_items,
            localized_risk_absence(task_report, language),
        );
    }

    if input.archived_unclosed || input.finalization.state != "not_observed" {
        push_unique(
            &mut uncertainty_items,
            localized_finalization_status(&input.finalization, language),
        );
    }
    let next = localized_summary_next_action(language, input, historical, superseded);
    let decision_detail = match &input.human_decision {
        HumanDecisionProjection::Missing => human_decision_status.clone(),
        HumanDecisionProjection::Valid {
            decision,
            assurance,
        } => render_human_decision(decision, assurance.as_deref(), language, not_recorded),
        HumanDecisionProjection::Invalid(reason) => {
            let label = match language {
                "zh" => "未知：结构化人工决定记录无效",
                "ja" => "不明：構造化された人間の判断記録が無効です",
                _ => "Unknown: structured human decision record is invalid",
            };
            format!("{label} ({reason})")
        }
    };
    let full_report_hint = match language {
        "zh" => {
            "完整证据报告：CLI 使用 ai-cockpit work-item outcome --repo <repository> --id <work-item> --view full；MCP 使用 work_item_outcome 的 view: full。"
        }
        "ja" => {
            "完全な evidence report：CLI は ai-cockpit work-item outcome --repo <repository> --id <work-item> --view full、MCP は work_item_outcome の view: full を使用します。"
        }
        _ => {
            "Full evidence report: use ai-cockpit work-item outcome --repo <repository> --id <work-item> --view full in CLI, or view: full with MCP work_item_outcome."
        }
    };
    let headline = if input.lifecycle_status == "invalidated" {
        localized_lifecycle_status(input.lifecycle_status.clone(), language)
    } else {
        status.to_owned()
    };
    let header = format!(
        "Outcome: {marker} {headline} — {}\n{next_action}: {next}\n\n{result_title}",
        outcome.work_item_id
    );
    let usage_items = format!(
        "\n{}",
        bullet_lines(
            &localized_usage_items(
                task_report,
                language,
                if finish_usage_reference {
                    UsagePresentation::FinishReference
                } else {
                    UsagePresentation::HumanView
                },
            ),
            not_recorded
        )
    );
    append_delivery_continuity(
        format!(
            "{header}\n- {}\n- {}\n- {}\n- {}\n- {}\n- {}{usage_items}\n\n{key_changes}\n{}\n\n{uncertainty}\n{}\n\n{next_action}\n- {decision_detail}\n- {full_report_hint}",
            result_items[0],
            result_items[1],
            result_items[2],
            result_items[3],
            result_items[4],
            result_items[5],
            bullet_lines(&key_change_items, not_recorded),
            bullet_lines(&uncertainty_items, not_recorded),
        ),
        input.delivery_continuity.as_ref(),
        language,
    )
}

fn localized_usage_count(value: Option<u64>, language: &str) -> String {
    value.map_or_else(
        || match language {
            "zh" => "未知".into(),
            "ja" => "不明".into(),
            _ => "unknown".into(),
        },
        |value| value.to_string(),
    )
}

fn localized_usage_counts(counts: &UsageTokenCounts, language: &str) -> String {
    let labels = match language {
        "zh" => ["输入", "输出", "缓存输入", "推理"],
        "ja" => ["入力", "出力", "キャッシュ入力", "推論"],
        _ => ["input", "output", "cached input", "reasoning"],
    };
    [
        counts.input_tokens,
        counts.output_tokens,
        counts.cached_input_tokens,
        counts.reasoning_tokens,
    ]
    .into_iter()
    .enumerate()
    .map(|(index, count)| {
        format!(
            "{} {}",
            labels[index],
            localized_usage_count(count, language)
        )
    })
    .collect::<Vec<_>>()
    .join(", ")
}

fn localized_usage_assurance(value: UsageAssurance, language: &str) -> &'static str {
    match (language, value) {
        ("zh", UsageAssurance::CallerClaim) => "调用方声明",
        ("ja", UsageAssurance::CallerClaim) => "呼び出し元の申告",
        (_, UsageAssurance::CallerClaim) => "caller claim",
        ("zh", UsageAssurance::VerifiedAdapter) => "已验证适配器",
        ("ja", UsageAssurance::VerifiedAdapter) => "検証済みアダプター",
        (_, UsageAssurance::VerifiedAdapter) => "verified adapter",
        ("zh", UsageAssurance::Unknown) => "未知",
        ("ja", UsageAssurance::Unknown) => "不明",
        (_, UsageAssurance::Unknown) => "unknown",
    }
}

enum UsagePresentation {
    FrozenMarkdown,
    HumanView,
    FinishReference,
}

pub(crate) fn localized_report_usage_items(
    report: Option<&TaskOutcomeReport>,
    language: &str,
) -> Vec<String> {
    localized_usage_items(report, language, UsagePresentation::FrozenMarkdown)
}

fn rough_finish_reference_count(value: u64) -> String {
    for (threshold, symbol) in [
        (1_000_000_000_000, "T"),
        (1_000_000_000, "B"),
        (1_000_000, "M"),
        (1_000, "k"),
    ] {
        if value >= threshold {
            return format!("{:.1}{symbol}", value as f64 / threshold as f64);
        }
    }
    value.to_string()
}

pub(super) fn human_finish_usage_reference(
    usage: Option<&cockpit_protocol::UsageSummary>,
    language: &str,
) -> Vec<String> {
    if usage.is_some_and(|usage| {
        invalid_frozen_usage(usage)
            && usage.coverage == UsageCoverage::Unknown
            && usage.totals == UsageTokenCounts::default()
            && usage.receipt_refs.is_empty()
            && usage.subtotals.is_empty()
            && usage.agent_estimates.is_empty()
    }) {
        return vec![
            match language {
                "zh" => "令牌用量：不可用（冻结的用量证据无效）",
                "ja" => "トークン使用量：取得不可（確定済みの使用量の証拠が無効）",
                _ => "Token usage: unavailable (frozen usage evidence is invalid)",
            }
            .into(),
        ];
    }
    let (reference, agent, missing, input, output) = match language {
        "zh" => (
            "完工令牌参考（约）",
            "Agent 估算（约，单列）",
            "令牌用量：未统计",
            "输入",
            "输出",
        ),
        "ja" => (
            "完了時の参考トークン数（概算）",
            "Agent の推定（概算、別集計）",
            "トークン使用量：未計測",
            "入力",
            "出力",
        ),
        _ => (
            "Approximate tokens at finish",
            "Approximate tokens (separate agent estimate)",
            "Token usage: not measured",
            "input",
            "output",
        ),
    };
    let line = |label: &str, counts: &UsageTokenCounts| {
        let values = [(input, counts.input_tokens), (output, counts.output_tokens)]
            .into_iter()
            .filter_map(|(kind, count)| {
                count.map(|count| format!("{kind} {}", rough_finish_reference_count(count)))
            })
            .collect::<Vec<_>>();
        (!values.is_empty()).then(|| format!("{label}: {}", values.join(", ")))
    };
    let mut result = Vec::new();
    if let Some(usage) = usage {
        result.extend(line(reference, &usage.totals));
        result.extend(
            usage
                .agent_estimates
                .iter()
                .filter_map(|estimate| line(agent, estimate)),
        );
    }
    if result.is_empty() {
        result.push(missing.into());
    }
    result
}

fn localized_usage_items(
    report: Option<&TaskOutcomeReport>,
    language: &str,
    presentation: UsagePresentation,
) -> Vec<String> {
    let missing_reason = if report.is_some() {
        "historical_usage_not_recorded"
    } else {
        "task_report_unavailable"
    };
    let usage = report.and_then(|report| report.usage.as_ref());
    if matches!(presentation, UsagePresentation::FinishReference) {
        return human_finish_usage_reference(usage, language);
    }
    let human_view = matches!(presentation, UsagePresentation::HumanView);
    let (
        coverage_label,
        cutoff_label,
        reasons_label,
        totals_label,
        subtotal_label,
        reported_label,
        configured_label,
        source_label,
        model_assurance_label,
        token_assurance_label,
        records_label,
        receipt_label,
    ) = match language {
        "zh" => (
            "用量覆盖",
            "截止时间",
            "未知原因",
            "用量小计",
            "分组小计",
            "报告模型",
            "配置模型",
            "来源标签（调用方声明）",
            "模型可信度",
            "令牌可信度",
            "记录数",
            "用量回执",
        ),
        "ja" => (
            "使用量の範囲",
            "締切時刻",
            "不明の理由",
            "使用量の小計",
            "グループ小計",
            "報告モデル",
            "設定モデル",
            "出所ラベル（申告）",
            "モデルの保証",
            "トークンの保証",
            "記録数",
            "使用量の記録",
        ),
        _ => (
            "Usage coverage",
            "cutoff",
            "unknown reasons",
            "Usage totals",
            "Usage subtotal",
            "reported model",
            "configured model",
            "source labels (caller declared)",
            "model assurance",
            "token assurance",
            "records",
            "Usage receipt",
        ),
    };
    let coverage = match (
        language,
        usage.map_or(UsageCoverage::Unknown, |usage| usage.coverage),
    ) {
        ("zh", UsageCoverage::Unknown) => "未知 (unknown)",
        ("zh", UsageCoverage::Partial) => "部分 (partial)",
        ("zh", UsageCoverage::Complete) => "完整 (complete)",
        ("ja", UsageCoverage::Unknown) => "不明 (unknown)",
        ("ja", UsageCoverage::Partial) => "一部 (partial)",
        ("ja", UsageCoverage::Complete) => "完全 (complete)",
        (_, UsageCoverage::Unknown) => "unknown",
        (_, UsageCoverage::Partial) => "partial",
        (_, UsageCoverage::Complete) => "complete",
    };
    let reasons = usage.map_or_else(
        || missing_reason.to_owned(),
        |usage| {
            if usage.unknown_reasons.is_empty() {
                match language {
                    "zh" => "无",
                    "ja" => "なし",
                    _ => "none",
                }
                .to_owned()
            } else {
                usage.unknown_reasons.join(", ")
            }
        },
    );
    let unknown = localized_usage_count(None, language);
    let cutoff = usage.map_or(unknown.as_str(), |usage| usage.cutoff.as_str());
    let records = usage.map_or_else(
        || unknown.clone(),
        |usage| usage.receipt_refs.len().to_string(),
    );
    let counts = usage.map(|usage| usage.totals.clone()).unwrap_or_default();
    let mut items = vec![format!(
        "{coverage_label}: {coverage}; {cutoff_label}: {cutoff}; {reasons_label}: {reasons}; {records_label}: {records}",
    )];
    items.push(format!(
        "{totals_label}: {}",
        localized_usage_counts(&counts, language)
    ));
    let no_counts = UsageTokenCounts::default();
    let mut estimates = usage
        .into_iter()
        .flat_map(|usage| &usage.agent_estimates)
        .filter(|estimate| !human_view || *estimate != &no_counts)
        .peekable();
    if human_view && counts == no_counts && estimates.peek().is_none() {
        items.push(
            match language {
                "zh" => "令牌用量：不可用",
                "ja" => "トークン使用量：取得不可",
                _ => "Token usage: unavailable",
            }
            .into(),
        );
    }
    for estimate in estimates {
        let label = match (human_view, language) {
            (true, "zh") => "令牌用量估算（不计入用量小计）",
            (true, "ja") => "トークン使用量の概算（使用量集計の対象外）",
            (true, _) => "Approximate token usage (agent estimate; excluded from usage totals)",
            (false, "zh") => "Agent 估算（不计入用量小计）",
            (false, "ja") => "Agent の推定（使用量集計の対象外）",
            (false, _) => "Agent estimate (excluded from usage totals)",
        };
        items.push(format!(
            "{label}: {}",
            localized_usage_counts(estimate, language)
        ));
    }
    for reference in usage.into_iter().flat_map(|usage| &usage.receipt_refs) {
        items.push(format!(
            "{receipt_label}: {} ({})",
            reference.path, reference.digest
        ));
    }
    for subtotal in usage.into_iter().flat_map(|usage| &usage.subtotals) {
        let missing = match language {
            "zh" => "未报告",
            "ja" => "未報告",
            _ => "not reported",
        };
        let reported = subtotal.reported_model.as_deref().unwrap_or(missing);
        let configured = if subtotal.configured_models.is_empty() {
            missing.to_owned()
        } else {
            subtotal.configured_models.join(", ")
        };
        let source_kinds = subtotal
            .source_kinds
            .iter()
            .map(|kind| match kind {
                UsageSourceKind::ProviderReported => "provider-reported",
                UsageSourceKind::HostReported => "host-reported",
                UsageSourceKind::AgentDeclared => "agent-declared",
                UsageSourceKind::AgentEstimate => "agent-estimate",
            })
            .collect::<Vec<_>>()
            .join(", ");
        items.push(format!(
            "{subtotal_label}: {reported_label} {reported}; {configured_label} {configured}; {source_label} {source_kinds}; {model_assurance_label} {}; {token_assurance_label} {}; role {}; phase {}; {records_label} {}; {}",
            localized_usage_assurance(subtotal.model_assurance, language),
            localized_usage_assurance(subtotal.token_assurance, language),
            subtotal.role,
            subtotal.phase,
            subtotal.record_count,
            localized_usage_counts(&subtotal.counts, language),
        ));
    }
    items
}

pub(super) fn normalized_language(language: &str) -> &str {
    cockpit_protocol::normalize_work_item_outcome_language(language)
}

fn push_unique(items: &mut Vec<String>, item: String) {
    if !item.trim().is_empty() && !items.iter().any(|existing| existing == &item) {
        items.push(item);
    }
}

fn summary_claims_with_evidence(
    claims: &[OutcomeClaim],
    language: &str,
    kind: &str,
) -> Vec<String> {
    claims
        .iter()
        .filter(|claim| !claim.text.trim().is_empty())
        .map(|claim| {
            let text = if kind == "risk" {
                calibrated_risk_claims(std::slice::from_ref(claim), language)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| claim.text.clone())
            } else {
                format_claim(claim, language, kind)
            };
            if claim.evidence_refs.is_empty() {
                text
            } else {
                format!(
                    "{text} [{}]",
                    localized_evidence_refs(&claim.evidence_refs, language, "Not recorded")
                )
            }
        })
        .collect()
}

fn localized_evidence_refs(refs: &[String], language: &str, not_recorded: &str) -> String {
    let label = match language {
        "zh" => "证据引用",
        "ja" => "evidence 参照",
        _ => "Evidence refs",
    };
    if refs.is_empty() {
        format!("{label}: {not_recorded}")
    } else {
        format!("{label}: {}", refs.join(", "))
    }
}

fn localized_not_ready_status(
    outcome: &OutcomeV2,
    reason_keys: &[String],
    language: &str,
) -> String {
    if reason_keys
        .iter()
        .any(|key| key == "acceptance_evidence_insufficient")
    {
        return localized_governance_reason("acceptance_evidence_insufficient", language);
    }
    if reason_keys
        .iter()
        .any(|key| key == "intent_alignment_insufficient")
    {
        return localized_governance_reason("intent_alignment_insufficient", language);
    }
    if reason_keys
        .iter()
        .any(|key| key == "scenario_coverage_insufficient")
    {
        return localized_governance_reason("scenario_coverage_insufficient", language);
    }
    if reason_keys.iter().any(|key| key == "scope_out_of_range") {
        return localized_governance_reason("scope_out_of_range", language);
    }
    if reason_keys
        .iter()
        .any(|key| key == "authorization_insufficient")
    {
        return localized_governance_reason("authorization_insufficient", language);
    }
    let has = |code: &str| outcome.unknowns.iter().any(|unknown| unknown == code);
    if reason_keys.iter().any(|key| key == "evidence_expired") {
        return match language {
            "zh" => "当前 repository 快照中的验证证据已过期，不能宣称当前结果。".into(),
            "ja" => "現在の repository snapshot に対する検証 evidence が期限切れで、current result は主張できません。".into(),
            _ => "Verification evidence is stale for the current repository snapshot; a current result cannot be claimed.".into(),
        };
    }
    if has("resource_finalization_pending") {
        return match language {
            "zh" => "验证可能有效，但 provider finalization 证据缺失或无效；不能作为终态。".into(),
            "ja" => "検証は有効な可能性がありますが、provider finalization evidence が欠落または無効で、終端状態にはできません。".into(),
            _ => "Verification may be valid, but provider finalization evidence is missing or invalid; the outcome is not terminal.".into(),
        };
    }
    if has("close_decision_pending") || has("close_decision_invalid") {
        return match language {
            "zh" => "验证可能有效，但必需的人工 close 决定缺失或无效；不能作为已关闭。".into(),
            "ja" => "検証は有効な可能性がありますが、必要な人間の close 判断が欠落または無効で、closed とは言えません。".into(),
            _ => "Verification may be valid, but the required human close decision is missing or invalid; the item is not closed.".into(),
        };
    }
    if reason_keys.iter().any(|key| {
        matches!(
            key.as_str(),
            "evidence_invalid"
                | "verification_evidence_unknown"
                | "outcome_report_invalid"
                | "evidence_identity_mismatch"
        )
    }) {
        return match language {
            "zh" => "验证证据无法确认或与当前上下文不一致；结果已停止。".into(),
            "ja" => "検証 evidence を確認できないか現在の context と一致せず、結果は停止しています。".into(),
            _ => "Verification evidence could not be confirmed or does not match this context; the outcome is stopped.".into(),
        };
    }
    match language {
        "zh" => "必需的验证证据尚未生成，不能宣称完成。".into(),
        "ja" => "必須の検証 evidence がまだなく、完了とは言えません。".into(),
        _ => "Required verification evidence is not present; completion cannot be claimed.".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn invalidated_finish_next_action(language: &str) -> &'static str {
    match language {
        "zh" => {
            "保留旧工作项的原始证据。使用新编号按正常流程开始；先核对旧操作的未知影响，不要直接重放。"
        }
        "ja" => {
            "旧 Work Item の証拠を保持し、新しい ID で通常どおり開始します。結果が不明な操作は確認してから進め、再実行しないでください。"
        }
        _ => {
            "Keep the original evidence and start a fresh Work Item with a new ID. Check any unknown effects before trying again; do not replay the old attempt."
        }
    }
}

fn localized_summary_next_action(
    language: &str,
    input: &OutcomeRenderInput,
    historical: bool,
    superseded: bool,
) -> String {
    let outcome = &input.outcome;
    let finalization = &input.finalization;
    let reason_keys = &input.reason_keys;
    if historical {
        return if superseded {
            match language {
                "zh" => "保留原始历史证据；后续工作由 successor Work Item 负责，不要重新解释为当前失败。".into(),
                "ja" => "元の履歴 evidence を保持し、後続作業は successor Work Item で行います。現在の失敗とは解釈しません。".into(),
                _ => "Preserve the historical evidence; the successor owns follow-up work, and this is not a current failure.".into(),
            }
        } else {
            match language {
                "zh" => "保留历史证据；如需当前结果，再用当前 Runtime 重新验证，不要将其解释为当前失败。".into(),
                "ja" => "履歴 evidence を保持し、current result が必要な場合だけ現在の Runtime で再検証してください。現在の失敗とは解釈しません。".into(),
                _ => "Preserve the historical evidence; reverify with the current Runtime only when a current result is needed, and do not treat it as a current failure.".into(),
            }
        };
    }
    if input.archived_unclosed {
        if matches!(finalization.state.as_str(), "not_observed" | "not_required") {
            return match language {
                "zh" => "请真人审阅归档证据并明确决定是否关闭这个 WI。无关 WI 可继续。".into(),
                "ja" => "担当者がアーカイブの証跡を確認し、この WI のクローズを判断してください。無関係な WI は継続できます。".into(),
                _ => "Ask an authorized person to review the archive and decide whether to close this Work Item. Unrelated work can continue.".into(),
            };
        }
        return localized_finalization_action(finalization, language);
    }
    if input.lifecycle_status == "invalidated" {
        return invalidated_finish_next_action(language).into();
    }
    if input.lifecycle_status == "closed" {
        return match language {
            "zh" => "该 Work Item 已关闭；本次交接不需要新的人工决定。不要把验证状态扩展解释为其他授权。".into(),
            "ja" => "この Work Item はクローズ済みです。この handoff で新たな人間の判断は不要です。検証状態を別の権限として解釈しないでください。".into(),
            _ => "This Work Item is closed; no new human decision is required by this handoff. Do not broaden verification into another authorization.".into(),
        };
    }
    if reason_keys.iter().any(|key| key == "evidence_expired") {
        return stale_verification_next_action(language).into();
    }
    if let HumanDecisionProjection::Valid { .. } = &input.human_decision {
        return match language {
            "zh" => "人工决定已记录；仅按该决定的明确范围继续，不能从验证状态推导更高授权。".into(),
            "ja" => "人間の判断は記録済みです。その明示された範囲だけに従い、検証状態から上位の権限を推論しないでください。".into(),
            _ => "A human decision is recorded; follow only its explicit scope and do not infer broader authorization from verification.".into(),
        };
    }
    if let Some(key) = reason_keys.iter().find(|key| {
        matches!(
            key.as_str(),
            "acceptance_evidence_insufficient"
                | "intent_alignment_insufficient"
                | "scenario_coverage_insufficient"
                | "final_dimensions_insufficient"
                | "scope_out_of_range"
                | "authorization_insufficient"
        )
    }) {
        return localized_governance_next_action(key, language);
    }
    match (language, &outcome.state, outcome.decision_state.as_ref()) {
        ("zh", OutcomeState::Verified, _) => "审阅证据后再决定是否继续；🟢 不代表已授权合并或发布。".into(),
        ("zh", _, Some(DecisionState::Red)) => "修复无效证据并重新验证；在此之前保持停止。".into(),
        ("zh", _, _) => "补齐缺失证据并重新验证；在此之前保持停止。".into(),
        ("ja", OutcomeState::Verified, _) => "証拠を確認してから続行を判断してください。🟢 はマージやリリースの承認ではありません。".into(),
        ("ja", _, Some(DecisionState::Red)) => "無効な evidence を修復して再検証してください。それまでは停止します。".into(),
        ("ja", _, _) => "不足している evidence を補い、再検証してください。それまでは停止状態を維持します。".into(),
        (_, OutcomeState::Verified, _) => "Review the evidence before deciding whether to proceed; 🟢 does not authorize merge or release.".into(),
        (_, _, Some(DecisionState::Red)) => "Repair the invalid evidence and verify again; remain stopped until then.".into(),
        (_, _, _) => "Repair the missing evidence and verify again; remain stopped until then.".into(),
    }
}

fn stale_verification_next_action(language: &str) -> &'static str {
    match language {
        "zh" => "针对当前检出重新运行工作项已登记的验证，再用新回执复核；旧回执可保留作历史证据。",
        "ja" => {
            "現在のチェックアウトで Work Item に登録された検証を再実行し、新しい記録で確認してください。以前の記録は履歴として保持できます。"
        }
        _ => {
            "Rerun the Work Item's registered verification against the current checkout and recheck with the new receipt. Retain the previous receipt as historical evidence."
        }
    }
}

fn localized_governance_reason(key: &str, language: &str) -> String {
    match (language, key) {
        ("zh", "unmanaged_descendant_closure_unproved") => "验证仅覆盖本工作项登记并管理的进程；未登记的逃逸后代是否退出尚未证明。".into(),
        ("ja", "unmanaged_descendant_closure_unproved") => "検証はこの Work Item が登録・管理したプロセスに限られます。未登録の離脱した子孫プロセスの終了は証明されていません。".into(),
        (_, "unmanaged_descendant_closure_unproved") => "Verification covers only processes registered and managed by this Work Item; exit of unregistered escaped descendants is unproved.".into(),
        ("zh", "wi_process_cleanup_unknown") => "本工作项有未确认回收的进程记录；独立命令没有原监督器的进程句柄，不能凭旧 PID 安全终止或声明清理完成。".into(),
        ("ja", "wi_process_cleanup_unknown") => "この Work Item に回収未確認のプロセス記録があります。独立コマンドには元の Child ハンドルがないため、古い PID だけで終了や清理完了を判断できません。".into(),
        (_, "wi_process_cleanup_unknown") => "This Work Item has unconfirmed process records. A separate command has no original Child handle and cannot safely signal a historical PID or claim cleanup.".into(),
        ("zh", "mac_command_succeeded_cleanup_unknown") => "命令已观察到成功退出；受管理进程的回收未确认，工作项仍待正式验证。".into(),
        ("ja", "mac_command_succeeded_cleanup_unknown") => "コマンドの正常終了を確認しました。管理対象プロセスの回収は未確認で、Work Item は正式な検証待ちです。".into(),
        (_, "mac_command_succeeded_cleanup_unknown") => "The command exited successfully; managed-process reaping is unconfirmed, so the Work Item awaits formal verification.".into(),
        ("zh", "mac_command_failed_cleanup_unknown") => "命令已观察到失败；受管理进程的回收也未确认，工作项仍待正式验证。".into(),
        ("ja", "mac_command_failed_cleanup_unknown") => "コマンドの失敗を確認しました。管理対象プロセスの回収も未確認で、Work Item は正式な検証待ちです。".into(),
        (_, "mac_command_failed_cleanup_unknown") => "The command failed; managed-process reaping is also unconfirmed, so the Work Item awaits formal verification.".into(),
        ("zh", "mac_command_result_unknown_cleanup_unknown") => "命令结果与受管理进程回收均无法确认，工作项仍待正式验证。".into(),
        ("ja", "mac_command_result_unknown_cleanup_unknown") => "コマンドの結果と管理対象プロセスの回収を確認できず、Work Item は正式な検証待ちです。".into(),
        (_, "mac_command_result_unknown_cleanup_unknown") => "The command result and managed-process reaping are unconfirmed; the Work Item awaits formal verification.".into(),
        ("zh", "prior_finish_diagnostic_unconfirmed") => "保留了之前的完成检查诊断，仅供参考，不能证明当前失败。".into(),
        ("ja", "prior_finish_diagnostic_unconfirmed") => "以前の完了チェックの診断は参考情報です。現在の失敗を証明するものではありません。".into(),
        (_, "prior_finish_diagnostic_unconfirmed") => "A previous finish diagnostic is retained for reference; it does not establish a current failure.".into(),
        ("zh", "verification_failed") => "验证执行失败；当前结果已停止。".into(),
        ("ja", "verification_failed") => "検証の実行に失敗したため、現在の結果は停止しています。".into(),
        (_, "verification_failed") => "Verification execution failed; the current result is stopped.".into(),
        ("zh", "evidence_invalid") => "验证证据无效；当前结果已停止。".into(),
        ("ja", "evidence_invalid") => "検証 evidence が無効なため、現在の結果は停止しています。".into(),
        (_, "evidence_invalid") => "Verification evidence is invalid; the current result is stopped.".into(),
        ("zh", "evidence_identity_mismatch") => "验证证据身份与当前 Work Item 或 repository 不匹配；当前结果已停止。".into(),
        ("ja", "evidence_identity_mismatch") => "検証 evidence の identity が現在の Work Item または repository と一致せず、結果は停止しています。".into(),
        (_, "evidence_identity_mismatch") => "Verification evidence identity does not match the current Work Item or repository; the result is stopped.".into(),
        ("zh", "evidence_expired") => "验证证据相对于当前 repository 快照已过期；不能宣称当前结果。".into(),
        ("ja", "evidence_expired") => "検証 evidence は現在の repository snapshot に対して期限切れで、current result は主張できません。".into(),
        (_, "evidence_expired") => "Verification evidence is expired for the current repository snapshot; a current result cannot be claimed.".into(),
        ("zh", "verification_attempt_advisory_unavailable") => "无法读取辅助验证记录；这不证明清理完成，也不改变正式验证结果。".into(),
        ("ja", "verification_attempt_advisory_unavailable") => "参考用の検証履歴を読み取れません。クリーンアップの完了は証明されず、正式な検証結果は変わりません。".into(),
        (_, "verification_attempt_advisory_unavailable") => "Supplementary verification history is unavailable. This does not establish cleanup or change the formal verification result.".into(),
        ("zh", "verification_attempt_execution_failed") => "该源码此前有验证命令失败的记录；当前结果尚未验证。".into(),
        ("ja", "verification_attempt_execution_failed") => "このソースでは過去に検証コマンドが失敗しました。現在の結果は未検証です。".into(),
        (_, "verification_attempt_execution_failed") => "A verification command previously failed for this source; the current result is not verified.".into(),
        ("zh", "verification_evidence_missing") => "验证证据缺失；当前结果尚未准备好。".into(),
        ("ja", "verification_evidence_missing") => "検証 evidence が欠落しており、現在の結果は準備できていません。".into(),
        (_, "verification_evidence_missing") => "Verification evidence is missing; the current result is not ready.".into(),
        ("zh", "verification_evidence_unknown") => "验证证据状态未知；在检查证据前不能继续。".into(),
        ("ja", "verification_evidence_unknown") => "検証 evidence の状態が不明で、evidence を確認するまで続行できません。".into(),
        (_, "verification_evidence_unknown") => "Verification evidence state is unknown; inspect the evidence before proceeding.".into(),
        ("zh", "acceptance_evidence_insufficient") => "验证可以通过，但验收证据不足；这不是验证证据无效。".into(),
        ("ja", "acceptance_evidence_insufficient") => "検証は通過できますが、受入れ evidence が不足しています。検証 evidence が無効という意味ではありません。".into(),
        (_, "acceptance_evidence_insufficient") => "Verification may have passed, but acceptance evidence is insufficient; this does not mean verification evidence is invalid.".into(),
        ("zh", "intent_alignment_insufficient") => "验证可以通过，但意图对齐证据不足；这不是验证证据无效。".into(),
        ("ja", "intent_alignment_insufficient") => "検証は通過できますが、intent alignment evidence が不足しています。検証 evidence が無効という意味ではありません。".into(),
        (_, "intent_alignment_insufficient") => "Verification may have passed, but intent-alignment evidence is insufficient; this does not mean verification evidence is invalid.".into(),
        ("zh", "scenario_coverage_insufficient") => "场景覆盖证据不足；当前治理条件未完成。".into(),
        ("ja", "scenario_coverage_insufficient") => "シナリオ coverage evidence が不足しており、現在の governance 条件は未完了です。".into(),
        (_, "scenario_coverage_insufficient") => "Scenario-coverage evidence is insufficient; the current governance condition is incomplete.".into(),
        ("zh", "final_dimensions_insufficient") => "最终维度证据不足；当前治理条件未完成。".into(),
        ("ja", "final_dimensions_insufficient") => "最終 dimension evidence が不足しており、現在の governance 条件は未完了です。".into(),
        (_, "final_dimensions_insufficient") => "Final-dimension evidence is insufficient; the current governance condition is incomplete.".into(),
        ("zh", "authorization_insufficient") => "适用授权不足或不可确认；验证状态不是授权。".into(),
        ("ja", "authorization_insufficient") => "適用可能な権限が不足または確認できません。検証状態は権限ではありません。".into(),
        (_, "authorization_insufficient") => "Applicable authorization is insufficient or unconfirmed; verification status is not authorization.".into(),
        ("zh", "scope_out_of_range") => "请求超出已声明范围；必须停止并重新检查范围。".into(),
        ("ja", "scope_out_of_range") => "要求が宣言された scope の範囲外で、停止して scope を再確認する必要があります。".into(),
        (_, "scope_out_of_range") => "The request is outside the declared scope; stop and recheck scope.".into(),
        ("zh", "governance_reason_unknown") => "治理阻断原因未知；先检查具体证据和 Runtime 状态，不猜测。".into(),
        ("ja", "governance_reason_unknown") => "governance の停止理由は不明です。推測せず、具体的な evidence と Runtime 状態を確認してください。".into(),
        (_, "governance_reason_unknown") => "The governance stop reason is unknown; inspect concrete evidence and Runtime state instead of guessing.".into(),
        ("zh", "outcome_report_invalid") => "Outcome 报告证据无效或损坏；必须先检查记录。".into(),
        ("ja", "outcome_report_invalid") => "Outcome report evidence が無効または破損しており、先に記録を確認する必要があります。".into(),
        (_, "outcome_report_invalid") => "Outcome report evidence is invalid or corrupt; inspect the record first.".into(),
        ("zh", "preflight_failed") => "preflight 失败；当前治理条件未满足。".into(),
        ("ja", "preflight_failed") => "preflight が失敗し、現在の governance 条件を満たしていません。".into(),
        (_, "preflight_failed") => "Preflight failed; the current governance condition is not satisfied.".into(),
        ("zh", "governance_failed") => "治理检查失败；当前结果已停止。".into(),
        ("ja", "governance_failed") => "governance check が失敗し、現在の結果は停止しています。".into(),
        (_, "governance_failed") => "Governance checks failed; the current result is stopped.".into(),
        ("zh", "lifecycle_failed") => "生命周期门槛失败；当前 Work Item 仍可恢复但未完成。".into(),
        ("ja", "lifecycle_failed") => "ライフサイクル gate が失敗しました。Work Item は復旧可能ですが未完了です。".into(),
        (_, "lifecycle_failed") => "A lifecycle gate failed; the Work Item remains recoverable but is not complete.".into(),
        ("zh", _) => format!("治理原因：{key}。"),
        ("ja", _) => format!("governance 理由：{key}。"),
        (_, _) => format!("Governance reason: {key}."),
    }
}

fn localized_governance_next_action(key: &str, language: &str) -> String {
    match (language, key) {
        ("zh", "acceptance_evidence_insufficient") => "补齐验收证据映射并重新运行对应检查；不需要仅因该缺口重做已通过的验证。".into(),
        ("ja", "acceptance_evidence_insufficient") => "受入れ evidence の mapping と対応する check を補い、検証済みの検査だけを理由なくやり直さず再評価します。".into(),
        (_, "acceptance_evidence_insufficient") => "Complete the acceptance-evidence mapping and rerun its checks; do not redo already-passed verification solely for this gap.".into(),
        ("zh", "intent_alignment_insufficient") => "补齐意图对齐证据并重新评估；不要把验证通过解释成意图已对齐。".into(),
        ("ja", "intent_alignment_insufficient") => "intent alignment evidence を補って再評価し、検証通過を intent alignment 済みとは解釈しません。".into(),
        (_, "intent_alignment_insufficient") => "Complete intent-alignment evidence and reassess; do not treat verification pass as intent alignment.".into(),
        ("zh", "scenario_coverage_insufficient") => "完成缺失场景检查并记录证据，然后重新评估治理条件。".into(),
        ("ja", "scenario_coverage_insufficient") => "不足しているシナリオ check を実行して evidence を記録し、governance 条件を再評価します。".into(),
        (_, "scenario_coverage_insufficient") => "Run the missing scenario checks, record their evidence, and reassess governance.".into(),
        ("zh", "final_dimensions_insufficient") => "补齐最终维度证据并重新评估，不从验证状态推导缺失决定。".into(),
        ("ja", "final_dimensions_insufficient") => "最終 dimension evidence を補って再評価し、検証状態から不足している判断を推論しません。".into(),
        (_, "final_dimensions_insufficient") => "Complete final-dimension evidence and reassess; do not infer the missing decision from verification status.".into(),
        ("zh", "scope_out_of_range") => "停止并让人检查或修订声明范围；没有新的范围授权前不要继续。".into(),
        ("ja", "scope_out_of_range") => "停止し、人間に宣言された scope の確認または修正を依頼します。新しい scope 権限なしに続行しません。".into(),
        (_, "scope_out_of_range") => "Stop and have the declared scope checked or amended; do not proceed without new scope authority.".into(),
        ("zh", "authorization_insufficient") => "检查适用授权及其新鲜度；在有效授权被确认前不要继续。".into(),
        ("ja", "authorization_insufficient") => "適用権限と freshness を確認し、有効な権限が確認されるまで続行しません。".into(),
        (_, "authorization_insufficient") => "Check applicable authorization and freshness; do not proceed until valid authorization is confirmed.".into(),
        _ => localized_governance_reason(key, language),
    }
}

fn localized_finalization_status(projection: &FinalizationProjection, language: &str) -> String {
    let disposition = projection
        .disposition
        .as_deref()
        .map(|value| format!(" ({value})"))
        .unwrap_or_default();
    match (language, projection.state.as_str()) {
        ("zh", "verified") => format!("provider finalization 已验证{disposition}；仍须遵守 Runtime 的 close 条件。"),
        ("ja", "verified") => format!("provider finalization は検証済みです{disposition}。Runtime の close 条件には引き続き従います。"),
        (_, "verified") => format!("Provider finalization is verified{disposition}; Runtime close conditions still apply."),
        ("zh", "receipt_missing") => "provider finalization receipt 缺失；资源事实未知，先重新观察并记录 receipt，不要重复删除。".into(),
        ("ja", "receipt_missing") => "provider finalization receipt が欠落しています。resource facts を再観測して receipt を記録し、削除を繰り返しません。".into(),
        (_, "receipt_missing") => "The provider finalization receipt is missing; re-observe resources and record the receipt, without repeating deletion.".into(),
        ("zh", "record_corrupt") => "provider finalization 记录损坏或无效；先检查并修复绑定证据，不执行未经支持的清理。".into(),
        ("ja", "record_corrupt") => "provider finalization 記録が破損または無効です。先に binding evidence を確認・修復し、未対応の cleanup は実行しません。".into(),
        (_, "record_corrupt") => "The provider finalization record is corrupt or invalid; inspect and repair its bindings before any unsupported cleanup.".into(),
        ("zh", "identity_mismatch") => "provider finalization 身份不匹配；先核对绑定并按恢复规则处理。".into(),
        ("ja", "identity_mismatch") => "provider finalization の identity が不一致です。binding を確認し、復旧ルールに従って処理します。".into(),
        (_, "identity_mismatch") => "Provider finalization identity mismatches; check the binding and follow the recovery rules.".into(),
        ("zh", "cleanup_pending") => "清理后置条件未满足；先重新观察资源，再根据有效计划决定清理。".into(),
        ("ja", "cleanup_pending") => "cleanup の事後条件を満たしていません。resource を再観測し、有効な plan に従って判断します。".into(),
        (_, "cleanup_pending") => "Cleanup postconditions are not satisfied; re-observe resources and act only under a valid plan.".into(),
        ("zh", "not_required") => "当前 Contract 未声明 provider finalization；继续遵守生命周期和人工决定门槛。".into(),
        ("ja", "not_required") => "現在の Contract は provider finalization を宣言していません。ライフサイクルと人間の判断 gate には従います。".into(),
        (_, "not_required") => "The current Contract does not declare provider finalization; lifecycle and human-decision gates still apply.".into(),
        ("zh", _) => format!("provider finalization 状态未知（{}）；先检查恢复条件，不猜测。", projection.state),
        ("ja", _) => format!("provider finalization の状態は不明です（{}）。推測せず復旧条件を確認します。", projection.state),
        (_, _) => format!("Provider finalization state is unknown ({}); inspect recovery conditions instead of guessing.", projection.state),
    }
}

fn localized_finalization_action(projection: &FinalizationProjection, language: &str) -> String {
    if projection.error.as_ref().is_some_and(|error| {
        error.code == cockpit_protocol::FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable
    }) {
        return match language {
            "zh" => "无法证明这份历史归档在发布时的原始授权。保留原证据，不重跑、不清理、不关闭此工作项。独立工作可用新工作项按正常授权启动。".into(),
            "ja" => "この履歴アーカイブの公開時の権限を証明できません。元の証跡を保持し、この作業項目の再実行・クリーンアップ・クローズは行いません。独立した作業は通常の承認を得て新しい作業項目で開始できます。".into(),
            _ => "The original publication authority for this historical archive cannot be proven. Preserve the original evidence; do not retry, clean up, or close this Work Item. Independent work can start under a fresh Work Item with normal authorization.".into(),
        };
    }
    if projection.observation_state == Some(FinalizationObservationState::HistoricalUnverifiable) {
        return match language {
            "zh" => "当前 Runtime 无法验证这份历史材料回执。保留原证据，不重跑、不清理、不关闭此工作项。独立工作可用新工作项按正常授权启动。".into(),
            "ja" => "現在の Runtime ではこの履歴の材料証跡を検証できません。元の証跡を保持し、この作業項目の再実行・クリーンアップ・クローズは行いません。独立した作業は通常の承認を得て新しい作業項目で開始できます。".into(),
            _ => "This Runtime cannot verify the historical material receipt. Preserve the original evidence; do not retry, clean up, or close this Work Item. Independent work can start under a fresh Work Item with normal authorization.".into(),
        };
    }
    if projection.action == "request_human_close_with_retained_resources" {
        return match language {
            "zh" => "资源按已验证的回执保留，不要删除。仅当其他关闭条件均满足时，请有权的人决定是否关闭这个 WI，记录保留原因并引用精确回执摘要。Agent 不代签，无关 WI 可继续。".into(),
            "ja" => "検証済みレシートに基づきリソースを保持し、削除しないでください。他のクローズ条件を満たす場合に限り、権限のある人にクローズの可否を確認し、保持理由と正確なレシートのダイジェストを記録します。エージェントによる代理承認は不可です。無関係な WI は継続できます。".into(),
            _ => "Keep the resources; do not delete them. Only if the other close checks pass, ask an authorized person whether to close this Work Item, record why the resources are retained, and cite the exact receipt digest. The agent must not approve on their behalf. Unrelated work can continue.".into(),
        };
    }
    if projection.action == "obtain_bound_provider_cleanup_observation" {
        return match language {
            "zh" => "本机已核对保留凭据，远端状态与主机可用性尚未确认。请用已配置且获授权的只读主机核对同一合并请求、分支引用和清理计划。在取得证据前不要删除或关闭这个工作项，可以继续独立工作。重复运行本地 finalize-verify 不会取得远端证据。".into(),
            "ja" => "保持の記録はローカルで確認しましたが、リモートの状態とホストの利用可否は未確認です。設定済みかつ許可された読み取り専用ホストで、同じレビュー、ブランチ参照、クリーンアップ計画を確認してください。証拠がそろうまではこの作業項目を削除・クローズせず、独立した作業を続けられます。ローカルの finalize-verify を繰り返してもリモートの証拠は得られません。".into(),
            _ => "The retained receipt was checked locally. Remote state is unknown, and host availability is unconfirmed. Use a configured, authorized read-only host to check the same bound review, branch ref, and cleanup plan. Until that evidence is available, do not delete or close this Work Item; continue independent work. Repeating local finalize-verify cannot obtain remote evidence.".into(),
        };
    }
    let action = projection.next_action.as_ref().map(|next| next.id);
    let state = projection
        .observation_state
        .unwrap_or(FinalizationObservationState::Unknown);
    match (language, action, state) {
        ("zh", Some(FinalizationActionId::PreserveHistoricalEvidence), _)
        | ("zh", _, FinalizationObservationState::VerifiedRetained) => "receipt 确认资源按计划保留，不要删除。如果其他关闭条件均满足，请有权的人决定是否关闭并记录理由。已关闭时无需追加决定；无关 WI 可继续。".into(),
        ("ja", Some(FinalizationActionId::PreserveHistoricalEvidence), _)
        | ("ja", _, FinalizationObservationState::VerifiedRetained) => "receipt は計画どおりのリソース保持を確認しています。削除せず、他の条件を満たせば権限のある人にクローズ可否と理由の記録を依頼してください。すでにクローズ済みなら追加判断は不要で、無関係な WI は継続できます。".into(),
        (_, Some(FinalizationActionId::PreserveHistoricalEvidence), _)
        | (_, _, FinalizationObservationState::VerifiedRetained) => "The receipt confirms resources are retained by plan; do not delete them. If the other close checks pass, ask an authorized person whether to close and record why. No new decision is needed if already closed. Unrelated work can continue.".into(),
        ("zh", Some(FinalizationActionId::RecordCloseDecision), FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned)
        | ("zh", _, FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned) => "finalization 已验证；仅记录必需的人工 close 决定，不能把该建议当作授权。".into(),
        ("ja", Some(FinalizationActionId::RecordCloseDecision), FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned)
        | ("ja", _, FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned) => "finalization は検証済みです。必要な人間の close 判断だけを記録し、この案を権限として扱いません。".into(),
        (_, Some(FinalizationActionId::RecordCloseDecision), FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned)
        | (_, _, FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned) => "Finalization is verified; record only the required human close decision, and do not treat this suggestion as authorization.".into(),
        ("zh", Some(FinalizationActionId::RecordFinalizationReceipt), _) => "先观察精确分支和工作树资源，再使用绑定路径的 work-item finalize 命令记录 receipt；不要再次删除，完成前不要 close。".into(),
        ("ja", Some(FinalizationActionId::RecordFinalizationReceipt), _) => "正確な branch と worktree resource を再観測し、binding 済みの work-item finalize コマンドで receipt を記録します。削除を繰り返さず、完了前に close しません。".into(),
        (_, Some(FinalizationActionId::RecordFinalizationReceipt), _) => "Re-observe the exact branch and worktree resources, then use the bound work-item finalize command to record the receipt; do not delete again or close before it is complete.".into(),
        ("zh", Some(FinalizationActionId::InspectRecoveryConditions), _) => "核对 receipt、Contract、Work Item 和 repository 绑定，再按 Runtime 恢复入口处理。".into(),
        ("ja", Some(FinalizationActionId::InspectRecoveryConditions), _) => "receipt、Contract、Work Item、repository の binding を確認し、Runtime の復旧入口に従います。".into(),
        (_, Some(FinalizationActionId::InspectRecoveryConditions), _) => "Check the receipt, Contract, Work Item, and repository bindings, then use the Runtime recovery entry point.".into(),
        ("zh", Some(FinalizationActionId::VerifyFinalizationReceipt), _) => "重新观察资源和清理后置条件；只有有效计划确认未清理时才执行精确清理。".into(),
        ("ja", Some(FinalizationActionId::VerifyFinalizationReceipt), _) => "resource と cleanup の事後条件を再観測します。有効な plan が未 cleanup を確認した場合だけ正確な cleanup を実行します。".into(),
        (_, Some(FinalizationActionId::VerifyFinalizationReceipt), _) => "Re-observe resources and cleanup postconditions; clean only when a valid plan confirms cleanup is still required.".into(),
        ("zh", Some(FinalizationActionId::RecordCloseDecision), _) => "审阅当前生命周期状态并记录必需的人工作业；验证状态不扩大为授权。".into(),
        ("ja", Some(FinalizationActionId::RecordCloseDecision), _) => "現在のライフサイクル状態を確認して必要な人間の判断を記録します。検証状態を権限に拡張しません。".into(),
        (_, Some(FinalizationActionId::RecordCloseDecision), _) => "Review the current lifecycle state and record any required human decision; verification status is not authorization.".into(),
        ("zh", _, _) => "先检查恢复证据和资源观察；原因不明时保持停止，不执行删除。".into(),
        ("ja", _, _) => "まず復旧 evidence と resource observation を確認します。理由が不明な場合は停止し、削除しません。".into(),
        (_, _, _) => "Inspect recovery evidence and resource observations first; when the reason is unknown, stop and do not delete.".into(),
    }
}

pub(super) fn render_full_outcome(
    input: &OutcomeRenderInput,
    language: &str,
    finish_usage_reference: bool,
) -> String {
    let outcome = &input.outcome;
    let language = match language {
        "zh" | "ja" => language,
        _ => "en",
    };
    let historical_kind = outcome.historical_status.as_deref();
    let historical = historical_kind.is_some();
    let superseded = historical_kind == Some("superseded");
    let (marker, status) = if superseded {
        match language {
            "zh" => ("🟡", "历史已替代"),
            "ja" => ("🟡", "履歴として置換済み"),
            _ => ("🟡", "Superseded historical item"),
        }
    } else {
        outcome_status(&outcome.state, outcome.decision_state.as_ref(), language)
    };
    let report = &outcome.human_benefit_report;
    let task_report = outcome.task_outcome_report.as_ref();
    let not_recorded = match language {
        "zh" => "未记录",
        "ja" => "未記録",
        _ => "Not recorded",
    };
    let status_labels = match language {
        "zh" => ("验证状态", "生命周期状态", "人工决定状态", "治理信号"),
        "ja" => (
            "検証状態",
            "ライフサイクル状態",
            "人間の判断状態",
            "ガバナンスシグナル",
        ),
        _ => (
            "Verification",
            "Lifecycle",
            "Human decision",
            "Governance signal",
        ),
    };
    let (
        title,
        completed,
        problems,
        stops,
        resolved,
        avoided,
        remaining,
        unknowns,
        decisions,
        verification,
        impact,
        next_action,
        evidence,
    ) = match language {
        "zh" => (
            "结果",
            "已完成",
            "发现的问题",
            "触发的停止",
            "已解决的问题",
            "避免的风险",
            "剩余风险",
            "未知项",
            "人工决定",
            "验证",
            "影响",
            "下一步",
            "证据",
        ),
        "ja" => (
            "結果",
            "完了したこと",
            "発見された問題",
            "発動した停止",
            "解決した問題",
            "回避したリスク",
            "残存リスク",
            "不明点",
            "人間の判断",
            "検証",
            "影響",
            "次のアクション",
            "証拠",
        ),
        _ => (
            "Task Result",
            "What was completed",
            "Problems found",
            "Stops triggered",
            "Problems resolved",
            "Risks avoided",
            "Remaining risks",
            "Unknowns",
            "Human decisions",
            "Verification",
            "Impact",
            "Next action",
            "Evidence",
        ),
    };
    let not_ready = localized_not_ready_status(outcome, &input.reason_keys, language);
    let no_benefit = match language {
        "zh" => "用户可见收益尚未声明。",
        "ja" => "ユーザー向けの効果はまだ宣言されていません。",
        _ => "User-visible benefit has not been declared.",
    };
    let contract_language = match language {
        "zh" => "验收标准（Contract 原文） / Acceptance criteria (Contract language)",
        "ja" => "受入れ基準（Contract 原文） / Acceptance criteria (Contract language)",
        _ => "Acceptance criteria (Contract language)",
    };
    let lifecycle = localized_lifecycle_status(input.lifecycle_status.clone(), language);
    let human_decision_status = localized_human_decision_status(&input.human_decision, language);
    let governance_signal = localized_governance_signal(outcome.decision_state.as_ref(), language);
    let mut next = (if historical {
        if superseded {
            match language {
                "zh" => {
                    "保留原始历史证据；后续工作由 successor Work Item 负责，不要重新解释为当前失败。"
                }
                "ja" => {
                    "元の履歴 evidence を保持し、後続作業は successor Work Item で行います。現在の失敗とは解釈しません。"
                }
                _ => {
                    "Preserve the historical evidence; the successor owns follow-up work, and this is not a current failure."
                }
            }
        } else {
            match language {
                "zh" => {
                    "保留历史证据；如需当前结果，再用当前 Runtime 重新验证，不要将其解释为当前失败。"
                }
                "ja" => {
                    "履歴 evidence を保持し、current result が必要な場合だけ現在の Runtime で再検証してください。現在の失敗とは解釈しません。"
                }
                _ => {
                    "Preserve the historical evidence; reverify with the current Runtime only when a current result is needed, and do not treat it as a current failure."
                }
            }
        }
    } else if input.reason_keys.iter().any(|key| key == "evidence_expired") {
        stale_verification_next_action(language)
    } else {
        match (language, &outcome.state) {
            ("zh", OutcomeState::Verified) => {
                "审阅证据后再决定是否继续；🟢 不代表已授权合并或发布。"
            }
            ("zh", _) if outcome.decision_state == Some(DecisionState::Red) => {
                "修复无效证据并重新验证；在此之前保持停止。"
            }
            ("zh", _) => "补齐缺失证据并重新验证；在此之前保持停止。",
            ("ja", OutcomeState::Verified)
                if outcome.decision_state != Some(DecisionState::Red) =>
            {
                "証拠を確認してから続行を判断してください。🟢 はマージやリリースの承認ではありません。"
            }
            ("ja", _) if outcome.decision_state == Some(DecisionState::Red) => {
                "無効な evidence を修復して再検証してください。それまでは停止します。"
            }
            ("ja", _) => {
                "不足している証拠を補い、再検証してください。それまでは停止状態を維持します。"
            }
            (_, OutcomeState::Verified) if outcome.decision_state != Some(DecisionState::Red) => {
                "Review the evidence before deciding whether to proceed; 🟢 does not authorize merge or release."
            }
            (_, _) if outcome.decision_state == Some(DecisionState::Red) => {
                "Repair the invalid evidence and verify again; remain stopped until then."
            }
            (_, _) => "Repair the missing evidence and verify again; remain stopped until then.",
        }
    }).to_string();
    if let Some(key) = input.reason_keys.iter().find(|key| {
        matches!(
            key.as_str(),
            "acceptance_evidence_insufficient"
                | "intent_alignment_insufficient"
                | "scenario_coverage_insufficient"
                | "final_dimensions_insufficient"
                | "scope_out_of_range"
                | "authorization_insufficient"
        )
    }) {
        next = localized_governance_next_action(key, language);
    }
    if input.archived_unclosed {
        if matches!(
            input.finalization.state.as_str(),
            "not_observed" | "not_required"
        ) {
            next = match language {
                "zh" => "请真人审阅归档证据并明确决定是否关闭这个 WI。无关 WI 可继续。",
                "ja" => "担当者がアーカイブの証跡を確認し、この WI のクローズを判断してください。無関係な WI は継続できます。",
                _ => "Ask an authorized person to review the archive and decide whether to close this Work Item. Unrelated work can continue.",
            }
            .into();
        } else {
            next = localized_finalization_action(&input.finalization, language);
        }
    }
    if input.lifecycle_status == "invalidated" {
        next = invalidated_finish_next_action(language).into();
    }
    let failed_gate = if historical {
        None
    } else {
        outcome
            .failed_gate
            .as_deref()
            .or_else(|| task_report.and_then(|report| report.failed_gate.as_deref()))
    };
    let recovery_label = match language {
        "zh" => "失败 gate",
        "ja" => "失敗した gate",
        _ => "Failed gate",
    };
    let recovery_action_label = match language {
        "zh" => "恢复条件",
        "ja" => "復旧条件",
        _ => "Recovery condition",
    };
    let failed_gate_item = failed_gate.map(|gate| format!("{recovery_label}: {gate}"));
    let recovery_action = failed_gate.map(|gate| localized_recovery_action(gate, language));
    let mut unknowns_all = outcome.unknowns.clone();
    unknowns_all.extend(report.unknowns.iter().cloned());
    unknowns_all.sort();
    unknowns_all.dedup();
    let mut remaining_risks = Vec::new();
    if let Some(task_report) = task_report {
        remaining_risks.extend(calibrated_risk_claims(
            &task_report.sections.risks,
            language,
        ));
        remaining_risks.extend(calibrated_risk_claims(
            &task_report.sections.warnings,
            language,
        ));
        remaining_risks.extend(calibrated_risk_claims(
            &task_report.sections.residual_risks,
            language,
        ));
        remaining_risks.extend(
            task_report
                .sections
                .limitations
                .iter()
                .map(|claim| format_claim(claim, language, "limitation")),
        );
    }
    if remaining_risks.is_empty() {
        remaining_risks.push(localized_risk_absence(task_report, language));
    }
    remaining_risks.sort();
    remaining_risks.dedup();
    let mut problems_found = task_report
        .map(|report| claim_texts(&report.sections.findings))
        .unwrap_or_default();
    if !historical {
        problems_found.extend(
            input
                .reason_keys
                .iter()
                .map(|key| localized_governance_reason(key, language)),
        );
    } else if matches!(
        outcome.state,
        OutcomeState::NotReady | OutcomeState::Unknown
    ) {
        problems_found.push(not_ready.to_string());
    }
    if let Some(item) = failed_gate_item.as_ref() {
        problems_found.push(item.clone());
    }
    let finalization_relevant =
        input.archived_unclosed || input.finalization.state.as_str() != "not_observed";
    if finalization_relevant {
        problems_found.push(localized_finalization_status(&input.finalization, language));
    }
    let acceptance_results = human_acceptance_results(&outcome.acceptance_results);
    let localized_summary = if historical {
        if superseded {
            match language {
                "zh" => {
                    "该 Work Item 已作为历史 predecessor 被显式替代；原始证据未被重写，也未按当前 Runtime 重验证。"
                }
                "ja" => {
                    "この Work Item は履歴 predecessor として明示的に置換されました。元の evidence は書き換えず、現在の Runtime では再検証していません。"
                }
                _ => {
                    "This Work Item was explicitly superseded as a historical predecessor; original evidence was not rewritten or revalidated under the current Runtime."
                }
            }
        } else {
            match language {
                "zh" => "历史验证证据未按当前 Runtime 重新验证；这不是当前失败。",
                "ja" => {
                    "履歴の検証 evidence は現在の Runtime で再検証されていません。現在の失敗ではありません。"
                }
                _ => {
                    "Historical verification evidence was not revalidated under the current Runtime; this is not a current failure."
                }
            }
        }
    } else {
        localized_outcome_summary(&outcome.state, outcome.decision_state.as_ref(), language)
    };
    let mut completed_items = vec![localized_summary.to_string()];
    if let Some(report) = task_report {
        completed_items.extend(claim_texts(&report.sections.delivered_changes));
        if let Some(release) = report.release.as_ref() {
            completed_items.push(localized_release_projection(release, language));
        }
    }
    if let Some(cleanup) = input.finalization.cleanup.as_ref() {
        completed_items.extend(localized_cleanup_items(
            cleanup,
            &input.finalization,
            language,
        ));
    }
    if completed_items.len() == 1 && !acceptance_results.is_empty() {
        completed_items.push(contract_language.to_string());
        completed_items.extend(acceptance_results.clone());
    }
    if !acceptance_results.is_empty()
        && !completed_items.iter().any(|item| item == contract_language)
    {
        completed_items.push(contract_language.to_string());
    }
    let impact_items = if report.user_visible_changes.is_empty() && report.affected_users.is_empty()
    {
        vec![no_benefit.to_string()]
    } else {
        report
            .user_visible_changes
            .iter()
            .chain(report.affected_users.iter())
            .cloned()
            .collect()
    };
    let verification_items = if outcome.evidence_refs.is_empty() {
        vec![status.to_string()]
    } else {
        outcome
            .evidence_refs
            .iter()
            .map(|reference| format!("{status}: {reference}"))
            .collect()
    };
    let decision_items = match &input.human_decision {
        HumanDecisionProjection::Missing => vec![human_decision_status.clone()],
        HumanDecisionProjection::Valid {
            decision,
            assurance,
        } => {
            vec![render_human_decision(
                decision,
                assurance.as_deref(),
                language,
                not_recorded,
            )]
        }
        HumanDecisionProjection::Invalid(reason) => {
            let label = match language {
                "zh" => "未知：结构化人工决定记录无效",
                "ja" => "不明：構造化された人間の判断記録が無効です",
                _ => "Unknown: structured human decision record is invalid",
            };
            vec![format!("{label} ({reason})")]
        }
    };
    let mut stop_items = task_report
        .map(|report| claim_texts(&report.sections.forced_stops))
        .unwrap_or_default();
    if historical {
        stop_items.clear();
    } else if stop_items.is_empty() && !input.reason_keys.is_empty() {
        stop_items = input
            .reason_keys
            .iter()
            .map(|key| localized_governance_reason(key, language))
            .collect();
    } else if matches!(
        outcome.state,
        OutcomeState::NotReady | OutcomeState::Unknown
    ) {
        stop_items = vec![not_ready.to_string()];
    }
    if let Some(action) = recovery_action.as_ref() {
        stop_items.push(format!("{recovery_action_label}: {action}"));
    }
    if finalization_relevant {
        stop_items.push(format!(
            "{recovery_action_label}: {}",
            localized_finalization_action(&input.finalization, language)
        ));
    }
    let resolved_items = task_report
        .map(|report| claim_texts(&report.sections.resolutions))
        .unwrap_or_default();
    let avoided_items = task_report
        .map(|report| claim_texts(&report.sections.avoided_impact))
        .unwrap_or_default();
    let headline = if input.lifecycle_status == "invalidated" {
        localized_lifecycle_status(input.lifecycle_status.clone(), language)
    } else {
        status.to_owned()
    };
    let header = format!(
        "Outcome: {marker} {headline} — {}\n{title}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}",
        outcome.work_item_id,
        status_labels.0,
        status,
        status_labels.1,
        lifecycle,
        status_labels.2,
        human_decision_status,
        status_labels.3,
        governance_signal,
    );
    let usage_heading = match language {
        "zh" => "用量",
        "ja" => "使用量",
        _ => "Usage",
    };
    let usage_section = format!(
        "\n\n{usage_heading}\n{}",
        bullet_lines(
            &localized_usage_items(
                task_report,
                language,
                if finish_usage_reference {
                    UsagePresentation::FinishReference
                } else {
                    UsagePresentation::HumanView
                },
            ),
            not_recorded
        )
    );
    append_delivery_continuity(
        format!(
            "{header}\n\n{completed}\n{}\n\n{problems}\n{}\n\n{stops}\n{}\n\n{resolved}\n{}\n\n{avoided}\n{}\n\n{remaining}\n{}\n\n{unknowns}\n{}\n\n{decisions}\n{}\n\n{verification}\n{}{usage_section}\n\n{impact}\n{}\n\n{next_action}\n- {next}\n\n{evidence}\n{}",
            bullet_lines(&completed_items, not_recorded),
            bullet_lines(&problems_found, not_recorded),
            bullet_lines(&stop_items, not_recorded),
            bullet_lines(&resolved_items, not_recorded),
            bullet_lines(&avoided_items, not_recorded),
            bullet_lines(&remaining_risks, not_recorded),
            bullet_lines(&unknowns_all, not_recorded),
            bullet_lines(&decision_items, not_recorded),
            bullet_lines(&verification_items, not_recorded),
            bullet_lines(&impact_items, not_recorded),
            bullet_lines(&outcome.evidence_refs, not_recorded),
        ),
        input.delivery_continuity.as_ref(),
        language,
    )
}

fn localized_cleanup_items(
    cleanup: &OutcomeFinalizationCleanupProjection,
    finalization: &FinalizationProjection,
    language: &str,
) -> Vec<String> {
    let (heading, deleted, retained, unknown, reason, evidence, action, state) = match language {
        "zh" => (
            "清理结果",
            "已删除",
            "保留",
            "未知",
            "receipt 绑定原因",
            "证据",
            "下一步动作",
            "状态",
        ),
        "ja" => (
            "クリーンアップ結果",
            "削除済み",
            "保持",
            "不明",
            "receipt に紐づく理由",
            "Evidence",
            "次のアクション",
            "状態",
        ),
        _ => (
            "Cleanup result",
            "Deleted",
            "Retained",
            "Unknown",
            "Receipt-bound reason",
            "Evidence",
            "Next action",
            "State",
        ),
    };
    let mut items = vec![format!(
        "{heading}: {deleted} {}, {retained} {}, {unknown} {}",
        cleanup.deleted_count, cleanup.retained_count, cleanup.unknown_count
    )];
    items.extend(cleanup.resources.iter().map(|resource| {
        format!(
            "{}: {} = {} ({}: {}; {})",
            cleanup_disposition_label(resource.disposition, language),
            resource.kind,
            resource.identity,
            state,
            resource.state,
            cleanup_disposition_name(resource.disposition),
        )
    }));
    items.push(format!("{reason}: {}", cleanup.reason));
    if !cleanup.evidence_refs.is_empty() {
        items.push(format!("{evidence}: {}", cleanup.evidence_refs.join(", ")));
    }
    if let Some(next_action) = finalization.next_action.as_ref() {
        let mut action_text = format!(
            "{action}: {} — {}",
            finalization_action_id_name(next_action.id),
            localized_finalization_action(finalization, language),
        );
        if let Some(argv) = next_action.argv.as_ref() {
            action_text.push_str(&format!("; command: {}", argv.join(" ")));
        }
        items.push(action_text);
    }
    items
}

fn cleanup_disposition_name(disposition: OutcomeFinalizationResourceDisposition) -> &'static str {
    match disposition {
        OutcomeFinalizationResourceDisposition::Deleted => "deleted",
        OutcomeFinalizationResourceDisposition::Retained => "retained",
        OutcomeFinalizationResourceDisposition::Unknown => "unknown",
    }
}

fn cleanup_disposition_label(
    disposition: OutcomeFinalizationResourceDisposition,
    language: &str,
) -> &'static str {
    match (language, disposition) {
        ("zh", OutcomeFinalizationResourceDisposition::Deleted) => "已删除",
        ("zh", OutcomeFinalizationResourceDisposition::Retained) => "保留",
        ("zh", OutcomeFinalizationResourceDisposition::Unknown) => "未知",
        ("ja", OutcomeFinalizationResourceDisposition::Deleted) => "削除済み",
        ("ja", OutcomeFinalizationResourceDisposition::Retained) => "保持",
        ("ja", OutcomeFinalizationResourceDisposition::Unknown) => "不明",
        (_, OutcomeFinalizationResourceDisposition::Deleted) => "Deleted",
        (_, OutcomeFinalizationResourceDisposition::Retained) => "Retained",
        (_, OutcomeFinalizationResourceDisposition::Unknown) => "Unknown",
    }
}

fn finalization_action_id_name(action: FinalizationActionId) -> &'static str {
    match action {
        FinalizationActionId::InspectCurrentObservation => "inspect_current_observation",
        FinalizationActionId::RecordFinalizationReceipt => "record_finalization_receipt",
        FinalizationActionId::VerifyFinalizationReceipt => "verify_finalization_receipt",
        FinalizationActionId::InspectRecoveryConditions => "inspect_recovery_conditions",
        FinalizationActionId::RecordHistoricalRecovery => "record_historical_recovery",
        FinalizationActionId::CleanupExternalResource => "cleanup_external_resource",
        FinalizationActionId::RecordCloseDecision => "record_close_decision",
        FinalizationActionId::PreserveHistoricalEvidence => "preserve_historical_evidence",
        FinalizationActionId::StopAndPreserveEvidence => "stop_and_preserve_evidence",
    }
}

fn localized_recovery_action(gate: &str, language: &str) -> String {
    match (language, gate) {
        ("zh", "finish.verification") => {
            "记录当前有效的验证证据，重新 preflight，然后重试 finish。".into()
        }
        ("ja", "finish.verification") => {
            "現在の有効な検証 evidence を記録し、preflight を再実行して finish を再試行します。"
                .into()
        }
        (_, "finish.verification") => {
            "Record valid current verification evidence, rerun preflight, and retry finish.".into()
        }
        ("zh", "finish.preflight") => "记录新的非红色 preflight 结果，然后重试 finish。".into(),
        ("ja", "finish.preflight") => {
            "新しい非 red の preflight 結果を記録してから finish を再試行します。".into()
        }
        (_, "finish.preflight") => {
            "Record a fresh non-red preflight result, then retry finish.".into()
        }
        ("zh", _) => "修复失败的治理条件，完成新的检查后重试 finish。".into(),
        ("ja", _) => {
            "失敗した governance 条件を修正し、新しい check 後に finish を再試行します。".into()
        }
        (_, _) => {
            "Repair the failed governance condition, complete fresh checks, and retry finish."
                .into()
        }
    }
}

fn claim_texts(claims: &[OutcomeClaim]) -> Vec<String> {
    claims
        .iter()
        .filter(|claim| !claim.text.trim().is_empty())
        .map(|claim| {
            if claim.inference {
                format!("Inference: {}", claim.text)
            } else {
                claim.text.clone()
            }
        })
        .collect()
}

fn format_claim(claim: &OutcomeClaim, language: &str, kind: &str) -> String {
    let text = if claim.inference {
        format!("Inference: {}", claim.text)
    } else {
        claim.text.clone()
    };
    if kind == "limitation" {
        match language {
            "zh" => format!("限制：{text}"),
            "ja" => format!("制限：{text}"),
            _ => format!("Limitation: {text}"),
        }
    } else {
        text
    }
}

fn localized_release_projection(projection: &OutcomeReleaseProjection, language: &str) -> String {
    let mut fields = Vec::new();
    let labels = match language {
        "zh" => ("版本", "发布链接", "安装验收", "升级验收", "清理状态"),
        "ja" => (
            "バージョン",
            "リリースリンク",
            "インストール受入れ",
            "アップグレード受入れ",
            "クリーンアップ状態",
        ),
        _ => (
            "Version",
            "Release link",
            "Install acceptance",
            "Upgrade acceptance",
            "Cleanup status",
        ),
    };
    if let Some(value) = projection.version.as_deref() {
        fields.push(format!("{}: {value}", labels.0));
    }
    if let Some(value) = projection.release_link.as_deref() {
        fields.push(format!("{}: {value}", labels.1));
    }
    if let Some(value) = projection.install_acceptance.as_deref() {
        fields.push(format!("{}: {value}", labels.2));
    }
    if let Some(value) = projection.upgrade_acceptance.as_deref() {
        fields.push(format!("{}: {value}", labels.3));
    }
    if let Some(value) = projection.cleanup_status.as_deref() {
        fields.push(format!("{}: {value}", labels.4));
    }
    let evidence = projection.evidence_refs.join(", ");
    if !evidence.is_empty() {
        let evidence_label = match language {
            "zh" => "证据",
            "ja" => "Evidence",
            _ => "Evidence",
        };
        fields.push(format!("{evidence_label}: {evidence}"));
    }
    let heading = match language {
        "zh" => "发布结果",
        "ja" => "リリース結果",
        _ => "Release result",
    };
    format!("{heading}: {}", fields.join("; "))
}

fn calibrated_risk_claims(claims: &[OutcomeClaim], language: &str) -> Vec<String> {
    claims
        .iter()
        .filter(|claim| !claim.text.trim().is_empty())
        .map(|claim| {
            let lower = claim.text.to_ascii_lowercase();
            if lower.contains("test")
                && lower.contains("weak")
                && (lower.contains("no ") || lower.contains("not "))
            {
                let scope = if claim.evidence_refs.is_empty() {
                    match language {
                        "zh" => "引用的检查范围未记录".into(),
                        "ja" => "参照された検査範囲は未記録".into(),
                        _ => "the referenced check scope is not recorded".into(),
                    }
                } else {
                    claim.evidence_refs.join(", ")
                };
                match language {
                    "zh" => format!(
                        "测试弱化扫描：在所引用的检查范围（{scope}）内未触发规则；这不等于证明测试未被弱化。"
                    ),
                    "ja" => format!(
                        "テスト弱化スキャン：参照された検査範囲（{scope}）ではルールは発動していません。テストが弱化されていないことの証明ではありません。"
                    ),
                    _ => format!(
                        "Test-weakening scan: no trigger was recorded for the referenced check scope ({scope}); this does not prove that tests were not weakened."
                    ),
                }
            } else {
                format_claim(claim, language, "risk")
            }
        })
        .collect()
}

fn localized_risk_absence(task_report: Option<&TaskOutcomeReport>, language: &str) -> String {
    if task_report.is_none() {
        return match language {
            "zh" => "风险评估：未记录。".into(),
            "ja" => "リスク評価：未記録。".into(),
            _ => "Risk findings: Not recorded.".into(),
        };
    }
    let has_evidence = task_report.is_some_and(|report| {
        report
            .bindings
            .evidence_refs
            .iter()
            .any(|reference| !reference.trim().is_empty())
    });
    if !has_evidence {
        return match language {
            "zh" => "风险评估：未评估；没有可用的证据范围。".into(),
            "ja" => "リスク評価：未評価。利用可能な evidence 範囲がありません。".into(),
            _ => "Risk findings: Not assessed; no usable evidence scope is recorded.".into(),
        };
    }
    match language {
        "zh" => "风险评估：未记录；现有证据未声明已完成风险检查。".into(),
        "ja" => "リスク評価：未記録。現存する evidence はリスク検査の完了を宣言していません。".into(),
        _ => "Risk findings: Not recorded; the available evidence does not declare that a risk check was completed.".into(),
    }
}

fn bullet_lines(items: &[String], none: &str) -> String {
    if items.is_empty() {
        format!("- {none}")
    } else {
        items
            .iter()
            .map(|item| format!("- {item}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn human_acceptance_results(results: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for result in results {
        if result.starts_with(char::is_whitespace) && !normalized.is_empty() {
            if let Some(previous) = normalized.last_mut() {
                previous.push_str(result);
            }
        } else {
            normalized.push(result.clone());
        }
    }
    normalized
}

fn outcome_status(
    state: &OutcomeState,
    decision_state: Option<&DecisionState>,
    language: &str,
) -> (&'static str, &'static str) {
    let decision_state = decision_state.unwrap_or(match state {
        OutcomeState::Verified => &DecisionState::Green,
        OutcomeState::Partial | OutcomeState::NotReady | OutcomeState::Unknown => {
            &DecisionState::Yellow
        }
    });
    let marker = match decision_state {
        DecisionState::Green => "🟢",
        DecisionState::Yellow => "🟡",
        DecisionState::Red => "🔴",
    };
    let label = match (language, state) {
        ("zh", OutcomeState::Verified) => "已声明的验证通过",
        ("zh", OutcomeState::Partial) => "部分验证",
        ("zh", OutcomeState::NotReady) => "验证尚未就绪",
        ("zh", OutcomeState::Unknown) => "验证状态未知",
        ("ja", OutcomeState::Verified) => "宣言された検証済み",
        ("ja", OutcomeState::Partial) => "検証は一部のみ",
        ("ja", OutcomeState::NotReady) => "検証未準備",
        ("ja", OutcomeState::Unknown) => "検証状態不明",
        (_, OutcomeState::Verified) => "Declared verification passed",
        (_, OutcomeState::Partial) => "Partial verification",
        (_, OutcomeState::NotReady) => "Verification not ready",
        (_, OutcomeState::Unknown) => "Verification status unknown",
    };
    (marker, label)
}
fn localized_lifecycle_status(status: String, language: &str) -> String {
    match (language, status.as_str()) {
        ("zh", "implementation_active") => "实施中".into(),
        ("zh", "checkpointed") => "已建立检查点".into(),
        ("zh", "invalidated") => "已作废，未完工".into(),
        ("zh", "finish_ready") => "已具备 finish 条件".into(),
        ("zh", "blocked") => "已阻断".into(),
        ("zh", "archived") => "已归档".into(),
        ("zh", "closed") => "已关闭".into(),
        ("zh", "historical") => "历史记录".into(),
        ("zh", "historical_superseded") => "历史记录（已替代）".into(),
        ("zh", _) => "状态未知".into(),
        ("ja", "implementation_active") => "実装中".into(),
        ("ja", "checkpointed") => "チェックポイント済み".into(),
        ("ja", "invalidated") => "無効（完了前）".into(),
        ("ja", "finish_ready") => "finish 準備完了".into(),
        ("ja", "blocked") => "ブロック中".into(),
        ("ja", "archived") => "アーカイブ済み".into(),
        ("ja", "closed") => "クローズ済み".into(),
        ("ja", "historical") => "履歴".into(),
        ("ja", "historical_superseded") => "履歴（置換済み）".into(),
        ("ja", _) => "状態不明".into(),
        (_, "implementation_active") => "Implementation active".into(),
        (_, "checkpointed") => "Checkpointed".into(),
        (_, "invalidated") => "Invalidated before finish".into(),
        (_, "finish_ready") => "Ready to finish".into(),
        (_, "blocked") => "Blocked".into(),
        (_, "archived") => "Archived".into(),
        (_, "closed") => "Closed".into(),
        (_, "historical") => "Historical".into(),
        (_, "historical_superseded") => "Superseded historical record".into(),
        (_, _) => "Unknown".into(),
    }
}

fn localized_human_decision_status(decision: &HumanDecisionProjection, language: &str) -> String {
    match decision {
        HumanDecisionProjection::Missing => match language {
            "zh" => "未记录".into(),
            "ja" => "未記録".into(),
            _ => "Not recorded".into(),
        },
        HumanDecisionProjection::Valid { decision, .. } => match language {
            "zh" => format!("已记录：{}", decision.decision),
            "ja" => format!("記録済み：{}", decision.decision),
            _ => format!("Recorded: {}", decision.decision),
        },
        HumanDecisionProjection::Invalid(_) => match language {
            "zh" => "未知：结构化人工决定记录无效".into(),
            "ja" => "不明：構造化された人間の判断記録が無効".into(),
            _ => "Unknown: structured human decision record is invalid".into(),
        },
    }
}

fn localized_governance_signal(decision_state: Option<&DecisionState>, language: &str) -> String {
    match (language, decision_state) {
        ("zh", Some(DecisionState::Green)) => "绿色；不是人工批准".into(),
        ("zh", Some(DecisionState::Yellow)) => "黄色；需要关注，不是人工批准".into(),
        ("zh", Some(DecisionState::Red)) => "红色；必须停止，不是人工批准".into(),
        ("zh", None) => "未知".into(),
        ("ja", Some(DecisionState::Green)) => "緑。人間の承認ではありません".into(),
        ("ja", Some(DecisionState::Yellow)) => "黄。人間の承認ではありません".into(),
        ("ja", Some(DecisionState::Red)) => "赤。停止が必要で、人間の承認ではありません".into(),
        ("ja", None) => "不明".into(),
        (_, Some(DecisionState::Green)) => "Green; not a human approval".into(),
        (_, Some(DecisionState::Yellow)) => "Yellow; not a human approval".into(),
        (_, Some(DecisionState::Red)) => "Red; stop required, not a human approval".into(),
        (_, None) => "Unknown".into(),
    }
}

fn localized_outcome_summary(
    state: &OutcomeState,
    _decision_state: Option<&DecisionState>,
    language: &str,
) -> &'static str {
    match (language, state) {
        ("zh", OutcomeState::Verified) => "验证证据有效；用户可见收益尚未声明。",
        ("zh", OutcomeState::NotReady) => "结果尚未准备好；具体治理缺口见下方原因。",
        ("zh", OutcomeState::Partial) => "验证证据部分有效；结果仍需关注。",
        ("zh", OutcomeState::Unknown) => "结果状态未知；当前操作已停止，具体原因见下方。",
        ("ja", OutcomeState::Verified) => {
            "検証 evidence は有効ですが、ユーザー向けの効果はまだ宣言されていません。"
        }
        ("ja", OutcomeState::NotReady) => {
            "結果はまだ準備できていません。具体的な governance の不足は下記の理由を参照してください。"
        }
        ("ja", OutcomeState::Partial) => {
            "検証 evidence は一部有効ですが、結果にはまだ確認が必要です。"
        }
        ("ja", OutcomeState::Unknown) => {
            "結果の状態は不明です。現在の操作は停止し、具体的な理由は下記を参照してください。"
        }
        (_, OutcomeState::Verified) => {
            "Verification evidence is valid; user-visible benefit remains explicitly unknown."
        }
        (_, OutcomeState::NotReady) => {
            "The outcome is not ready; see the reasons below for the specific governance gap."
        }
        (_, OutcomeState::Partial) => {
            "Verification evidence is partially valid; the outcome still needs attention."
        }
        (_, OutcomeState::Unknown) => {
            "The outcome state is unknown; the current operation is stopped and the specific reason is listed below."
        }
    }
}
fn render_human_decision(
    decision: &HumanDecision,
    assurance: Option<&str>,
    language: &str,
    not_recorded: &str,
) -> String {
    let (
        decision_label,
        actor_label,
        authority_label,
        assurance_label,
        reason_label,
        evidence_label,
        policy_label,
        decided_label,
        resume_label,
    ) = match language {
        "zh" => (
            "决定",
            "执行人",
            "授权来源",
            "保证级别",
            "理由",
            "证据引用",
            "策略引用",
            "决定时间",
            "恢复条件",
        ),
        "ja" => (
            "判断",
            "実行者",
            "権限の出所",
            "保証レベル",
            "理由",
            "evidence 参照",
            "policy 参照",
            "判断日時",
            "再開条件",
        ),
        _ => (
            "Decision",
            "Actor",
            "Authority source",
            "Assurance level",
            "Reason",
            "Evidence refs",
            "Policy refs",
            "Decided at",
            "Resume condition",
        ),
    };
    let evidence_refs = if decision.evidence_refs.is_empty() {
        not_recorded.to_string()
    } else {
        decision.evidence_refs.join(", ")
    };
    let policy_refs = if decision.policy_refs.is_empty() {
        not_recorded.to_string()
    } else {
        decision.policy_refs.join(", ")
    };
    let resume_condition = decision.resume_condition.as_deref().unwrap_or(not_recorded);
    let unknown_assurance = match language {
        "zh" => "未知",
        "ja" => "不明",
        _ => "Unknown",
    };
    let assurance = assurance.unwrap_or(unknown_assurance);
    format!(
        "{decision_label}: {}\n  {actor_label}: {}\n  {authority_label}: {}\n  {assurance_label}: {assurance}\n  {reason_label}: {}\n  {evidence_label}: {evidence_refs}\n  {policy_label}: {policy_refs}\n  {decided_label}: {}\n  {resume_label}: {resume_condition}",
        decision.decision,
        decision.actor,
        decision.authority_source,
        decision.reason,
        decision.decided_at,
    )
}
