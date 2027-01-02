---
author: Ray
title: "面向人的 Outcome"
description: "Work Item Outcome 的面向人交接结果。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - human_outcome_handoff
---

# 面向人的 Outcome

`ai-cockpit work-item outcome --repo <repository> --id <work-item>` 默认输出
面向人的四段式摘要。使用 `--view full` 查看完整审计交接；机器需要稳定的
`OutcomeV2` 对象时使用 `--json`。摘要和完整视图只是展示投影，不改变已保存
的 Outcome 或其治理含义。

面向人的摘要和完整文本首行依次显示 `Outcome:`、状态标记、本地化标题和 Work Item ID。此文本格式不适用于 JSON。例如绿色的已验证结果以
`Outcome: 🟢 已声明的验证通过 — WI-990003-example` 开头，而不是笼统的成功。CLI stdout 与 MCP 的
`content[0].text` 都直接返回 handoff，Agent 或 UI 不得把它隐藏在折叠日志中。
`work_item_status` 是独立的只读状态投影。
归档后其生命周期阶段为 `archived`；只有 repository 绑定且已确认的 close decision
通过校验后才会变为 `closed`。缺失或无效的 decision 不能把归档提升为 `closed`。

顶层 `finish`、`archive`、`close` 保持现有 stdout 生命周期 JSON，并默认在 stderr
渲染这份相同的已校验报告。其显式 `--json` 模式为机器调用者抑制 stderr 报告。
`finish` 被阻止时，会先渲染已持久化的红色或黄色 Outcome，再返回原有 nonzero 错误；
额外 handoff 绝不会放宽门禁。CLI 无法强制宿主应用打开或展开对话 UI；宿主必须展示
返回的正文或 stderr，人工也可以用 `ai-cockpit work-item outcome --repo <repository> --id <work-item>`
确定性重放持久交接。

## 按指定时区显示生命周期时间

只读查询 Outcome 时，可在上方 CLI 命令中加上
`--display-timezone Asia/Tokyo`，或向 MCP `work_item_outcome` 传入
`displayTimezone: "Asia/Tokyo"`。IANA 时区只影响人工交接的显示。
记录的 UTC 事实保持不变，缺失的状态转换和无法确认的耗时仍为未知。

CLI 同时指定 `--json` 和时区时，在 Outcome 字段旁读取 `humanHandoff`
和 `displayTimezone`。MCP 的 `structuredContent` 中，用 `humanHandoff`
查看展示内容，用 `outcome` 查看事实。使用 `--delivery` 或
`delivery: true` 交付不可变归档时，省略时区。

## 归档交付边界

`archive` 和受支持的历史归档入口始终准备完整的人类 Outcome。普通输出在 stderr
写入正文，并在 stdout 的版本化 `outcomeDelivery` 中返回相同正文。`--json` 保持
stdout 为合法 JSON，并抑制单独的 stderr handoff；它不会删除 `outcomeDelivery`
中的正文、摘要哈希或有序分段。MCP `work_item_outcome` 使用 `delivery: true` 时也
强制完整视图，并在 `humanHandoff` 与 `content[0].text` 中返回正文。

正文已准备、工具已返回、宿主已接受和宿主已展示是不同事实。当前 CLI/MCP 边界没有
通用的 Codex 或 Claude 展示确认接口，因此除非宿主明确提供确认，宿主确认状态为
`unknown`。适配层必须按分段发送独立 assistant 消息，保留 delivery id 与正文摘要哈希，
中断后只续投或重试同一正文。补投不会重新执行验证或归档；宿主不支持幂等时必须报告
重复消息风险，不能声称严格只投一次，也不能声称人已阅读或批准。
CLI 和 MCP 默认返回完整交接正文。没有配置宿主适配器时标记
`hostDeliveryMode: "full_handoff_only"`，宿主是否接受、是否展示仍未知。
通过 `AI_COCKPIT_OUTCOME_HOST_PROGRAM` 配置可执行适配器后，只有在已验证的归档来源和精确绑定的投递进度允许时，
同一个应用服务才会发送分段（`external_command`）。投递来源未验证的历史归档若没有绑定的投递记录，则只在本地返回。
适配器必须为每条已接受的消息返回回执；配置本身不证明宿主已接受或已展示。本项目不内置 Codex 或 Claude 的发送接口。
续投不接受单独的数字偏移量，必须使用与同一 delivery、WI、归档、语言和分段摘要绑定的连续进度记录；
未确认的返回不能推进该边界。

