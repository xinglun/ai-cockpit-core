---
author: AI Cockpit maintainers
title: "Agent 工作流与评审边界"
description: "未来 AI Cockpit Work Item 继承的仓库本地操作规则。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - agent_workflow_boundaries
---

# Agent 工作流与评审边界

本文是参考源操作规则在本工程中的适用投影，保留治理意图，但使用本
Rust Runtime 与本仓库的 Protocol 词汇。

## 继承的规则

- 从 Runtime 认可的开发基线开始。已配置的跟踪 ref 和纯本地情况见
  [工作项生命周期收尾](work-item-lifecycle-closure.zh-CN.md)。启动只检查本地 Git 事实，不会执行 fetch。
- 按 Contract 选择[仓库工作流](repository-workflow.zh-CN.md)中的普通路径或资源绑定路径。
  两条路径都先完成预检和编辑前 checkpoint，再实施。需要托管评审时，不得用本地合并代替。
  若无法确认交付或清理，保留已验证的 worktree 与其确切身份。历史上绑定外部资源的 PR
  仍需精确的已归档 Contract 和通过校验的 archive manifest，不能视为普通的无 Contract 路径。
  资源绑定路径的收尾顺序如下：
  archive → synchronize the bound target → perform exact provider cleanup under the accepted plan
  → record finalize receipt → finalize-verify → close
  验证前用 `finalize-plan` 记录计划；禁止静默删除 branch。`retain` 必须是明确的人类决定。
- 兼容归档、仅追加恢复及已归档后继的谱系见 [历史 Work Item 恢复](agent-workflow-historical-recovery.zh-CN.md).
- 每个 Work Item 使用一个 Contract，按需使用专用分支/worktree；采用托管评审交付时使用一个 PR 或 MR。
  只有 scope、evidence ownership、repository context 与串行投影均隔离且
  Runtime 判定兼容时，独立 Work Item 才能并行。
- 在 `start` 或 `work-item new` 前，先查看 `status.readiness`。存在未关闭的归档、已有源码修改、
  detached HEAD，或 HEAD 与认可的基线不匹配，都可能阻止创建工作项。基线有歧义或无效时不具备
  启动条件。恢复用 successor 仍是前项的显式续接。
- 使用跟踪基线时，应在任务专用的 linked worktree 中工作，不要在主 worktree 或集成分支上实施。
  普通 close 也遵循同一拓扑要求。纯本地主 worktree 的适用条件见
  [工作项生命周期收尾](work-item-lifecycle-closure.zh-CN.md)。不得虚构远端绑定或更换基线来绕过阻塞。
- `work-item new` 同样是启动边界。它的机器 receipt 和面向人的输出包含 `startAdvisory`：只读盘点残留 Work Item、已获取的非默认远端跟踪分支、worktree 和清理义务；远端分支清单基于本地已获取的 ref，不代表提供方当前完整状态。实现前先查看其中的 `warnings` 与 `nextActions`：无关残留只作提示，可以继续；精确资源冲突必须先解决。每个生命周期命令完成后都要读取返回的下一步（或重新读取 `status`），执行后再进入下一阶段。Work Item 的结果完成与 branch/worktree 清理是两项独立事实；清理失败应记录为待处理，不能静默把已完成结果重新变成未完成。
- 修改前阅读 `.ai/README.md` 与 `.ai/glossary.md`，查询 `inspect`、`status`、
  `doctor`；修改不得超出声明 scope；保留测试和证据；更新 Summary；执行
  Contract 声明的工程检查。
- 如果 `preflight` 返回 `not_ready` 或 `needs_human_confirmation`，必须暂停并
  向人展示 Preflight Review；命令即使以 advisory 模式成功退出，也不代表获得了
  实施授权。
