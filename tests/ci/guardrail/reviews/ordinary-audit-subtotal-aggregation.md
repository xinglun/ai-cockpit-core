# 普通审计页小计聚合独立计划评审

- 评审结论 **接受此确切普通工程计划**。
- 评审者 OpenAI Codex，独立 AI 工程验收会话 `/root`，未参与本计划起草或实现。
- 评审时间 `2026-12-29T04:29:27+09:00`（Mac 本机时间）。
- 草案 `Ordinary-audit-subtotal-aggregation-decision.draft.json`，字节 SHA-256 `16cd9ff7caba1f62e85b4cde945d9bf43b9eaf0b00eeea58556a2ddd775256b0`。
- 项目 `plan-digest` `6b24f3ec5b3a5ab85c6a29be82d98d278e7a7771b953fbac908df807c5649acb`。本机既有 `cockpit-guardrail plan-digest` 实际退出 0，二进制 SHA-256 为 `f6e59a90feaf0abdc32d88b9928c5f3058848e2f088a4d186c4a06e082679024`，准确构建提交未确认。
- 正式基准 `2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd`，启用父 `65413883bc599a67ccadcee2f6a09854445c4850`。两者之间只修改了 `tests/ci/guardrail/baseline.json`。

## 范围与依据

- `crates/cockpit-repository/src/audit_query.rs`，基准和父提交 blob 均为 `3a5ddaac03925422dd1883bcd7657cb2888d9809`。第 412–486 行逐条复制模型、角色和阶段键，再为 map entry 复制一次。每加入一个新的配置模型或来源种类就排序。第 773–817 行以已生成的当前页构造游标、总计和小计。借用分组键并在输出时一次定序可局限于这段普通只读聚合。现有授权、准入、规则、记录观察、证据写入及安全边界均在范围外。
- `crates/cockpit-repository/tests/audit_query.rs`，基准和父提交 blob 均为 `14bc91ed323424a826b3338e5cddef31014a0548`。现有 `audit_cursor_binds_source_snapshot_and_page_totals` 和 `combined_filters_cursor_and_page_totals_keep_unknown_coverage_explicit` 已覆盖分页总计、游标和覆盖状态方面的原责任。计划新增重复与不同分组、重复与乱序配置模型及序列化小计断言，保留原断言。

内容复核须维持报告模型、角色、阶段的原分组顺序，配置模型和来源种类的原排序去重、估算来源排除、未指定值与不一致 assurance 的处理、四项计数缺失传播、原溢出与角色/阶段缺失错误及其先后顺序。原审计事件顺序、当前页边界、游标、快照、读取与写入行为、输出字段及序列化契约继续适用。计划已明确性能收益有待测量。

既有 `0396a9a` 的 P1a 计划记录明确允许未参与实现的独立 AI 担任普通工程评审者。本报告记录当前独立工程计划决定，正式流程可引用此真实报告。内容审查、测试、编译、性能测量和完整候选 Gate 均未进行，未生成任何项目正式验收记录。