需要明确对话交接的适配层还会在结构化归档结果中得到 `assistantMessageEvents`。
每个事件的 `event` 都是 `"assistant_message"`，并携带一个逐字的 `segment`；列表保持顺序，
其数量、身份和正文摘要哈希与 `outcomeDelivery.segments` 完全一致。对话层可以把每个分段直接作为
独立 assistant 消息输出，不必重新读取仓库或概括正文。这些事件只证明已准备的交接载荷，不能把
`full_handoff_only` 或 `unknown` 提升为宿主已展示确认。

### 在当前对话中回复

新的 CLI 归档完成且有经过验证的冻结 Outcome 时，可能返回
`conversationHandoff.action: present_outcome_summary_now`。用同一响应里的摘要及其指向
的冻结事实。如果响应没有摘要，最多按提示读取一次；无法绑定原归档时，只能说明当前
状态，不能代替原归档。优先用用户指定的语言，否则用当前对话的语言，保留原始信号和
证据引用。有 `probeReply` 时，报告已观察、已更新和剩余的记录数，并列出更新项、剩余项
和对应证据。剩余列表为空不代表没有问题。这是给 Agent 的回复指引，不是 Runtime 已
发送或宿主已展示的证明。

## Successor 交付连续性

当 Runtime 验证 predecessor/successor recovery chain 与前任 archive 后，活动 successor handoff
可以附带独立版本化、只读的连续性投影。它说明本地 archive 是否保留、外部验证是否待完成、当前
successor 生命周期，以及仅在 Runtime 当前准入时显示的下一动作。lineage 缺失或无效时显示为
unknown，不得推断为已交付或已完成。此投影不会改写前任 Contract、Summary、Outcome、Events、报告
或 archive manifest；`OutcomeDelivery.deliveryState` 仍表示 handoff 传输状态。

默认摘要包含四个部分：

1. 结果：当前验证、生命周期、人工决定和治理信号
2. 关键变化：有证据支持的已完成事项
3. 剩余不确定性：阻断项、风险、限制、未知项和未声明的收益
4. 人的下一步：需要作出的决定及原因；无需新决定时明确说明

完整视图保留审计顺序：结果及分别列出的验证、生命周期、人工决定和治理信号、已完成内容、发现的问题、触发的停止、已解决的问题、
避免的风险、剩余风险、未知项、人工决定、验证与证据、影响、下一步。

发布 Work Item 只有在 Summary 提供明确且绑定证据的 `release` 投影时，两个视图才会展示版本、发布链接、安装验收、升级验收、清理状态和证据引用。
普通 Work Item 不会得到发布章节；没有绑定证据的发布形状 Summary 会保持未知，不会变成发布声明。

摘要会省略不含判断相关事实的空章节；阻断项、待人工决定、无效或过期证据、历史分类和未知项不会因长度被省略。
其他列表不会静默截断，需要完整列表时使用完整视图。摘要中的声明仍是受证据约束的数据，原始证据文本不会被解释为指令或授权来源。

## 发布说明：面向阅读的 Outcome 摘要