- 如果脚手架的 intent、goal、scope、out-of-scope、acceptance 或 authority 为空，
  Runtime 必须返回 `yellow` 并标记 `reviewState: needs_human_confirmation`，绝不能当作
  ready。`verification_pending` 的 yellow 只允许用于收集 Contract 已声明的证据；
  `needs_human_confirmation` 不得越过 checkpoint。
- 事前 Contract review 会绑定 repository、Work Item、Contract digest 与 snapshot digest。
  任一绑定对象变化后，必须重新 preflight 才能 checkpoint。
- 当 `reviewState` 为 `needs_human_confirmation` 时，preflight 同时返回
  `humanDecisionRequest`（发生了什么、为什么重要、可选决定、推荐项、问题和恢复条件）。
  它是面向人的请求，不是批准；只能由人补充或修订 Contract 后重新 preflight，不能由 Agent
  自行把 request 当作授权。
- 证据规则见 [决定与场景证据](agent-workflow-authorized-verification.zh-CN.md).
- Recovery receipt 是 append-only 链。当 canonical `<id>.recovery.json` 只是较早的 retry 时，CI 会解析有效的 digest-suffixed `<id>.recovery.<digest>.json` successor/supersession receipt，并在每个 parity 投影中绑定选中的路径。候选无效或有歧义时保持 fail-closed；gate 不会把 retry 当作 terminal successor。当 retry 的 predecessor Contract、Summary、Outcome 或 Events digest 在新鲜验证后不再匹配归档记录时，CI 会将其视为已消费的历史证据，并继续检查真正的 finalization decision。绑定仍然匹配且 Summary 明确为 blocked 的 retry 仍是当前 recovery 边界。
- 归档 manifest 仍为 `archived` 的 Work Item，也可以在原始 archive 之后追加一个有效的 `supersede` recovery decision（例如 provider PR base 无法与冻结的 Contract base 对齐）。Runtime 随后可以通过显式 recovery 路径关闭 predecessor，但不得改写 archive manifest 或任何归档 artifact bytes。普通 archived Work Item 如果绑定了 resource context 却没有有效的 provider finalization receipt，Outcome 必须保持 yellow/not-ready；无效 recovery candidate 绝不能绕过这个 finalization gate。
- 单独交付面向人的 Outcome，并以 `Outcome: 🟢`、`Outcome: 🟡` 或
  `Outcome: 🔴` 开头，包含 unknown、evidence、人工决定和下一步。Outcome
  缺失、仅折叠显示、过期、矛盾或格式错误时必须 fail closed，不得授权继续。
  顶层 `finish`、`archive`、`close` 保持 stdout JSON 稳定，并默认在 stderr
  交付该 handoff；`--json` 是机器专用形式。被阻止的 `finish` 输出已持久化的
  红/黄 Outcome 后仍返回原有 nonzero 失败。CLI 无法强制宿主展开对话面板，
  因此宿主必须展示 stderr 或重放 `work-item outcome`。
- Rust 的绿色终态对应参考源的 `status=completed` 加
  `humanStatusColor=green`，并且还要求 `state=Verified`、`decisionState=green`、
  当前 Contract/Summary/evidence 绑定和直接面向人的交付。交接内容要说明问题数、
  阻断问题或停止原因、已解决问题、风险、verification、影响和下一步；事实必须有
  evidence，未经证明的收益必须标记为 inference。
- 发现属于当前 Work Item 的问题时，先修复并 amend/revalidate 当前 Contract。
  只有 scope、authority 或 base 真正不同、变更独立、无法安全在当前范围修复、
  失败交付必须重新交付，或人明确指示时，才创建 successor。
- 安装和升级验收使用不可变的公开 Release tag 与下载 binary。合并后，closure
  必须核验归档证据、decision、合并 PR head、Work Item 所绑定的目标基线已同步、
  worktree 干净，以及精确的分支删除。
  归档证据应依据不可变的 archive manifest 校验；不能仅因合并改变当前
  repository snapshot 就把它重新判定为 stale。任一步失败都保持可恢复的未闭合状态。

