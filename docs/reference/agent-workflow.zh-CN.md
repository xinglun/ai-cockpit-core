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

新的 Work Item 必须在 `close` 前完成 provider 侧 branch 与 worktree 清理；
`retained`、`blocked` 或 `unknown` 的 finalization 结果都不是终态成功。明确关闭但
未合并的失败交付只有在 failure code 为 `unmerged_pull_request`、branch 与 worktree
已删除且没有声称 merge commit 时才能使用 `abandoned`；它仍是失败终态记录，不是
已合并成功。Runtime 在 legacy library entry point 和 Runtime-bound CLI 路径都会拒绝
不满足这些条件的顺序。对于
旧 Runtime 已经写入的不可变历史记录，`work-item finalize` 可以在 close 后追加一条
绑定 identity 的 deleted transition。这只是一条有界 reconciliation：必须绑定已关闭
root 的 digest，保留原始 close 字节，并证明 PR 已合并、branch 已删除、worktree 已
移除。它不能授权新的 Work Item，也不会削弱正常的“清理后 close”规则。
在资源收尾完成并通过 `finalize-verify` 之前不得 `close`。

资源收尾 evidence 使用 append-only 链。canonical `<id>.finalize.json` 是不可变链根；后续 provider 观察写入 `<id>.finalize.<digest>.json`，并绑定 predecessor digest 与 sequence。归档 Contract 会冻结其 `baseRevision`；provider PR receipt 保留 `pullRequest.baseRevision` 作为实际比较基线，没有 `contractBaseRevision` 的旧 receipt 仍必须等于 Contract base，新的 receipt 可以携带 `contractBaseRevision` 并将其绑定到该不可变值。归档前 rebase 必须刷新 active Contract 绑定并重新评审；归档后禁止 rebase，只能 fail closed 并走 recovery，不得改写任一记录。`finalize-verify` 和 `close` 要求唯一线性 head；stale predecessor、fork、malformed record、symlink、缺失或错误的 Contract-base binding 和 identity drift 都会 fail closed。pre-merge blocked 链根通过连续的 merge observation（`retained`）与 cleanup（`deleted`）transition 推进。如果提交 canonical 治理 receipt 导致 PR head 前移，只有第一次 unmerged-to-merged observation 可以声明 `governanceAppendRevision`：PR、branch 与 worktree 的 head 必须同步变化，Git 必须证明旧 head 是新 head 的祖先。该追加区间可以新增同一 Work Item 的普通 finalization receipt，以及完整的 Runtime 生成 post-finalize evidence bundle；后者仅允许精确路径 `.ai/evidence/<id>/quality-route-post-finalize.json` 与 `.ai/evidence/<id>/repository-gates-post-finalize.json`。每个被接受的路径都必须是 Git `A`-only 变更，tree entry 必须是 `100644` regular blob。两个 evidence 文件必须符合固定 schema，并绑定归档 Contract、PR base、有界 head、route receipt digest、manifest digest、selected profile 和全部通过的 required gates。它们只是绑定后的观察结果，本身不授予 authority；该区间仍必须包含 finalization receipt 新增。缺少任一 bundle 文件、其他 Work Item 或文件名、malformed/duplicate-key JSON、绑定不一致、删除、修改、重命名、symlink、无关变更、非 merge 或后续 head 漂移都会被拒绝。归档 bytes 绝不重写；cleanup 必须保持已接受的 head。

### 会话重启后继续托管收尾

如果工作项已验证、已完成，并明确绑定了托管资源，在走团队正常的 PR/MR 合入流程前，从原工作树登记已评审的提交：

```text
ai-cockpit work-item hosted-handoff-register --repo <original-worktree> --id <work-item>
```

MCP 使用 `work_item_hosted_handoff_register`，传入同一工作项。Runtime 核对仍打开的评审是否匹配已验证的源码和配置的目标。登记只保存本地私有线索，不是合入回执，也不授予合入权限。下次按正常准备流程启动工作项时，即使原工作项还未归档，也可补查它。只有平台确认该评审已合入、Git 也确认落点已到达跟踪的目标分支，才提示继续走原有归档门禁。最新一次平台探测不可用时，保留同一绑定下已确认的落点，并重新核对准确的 Git 跟踪引用。探测结果由 `latestProbe` 单独表示。目标未同步或被改写时仍待确认，遭拒绝的平台响应不能证明已合入。补查不执行合入、关闭或删除；公开源码交付也不会关闭私有工作项。

## Pending parity 登记

本节见 [Pending parity 登记](agent-workflow-parity.zh-CN.md#pending-parity-登记).

## 干净源码发布

本节见 [干净源码发布](agent-workflow-publication.zh-CN.md#干净源码发布).

## Work Item 受管发布的标签顺序

本节见 [Work Item 受管发布的标签顺序](agent-workflow-publication.zh-CN.md#work-item-受管发布的标签顺序).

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

Schema-v3 资源收尾使用 `postMergeSync.lifecycleLayout`（`separate` 或 `combined`）和 `postMergeSync.documentation`（`projected` 或 `absent`）；schema-v1/v2 保持原规则。`combined` 绑定真实 parent→commit 的 finish/archive 组合，不补造中间提交。Runtime 联合校验规范 Summary、Outcome、report、events、archive manifest 和 verification 绑定。冻结 report 可保留历史 active 路径。原 verification 和失败 attempt 保留原字节及 Runtime 身份；新增 attempt 必须绑定实际执行。

原始 PR 身份不可变；sync PR 绑定实际 base、head、merge，base 必须包含 source merge。Runtime 证明无冲突的 Git 合并结果，拒绝冲突和私加合并内容，不假定 merge tree 等于 sync head tree。同步分支仅允许本 WI 的生命周期记录及所需文档变化。

`absent` 是显式证据而非文档豁免：source head、生命周期 parent、archive、sync base/head 和 merge 均不得存在该 WI 页面、parity 行或文档 active 引用，且 Contract 必须允许缺席。历史 evidence/report 引用仍合法。provider 身份、新鲜度、消歧、同一 Git common directory 中保留的 control checkout、Retained → Deleted、finalize-verify 和独立真人 close 决定仍为硬门槛。


## 限定任务授权

本节见 [限定任务授权](agent-workflow-authorized-verification.zh-CN.md#限定任务授权).

## 受管的廉价前检入口

本节见 [受管的廉价前检入口](agent-workflow-authorized-verification.zh-CN.md#受管的廉价前检入口).

### 显式用量来源与覆盖

本节见 [显式用量来源与覆盖](agent-workflow-authorized-verification.zh-CN.md#显式用量来源与覆盖).

## 旧 PR／MR 被替代后的收尾

本节见 [旧 PR／MR 被替代后的收尾](agent-workflow-provider-operations.zh-CN.md#旧-prmr-被替代后的收尾).