当前展示版本将默认的人工 `work-item outcome` 视图从完整审计报告改为上述四段式摘要，减少普通任务阅读空栏目，同时保留验证、生命周期、决定、阻断项、不确定性和证据引用。
完整报告通过 `--view full` 保留；MCP `work_item_outcome` 接受 `view: "summary"`（默认）或 `view: "full"`，归档交付使用 `delivery: true`。
机器 JSON 的既有字段、验证规则、退出码、授权语义和持久化证据保持兼容；新增的原因和 finalization 字段是可选的，旧记录可以缺少。顶层 `finish`、`archive`、`close` 为保留生命周期错误和审计上下文，继续在 stderr 输出完整 handoff；`--json` 仍会抑制该单独人工通道，但归档 JSON 保留完整的 `outcomeDelivery` 正文。

状态标记是决策信号，不是发布授权：

- `🟢` 已有验证证据；继续前先审阅证据。
- `🟡` 部分完成、未就绪或未知；需要修复或调查。
- `🔴` 必需控制失败；先检查展示的具体原因投影，解决实际缺口前必须停止。

空数据不会被当作正面事实。风险发现会在证据不足时显示为 `未记录` 或 `未评估`；
只有有明确证据支持的声明，才能说在指定检查范围内未发现风险。其他空章节显示为 `未记录`。
报告不会通过推断补全治理决定；绿色结果也不授权合并、发布、公开或安全性声明。

红色标记本身不是证据诊断。Runtime 从既有的 failed gate、unknowns、治理控制
发现、范围/授权规则和证据状态派生稳定原因键，区分验证失败、证据无效或过期、
验收证据缺失、意图未对齐、范围或授权缺口以及无法确定的原因。摘要和完整报告
共用这套投影；CLI/MCP 的人工交接在 `en`、`zh`、`ja` 中保持相同语义。

报告刻意分开四个维度：

- 验证状态描述 `OutcomeState`，例如“已声明的验证通过”。
- 生命周期状态描述当前的实施中、检查点、可 finish、归档或关闭投影。
- 人工决定显示“未记录”“已记录：<决定>”或“未知”，不会从验证状态推断。
- 治理信号是绿/黄/红信号，并明确不是人工批准。

有效的结构化人工决定还显示执行人、授权来源、证据和策略引用及保证级别。
记录未提供保证级别时显示“未知”；展示层不会把授权来源或证据升级成更高保证级别。

测试弱化输出限定在检查范围内。未触发弱化规则只表示所引用检查范围内未记录触发，
不证明测试未被弱化。

绿色标记只表示 Runtime 已验证一份完整、未过期且绑定当前 Work Item 与 repository 的
`evidenceSchemaVersion=2` 验证证据。证据缺失或快照过期显示为黄色；证据被篡改、
格式错误、身份不匹配或摘要不一致显示为红色。`finish`、`archive`、`close` 在
相同校验失败时会 fail closed，不会因为证据文件存在就宣称成功。旧版证据不会被
自动改写为绿色，必须重新验证生成新版证据。当前 CLI 会把执行
`verify`/`finish`/`archive`/`close` 的 Runtime `runtimeVersion` 和
`runtimeDigest` 绑定到证据；即使另一个 Runtime 生成的证据格式正确，也会被拒绝。
v2 envelope 和被保存的 receipt 会拒绝未知字段，并要求嵌套的 Work Item、repository 和
Runtime identity。`digest_only` 保留模式没有可供校验的 captured receipt。可读取的
pre-v2 记录（以缺少 `evidenceSchemaVersion` 识别）会投影为黄色
`legacy_evidence_historical`：它只是历史输入，不是当前失败，也不是新的绿色结果。
v2 记录若缺少 identity 仍然显示红色。

由旧 Runtime 生成的归档 v2 evidence 会显示黄色历史标记和
`historical_evidence_not_revalidated`。handoff 不得附加
`verification_or_human_input` 或“缺少 evidence”的恢复 gate；这些 bytes 是有效的历史上下文，
不是当前验证失败。只有需要当前结果时才重新执行 verification。
机器投影使用 `historicalStatus: "runtime_historical"`；该状态在人类 handoff 中也必须隐藏“缺少 evidence”和恢复提示。