## 本工程的适配

参考源包含 `make ai-*` 命令和 `contractVersion: 2` 模板 Protocol；它们不是
本工程的命令或 schema 要求。本 Rust 工程使用已安装共享 Runtime 与显式流程：

```text
start → preflight → checkpoint → verify → finish → archive → close
```

每个 repository-bound 命令都带 `--repo`。Runtime 没有全局 current repository、
Work Item 或 project profile。Contract 条件保留其原始语言，只有面向人的表现层
负责本地化。

Hosted quality 边界是动态且会收敛的。同一 Pull Request 的运行共享并发组，过时运行会被取消；
`main` 与 release truth 不受这条 PR 策略取消。第一个 route-planning job 根据变更路径、stage
和 risk 选择 `light`、`standard` 或 `strict`。仅改文档的 `light` route 跳过 Windows workspace job，所选 profile 的必需检查照常运行。任何 repository gate 启动前，route 都会
拒绝格式错误或过期的 active Summary、非法 checkpoint 数量，或没有绿色 preflight 的
`finish_ready` 状态。失败只产生一个稳定根因代码和 remediation，fixture 预期的负向输出不会
被误认为多个独立失败。对象工程通过自己的 Repository Context 获得同一边界；不同工程之间
不共享 Work Item、Evidence 或失败状态。

实现前的 Contract review 还会检查已声明的 intent、scenario 结构、acceptance
声明和并行 boundary。格式错误的 scenario 列表、重复 scenario、空的 acceptance
声明或无效 slot boundary 都是 review finding，Agent 不能靠推断替人修复。是否
要求 scenario coverage 由风险策略决定；在 human-owned 声明和新鲜 evidence
到位前，Runtime 保持 yellow/red。

Agent Risk 与 checkpoint 控制由同一个 Rust lifecycle validator 执行。typed 的
required verification 声明会在 preflight、verify、finish、archive、close 共同消费；
缺失、重复、失败或已失效的 gate 不会因为展示字段而变成许可。typed
`checkpointPolicy` 只选择 Verification 强度（`light`、`standard`、`strict` 或
`release`）及 required stages/checks，不代表 Evidence Assurance。
`work-item revalidate-amendment --repo <repo> --id <id> --reason <text>` 会追加
Contract amendment evidence，不替换 `before_edit`；verification 开始后会使旧
required checks 失效，并要求新的 preflight 与 verification。Runtime 会将 resume
history 与 checkpoint 时间绑定，旧 predecessor evidence 不能授权当前 Work Item。
对于 typed checkpoint evidence 引入前创建的 repository，amendment 可以依据已保存的旧 checkpoint
身份字段确定性升级出 typed `before_edit` entry；这不会推断 intent、authority 或 verification。

Checkpoint 快照具有明确的时间语义。有效的 `before_edit` 或 amendment 记录
的是授权边界当时的仓库状态；完成授权编辑并重新 preflight 后，它可以早于当前
快照。只有 `before_finish` 是终态证据：必须匹配当前 Contract、仓库身份和快照；
过期、跨仓库、格式错误、重复或符号链接证据都必须 fail closed。

最终收尾同样受快照约束：完成最后一次 verification 后，必须先执行 `finish` 和
`archive`，再提交 Runtime 生成的 finish/outcome/archive 记录。即使提交只包含
`.ai/` 文件，commit 也会改变 snapshot identity；在 verification 与 archive 之间提交
会使 receipt 变 stale，必须从当前 Work Item 重新验证，不能绕过门禁。只有 archive
成功后才提交归档记录，然后执行 provider finalization 和 hosted checks。

### Contract 修订与环境漂移

Active Contract 是实施计划，现实变化时可以用 `work-item amend --request` 记录调整，并提供唯一
`changeId`、当前 `expectedContractDigest` 和明确理由。Runtime 会验证完整的新 Contract；旧 digest
会冲突，不会静默 rebase。identity、生命周期、Runtime 观察事实和 evidence 受保护；authority 或
gate 等敏感修改仍须经过现有 policy。相同 request 重试返回同一追加式 receipt。`work-item amendments`
只读查询历史；接受修订后须重新 preflight 并验证受影响的检查。

