---
author: Ray
title: "协作不变量覆盖情况"
description: "将十条协作语言语义不变量映射到既有的自动化测试覆盖，引用确切的测试文件与函数，并准确说明剩余边界。"
audience: [maintainer, reviewer, contributor]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 协作不变量覆盖情况

下表将[协作语言契约](collaboration-language-contract.zh-CN.md)的十条语义不变量与对应的自动化测试关联起来。

## 覆盖情况表

| # | 不变量 | 今天是否自动化? | 测试 | 断言内容 |
| --- | --- | --- | --- | --- |
| 1 | 验证通过 ≠ 全面受理/合并授权 | **是(有界)** | `crates/cockpit-cli/tests/outcome_handoff.rs::default_lifecycle_commands_emit_localized_handoffs_without_changing_stdout_json` | 让同一个 Work Item 经历 `finish`、`archive`、`close`,断言这三步的本地化交接都以绿色的“已声明的验证通过”开头,并列出未知项、人工决定和下一步。`archive` 与 `close` 之间记录的 `Deleted` 终结只是夹具步骤,不是单独断言的交接。`close` 传入显式 `--human-decision`,并显示记录的决定。未断言缺少决定时会被拒绝,也未断言已授权合并。 |
| 2 | 空记录 ≠ 无风险 | **是** | `crates/cockpit-repository/tests/outcome_report.rs::human_renderer_does_not_infer_risk_absence_or_test_strength_from_empty_fields` | 渲染一个风险/测试削弱字段为空的 Outcome,断言人类可读文本从不会因数据缺失而声称"未发现风险"或等价的正面结论。 |
| 3 | 未知事实不能由表达层补全 | **是(部分)** | `crates/cockpit-core/tests/adversarial_v2.rs::multilingual_adversarial_corpus_binds_wording_as_data` | 遍历 `tests/adversarial/manifest.json` 中的语义案例并通过 `evaluate()` 断言评估结果绑定于案例数据而非措辞。仅覆盖该清单中已收录的对抗性措辞,并非穷尽。 |
| 4 | 历史记录不能无依据地变成当前的通过/失败 | **是** | `crates/cockpit-repository/tests/outcome_report.rs::human_renderer_preserves_historical_and_superseded_distinctions`、`::archived_report_tamper_is_red_and_not_reprojected_as_verified` | 断言 `runtime_historical` 记录保留其历史措辞(不会出现本应用于当前失败的"Repair the missing evidence"文案),以及被篡改的归档报告会渲染为红色,而不是被静默地重新投影为已验证。 |
| 5 | 同一事实在 CLI/MCP/摘要/完整报告中保持一致 | **是** | `crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs::cli_subprocess_and_mcp_handler_agree_on_the_same_outcome` | 为 CLI 一侧启动真实 `ai-cockpit` 二进制子进程,为 MCP 一侧在进程内调用生产处理器,针对同一受控仓库与 Work Item，机器 `OutcomeV2` 做精确相等比较；英文、简体中文和日文的人类交接则比较原因、未知项、授权和后果语义，而不要求自然语言逐字相等。 |
| 6 | 更换语言不改变事实/授权范围/后果 | **是(有界)** | `crates/cockpit-cli/tests/outcome_handoff.rs::default_lifecycle_commands_emit_localized_handoffs_without_changing_stdout_json`;`crates/cockpit-core/tests/adversarial_v2.rs::multilingual_adversarial_corpus_binds_wording_as_data` | CLI 测试为每种语言(`en`/`zh-CN`/`ja`)使用独立的 Work Item 夹具,向真实二进制的生命周期命令传入 `--language`,并把 `AI_COCKPIT_LANGUAGE` 设为另一回退值,断言各条 stdout JSON 结果的字段以及本地化的 stderr 交接;不做跨语言的 stdout 比较。对抗性语料测试进一步检查每个语义案例在每种语言下的 5 种措辞变体评估结果相同。 |
| 7 | 展示的下一步与当前 Runtime 状态/策略一致 | **是(有界)** |`crates/cockpit-repository/tests/scenario_matrix_next_action.rs`; `crates/cockpit-cli/tests/collaboration_consistency.rs::displayed_option_state_and_runtime_transition_stay_consistent_through_resume`; `::interrupted_verification_holds_unconfirmed_owned_custody_without_redispatch` | 仓库测试将展示的下一步与实际观测的场景绑定。CLI 测试验证两条独立路径：记录已展示的人工决定后，可以建立检查点并取得新的验证证据；中断后若无法确认原进程的管控状态，则暂停验证，不重新派发，也不出具通过凭证。覆盖仅限这些场景。 |
| 8 | 既有授权是否适用由规则与记录决定,不因会话切换而改变 | **是(有界)** | `crates/cockpit-repository/tests/preflight_review.rs::bounded_human_review_survives_snapshot_refresh_but_not_contract_change`; `::exact_local_review_correction_requires_a_fresh_receipt`; `crates/cockpit-cli/tests/collaboration_handoff.rs::new_agent_reconstructs_handoff_from_runtime_records_without_conversation_history` | preflight 测试区分授权和验证时效。范围内的快照更新保留有界授权，但必须重新验证；Contract 变更需要新的决定，被纠正的回执不能授权 checkpoint。交接重建现在从声明授权加上 preflight、最新证据和治理控制记录推导 `applicable`,因此只读取 authority 字段不能证明适用性。覆盖不模拟所有可能的调用者身份转换。 |
| 9 | 每个需要人工决定的问题都指明对象/影响/恢复条件 | **是** | `crates/cockpit-repository/tests/contract_preflight.rs::assert_human_decision_request_is_complete`,由 `::scaffold_preflight_is_not_ready_and_records_human_review_requirements` 与 `::high_risk_scenario_coverage_stops_at_preflight_for_human_review` 调用 | 断言 `what_happened`、`why_it_matters`、`question`、`resume_condition`、`options`、`recommended_option`、`recommendation_reason` 均非空,`recommended_option` 指向某个已提供的选项,且每个选项的 `id`/`label`/`effect` 均非空——针对两个独立触发的真实 `needs_human_confirmation` 场景进行检查。 |
| 10 | 摘要可以省略细节但不能隐藏阻断/关键未知项/必要决定 | **是** | `crates/cockpit-repository/src/outcome_render/render_tests.rs::human_renderer_preserves_blockers_and_unknowns_in_summary`; `crates/cockpit-repository/tests/outcome_report.rs::default_summary_is_four_part_and_full_view_retains_audit_sections` | 直接断言已填充的验收/意图阻断、失败 gate、恢复条件和未声明收益仍保留在摘要中；集成测试断言摘要第二行的人工下一步、摘要各段标题，以及完整视图包含 Problems found 与 Evidence。 |

## 如何阅读本表

- **是**表示本仓库自身测试套件中已存在一个通过的测试,确实按不变量所述强制执行,本页引用了确切的函数。
- **部分**表示存在真实覆盖,但未触及不变量所述的全部情形(见该行说明)。
- **是(有界)**(不变量 1、6、7、8)表示所引测试只执行该不变量的特定路径,不覆盖所有状态、选项或调用者身份。

## 剩余边界

不变量7不再是名义上的零覆盖缺口:仓库和 CLI 测试提供绑定实际观测
Runtime 状态的有界可执行检查。注册表将场景 ID 绑定到可执行检查注册表，增加
人类语义对齐、finalization 动作分类、有界 Outcome 组装检查和分阶段 Runtime
诊断。暂不支持的子进程计数保持 unavailable，而不是估算为零。这些检查都不是
覆盖所有状态、选项或调用者身份组合的通用判定器。