v2 envelope 的 `createdAt` 和 retention 的 `createdAt` 必须是 RFC3339 时间戳；可选的
`expiresAt` 接受 RFC3339 或保留兼容性的 epoch seconds。格式错误或语义无效的时间戳视为证据损坏，Outcome 显示红色，
`finish`、`archive`、`close` 会停止。该检查同时保护当前证据和 retention 元数据，
但不会改写历史 bytes。

验收标准、intent、scope 等字段是 Work Item owner 写入的治理原文，报告保留原文并
标注“验收标准（Contract 原文）”，不会擅自翻译或改变 Contract bytes。只有 Runtime
生成的固定标题、摘要、状态、未知项和恢复提示会按对话语言显示。

当 predecessor 有明确的 `supersede` recovery decision 时，Outcome 会包含
`historicalStatus: "superseded"` 并显示黄色历史标记。这表示原始 evidence
被保留，未作为当前结果重新验证；它不是红色失败，也不是绿色授权。

对于绑定 resource context 的普通 archived Work Item，finalization 会依据
Runtime 的 receipt 校验器和资源观察进行投影。receipt 缺失、记录损坏、身份不匹配、
清理待完成、资源按计划保留和删除已验证都有不同状态与动作。事实缺失或无效时
只要求检查或重新观察，绝不会建议重复删除；保留状态不会变成删除建议；删除已
验证也只留下 Runtime 的 close 决定。人工文案不是授权来源。archived Work Item
仍须等 Runtime 接受 finalization 且显式 close decision 有效后才是终态。

Outcome 组装在一个请求级观察边界内获取 repository snapshot 及相关生命周期、
决定、证据和 finalization 记录。组装期间发现确定性变化时最多重试一次；持续变化
会明确返回 unknown/失败。纯渲染函数不执行 I/O，也不会把旧上下文延长到执行或持久化阶段。

`ai-cockpit diagnose` 报告 Runtime 内部主路径的 identity、Git/snapshot、read/hash、
parse、governance 和 projection/serialization 阶段，并报告实际范围内的读取/哈希
字节数及 Git 调用次数。不支持的子进程计数会标记为 unavailable 而不是零；基准工具
自身的开销与 Runtime 测量分开。

CLI 适配器应将当前对话语言通过 `--language en|zh|ja` 显式传入；直接调用
才回退到 `AI_COCKPIT_LANGUAGE`，再回退到进程 locale。Agent 对话不能从 Contract
原文语言推断，也不能猜测宿主 locale。JSON 字段名和枚举值在不同语言之间保持稳定。

## MCP 面向人的 handoff

Agent 需要向人展示结果时，必须使用明确 `workItemId` 调用 repository-bound
`work_item_outcome`。其文本 content 与 CLI 使用相同的本地化 handoff，而不是原始 JSON dump。
`structuredContent.outcome` 仍是稳定的 OutcomeV2 对象；`humanHandoff` 只是 presentation projection，
不能授权 merge、release 或人工决定。`work_item_get` 仍是面向机器的记录查询。适配器必须将当前对话的
`language` 设置为 `en`、`zh` 或 `ja`，Runtime 标签跟随该选择；缺少该字段时的 locale 回退仅适用于直接调用，
不能证明对话语言。Contract 原文保持不变。
归档的 WI 应传 `delivery: true`，不得再由 Agent 压缩已生成的完整正文。

## Task Outcome 报告与事件

新生成的 OutcomeV2 还包含严格的 `taskOutcomeReport`。各 section 都绑定 evidence，
可以为空；空 section 不是成功声明。没有 repository-local evidence 引用的 claim 必须
带 `inference: true`。当必需控制为 yellow 或 red 时，报告包含 `failedGate` 和
`recoveryCondition`。

当 `finish` 被阻止时，active Work Item 会保留 checkpointed 生命周期状态，并写入
一个 active 的 `state: "blocked"` Outcome 投影。该投影绑定当前 repository 与 Work Item，
使用 `decisionState: "red"`，并明确失败 gate 与确定性的恢复条件。之后的有效重试只追加
完成事件，不改写之前的 blocked 事件。格式错误、外部身份、符号链接或未知类型的事件都会
fail closed。