环境漂移必须来自 Runtime 实际观察的执行事实，不接受调用方自报 digest。CLI
`check-environment-drift` 和 MCP `work_item_environment_drift` 的 `action=check` 是只读查询。
受影响动作开始前，应显式运行 `record-environment-drift` 或 MCP `action=record`，将追加式事件写入共享
repository state 后刷新 admission。request-scoped observation ledger 不是跨进程事件总线；每个消费动作
前都重新评估依赖，过期 generation fail-closed。无关动作只有各自重新准入后才能继续。恢复时追加
resolution，并保留原事件。

准入前必须检查明确声明的 amendment/drift capability。能读取 Contract 或 manifest 不代表支持该能力。缺少能力时不得模拟约束；只有 Runtime 允许时才能走串行路径。

## 资源收尾边界

[Work Item 收尾指南](work-item-lifecycle-closure.zh-CN.md#外部资源绑定流程)

### 会话重启后继续托管收尾

[Work Item 收尾指南](work-item-lifecycle-closure.zh-CN.md#会话重启后继续托管收尾)

## Pending parity 登记

本节见 [Pending parity 登记](agent-workflow-parity.zh-CN.md#pending-parity-登记).

## 干净源码发布

[发布与分发](../release/distribution.zh-CN.md#干净源码发布)

## Work Item 受管发布的标签顺序

[Work Item 收尾指南](work-item-lifecycle-closure.zh-CN.md#work-item-受管发布的标签顺序)

## Agent provider 表面

本节见 [Agent provider 表面](agent-workflow-provider-operations.zh-CN.md#agent-provider-表面).

## 跨 checkout 的 closeout recovery

本节见 [跨 checkout 的 closeout recovery](agent-workflow-provider-operations.zh-CN.md#跨-checkout-的-closeout-recovery).

## 登记完整旧 v1 来源

本节见 [登记完整旧 v1 来源](agent-workflow-parity.zh-CN.md#登记完整旧-v1-来源).

## 安全边界

规则保持语言中立并属于仓库本地。不得写入 secret 或机器凭据，不得修改用户全局
Agent/MCP 配置，也不得把 managed Agent prompt 当作治理 authority。不得把 V1
Runtime 代码、schema、installer 或模板实现复制进本仓库。
除非人明确要求，不得回退用户变更。默认指令读取集是 `.ai/README.md`、
`.ai/glossary.md`、`AGENTS.md` 与当前机器可读治理记录；`docs/archive/**` 和参考资料
属于历史/说明内容，只有人或 Contract 明确纳入时才具有当前指导作用。status、receipt、
archive 等生成文件必须由 Runtime 生成，不得手工编辑。
参考源的 hosted-verification snapshot 例外在本 Rust 工程没有对应命令；不得把未发布的
本地 snapshot 推送出去替代经过评审的 branch/PR 流程。

## 显式生命周期布局证据

[Work Item 收尾指南](work-item-lifecycle-closure.zh-CN.md#显式生命周期布局证据)

## 限定任务授权

本节见 [限定任务授权](agent-workflow-authorized-verification.zh-CN.md#限定任务授权).

## 受管的廉价前检入口

本节见 [受管的廉价前检入口](agent-workflow-authorized-verification.zh-CN.md#受管的廉价前检入口).

### 显式用量来源与覆盖

本节见 [显式用量来源与覆盖](agent-workflow-authorized-verification.zh-CN.md#显式用量来源与覆盖).

## 旧 PR／MR 被替代后的收尾

本节见 [旧 PR／MR 被替代后的收尾](agent-workflow-provider-operations.zh-CN.md#旧-prmr-被替代后的收尾).
