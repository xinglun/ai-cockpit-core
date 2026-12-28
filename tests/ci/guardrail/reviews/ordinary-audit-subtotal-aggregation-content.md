# 普通审计页小计独立内容评审

**接受本候选两路径的普通工程内容。** 评审者 OpenAI Codex，独立 AI 工程验收会话 `/root`，未参与实现。评审时间 `2026-12-29T04:39:23+09:00`（Mac 本机时间）。

- 候选 `d706a329e765bd67d48654edba42fdf06d2b5fe4`，tree `ecc0edc0247a437b020695918f34e7012a0dc1bf`。
- 已受入计划父 `be645789f356f9feac292117f44bd1961b84b434`，计划摘要 `6b24f3ec5b3a5ab85c6a29be82d98d278e7a7771b953fbac908df807c5649acb`。正式基准 `2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd`。
- 实际范围仅 `crates/cockpit-repository/src/audit_query.rs`，blob `7db3b52ce193e5589a8af3288c93ff518b4420f9`，以及 `crates/cockpit-repository/tests/audit_query.rs`，blob `5cdc49fd7527a2f4f37623d8c64ec27edcc94a82`。

生产差异仅在已经分页的条目上借用原分组键，并把配置模型与来源种类各自的排序延至分组完成。借用键保持原 `BTreeMap` 顺序，插入时保留原去重条件，输出仍为 owned 的同型小计。原条目选择、角色/阶段缺失错误、assurance 归并、计数缺失传播、checked overflow、总计、事件顺序、游标与快照代码未变。JSON 字段和类型未变。原测试断言保留，原 fixture 调用继续使用同一默认配置模型。新增测试覆盖分组与模型排序、配置模型和来源种类去重、JSON 小计、总计、查询前后文件摘要一致。新增 fixture 只有一种来源种类，多个来源种类的相对顺序及独立溢出场景本次仅做静态核对。

## 本机定向证据

固定 detached 副本，前后 HEAD、tree 与干净工作区一致。Rust/Cargo 1.100.1，默认 TMPDIR，单槽和物理独立 target/build-dir。测试未输出实际夹具路径。原始日志 `evidence/codex-independent-d706a32-fixed-audit-subtotals-20261229-043633.log`，SHA-256 `dad42f41a9d8768b5bae4a032da4e925d37c11b975a8200ee3b2e2f0b7d3d393`。

| 测试 | Cargo 退出 | 命令秒数 | 测试秒数 |
| --- | ---: | ---: | ---: |
| `audit_subtotals_order_groups_and_deduplicate_configured_models` | 0 | 122.940 | 1.78 |
| `audit_cursor_binds_source_snapshot_and_page_totals` | 0 | 1.646 | 1.46 |
| `combined_filters_cursor_and_page_totals_keep_unknown_coverage_explicit` | 0 | 1.645 | 1.46 |
| `usage_query_filters_runtime_received_time_and_preserves_unknown_counts` | 0 | 1.441 | 1.26 |
| `filtered_export_reuses_query_page_and_legacy_export_remains_schema_one` | 0 | 1.294 | 1.10 |

本机既有 `cockpit-guardrail <固定副本> d706a329e765bd67d48654edba42fdf06d2b5fe4` 退出 1，精确构建提交未确认。输出对上述每条路径均为 `no accepted decision planned first and accepted this content`。此候选只有计划受入记录，尚无绑定这两个 blob 的项目正式最终内容受入。保留实际门禁失败，不写入任何正式记录。此次普通工程内容决定和五项定向测试仅覆盖所列范围。性能未测、无性能收益结论，完整门禁未通过。