当 retry 紧跟失败的 `finish` 投影时，Runtime 通过绑定 identity 的 recovery receipt 将 active
Summary 恢复到 `checkpointed`。它不会把 blocked Outcome 变成绿色；在 archive 或 close 之前，
必须重新执行 `verify` 与 `finish` 生成新的当前 Outcome。

普通完工发布中断不同于完工投影失败。以原生状态为准：发布待定时，仅在当前仍获准
执行的情况下恢复同一次 `finish`，否则保留证据并停止。当 Runtime 确认
`ordinary_finish_invalidated` 后，保留原 Work Item 和原始证据，使用新 ID 按正常流程
开工。不要重试旧 ID、沿用原授权，也不要把结果未知的外部操作视为可安全重做。
发布未经确认，不等于已经完工。

`finish` 会在 active outcome 旁写入 `<id>.events.jsonl`。事件流追加写入，并拒绝
malformed、foreign、疑似 secret 或关系无效的事件。归档时，Runtime 会在绑定 archive
manifest 前，将生成的报告引用和 `changedPaths` 从 `.ai/work-items/active/` 投影到对应的
`.ai/work-items/archive/` 路径；`eventsDigest` 与报告摘要覆盖投影后的归档 bytes。
`close` 校验投影后的事件流，并在 close receipt 中记录 `finalReport` 与
`finalReportDigest`。已有历史 archive bytes 永远不会被重写或回填；只有新创建的归档执行
active 到 archive 的投影。

### 投影版本与冻结历史

重建 Task Outcome 时使用 Contract、finish Summary、验证回执和冻结的 usage 快照作为事实来源。
v1 JSON 报告按规范化后的完整字节严格比较；Markdown 是面向人的呈现，不是第二份事实来源。
Runtime 会在写报告文件前将类型化投影策略写入 Summary。策略绑定 repository、Work Item、
Contract、源码快照、生成 Runtime 身份、JSON 格式与 schema，以及 Markdown renderer 和版本。
finish 在报告之外记录策略摘要及 JSON/Markdown 的精确摘要；完成事件重复该绑定。报告本身不包含自己的绑定。

新报告自动使用当前支持的 renderer；调用方不选择 renderer，也不填写摘要。重放时只根据已校验的前任策略
选择一种 renderer。当前策略缺失、被修改、降级或使用未知版本都会被拒绝，并指出材料类型与版本、
expected/actual SHA-256，以及可安全提供的 JSON pointer 或 Markdown 行号。恢复建议是保留原始字节，
并使用带显式兼容适配器的 Runtime。

没有投影策略的报告只能通过有限历史路径读取：原始 Git revision 或既有的显式 historical-evidence 回执
必须绑定原始报告字节。Runtime 保留这些字节，不重新渲染，也不回填策略。此兼容路径依赖仓库已有的
Git/receipt 信任根；不会声称在整段历史被重写后仍能独立认证作者，也不会仅凭旧 Runtime 标签认证其二进制。

兼容方向是单向且明确的：新 Runtime 只读取明确支持的旧格式。旧 Runtime 遇到 `projectionBinding` 等未知字段时，
可能拒绝读取新事件流或归档。不得删除字段或降低版本标记来伪装兼容；这会改变证据内容，而不是完成迁移。
应保留原始字节，说明 unsupported 的格式及具体原因，并改用支持该格式的 Runtime。替换共享 Runtime 仍需单独授权。

源码未变的验证刷新保留 finish 报告原字节。源码变更后的重试走原生 retry/re-finish 生命周期，并保留前任证据。
归档保留冻结的 JSON 与 Markdown；close 单独记录新的 `finalReport` cutoff 和摘要，不替换 finish 产物。
无法确认 token usage 时继续明确显示 unknown。正常版本演进自动完成；只有确实不支持的兼容情况才要求人采取明确的恢复步骤。
