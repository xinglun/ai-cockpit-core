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

- 从仓库发现的远端 default branch 最新提交开始工作，并在 Work Item
  Contract 中记录 remote、default branch 和 base revision。
- 交付顺序取决于 Contract，而不是所有 Work Item 共用一条顺序。没有外部资源时：
  远端 default base 最新提交 → 专用 branch/worktree → 实现 → preflight → checkpoint
  → verify → finish → archive → close → synchronize default branch → remove the exact
  branch/worktree。删除后运行
  `ai-cockpit work-item ordinary-cleanup --repo <repository> --id <work-item>`
  记录清理结果，然后才能声明 `ready_on_base`。有外部资源时按下列顺序：远端 default base 最新提交 → 专用
  branch/worktree → 实现 → finalize-plan → preflight → checkpoint → verify → finish
  → reviewed PR → merge → Contract 声明的 hosted、candidate、release 或 public-artifact
  evidence → archive → synchronize default branch → perform exact provider cleanup under the accepted plan
  → record finalize receipt → finalize-verify → close → clean closure/control context。
  operator 在 merge 和必要验收后执行精确 cleanup；`finalize` 只记录绑定身份的实际结果，Runtime 不删除
  branch/worktree；`finalize-verify` 在 close 前校验 receipt，`close` 只记录终态决定。close 后的 cleanup
  仅指 closure/control context。不得在 PR review 前把
  feature branch 合并到本地 `main`，不得在 merge 前删除 branch，也不得让 provider 自动删除
  branch 以绕过 finalization。远端步骤失败时必须保留 retry checkout 与 identity；只有在适用的
  reviewed merge、default branch 同步和精确清理完成后才是 `ready_on_base`，detached worktree
  不算 ready。历史上有外部资源的 PR 只能通过精确 archived Contract 与有效 archive manifest
  走只读归档路线，不能伪装成普通无 Contract 路线。
- 如果 active Work Item 的完整 typed schema-v2 verification evidence 来自旧 Runtime，
  使用显式的 `ai-cockpit archive-historical --repo <repository> --id <work-item>` 兼容命令。
  它只校验旧 receipt 以及 repository、Contract、源码绑定，不重跑源码验证，也不改写 evidence。
  普通 `archive` 仍绑定 current Runtime，之后仍必须完成 finalization 和 close。
- 每个 Work Item 使用一个 Contract、一个专用 branch/worktree 和一个 PR。
  只有 scope、evidence ownership、repository context 与串行投影均隔离且
  Runtime 判定兼容时，独立 Work Item 才能并行。
- 在 `start` 或 `work-item new` 前先读取顶层 `status.readiness` 投影。若 archived
  Work Item 没有有效 close decision、工作区已有非 `.ai` 变更、HEAD 是 detached，或已发现的远端默认 base 与 HEAD 不一致，普通的新 Work Item 会被拒绝。只有 `readyOnBase` 才是正向准备度声明；远端元数据缺失或含糊时为 `unknown`，不能隐式视为 green。Recovery successor 仍然必须是 predecessor 的显式续接。
- 普通 `start` 或 `work-item new` 必须在专用 linked worktree 和非默认分支上执行。仓库 primary worktree 只保留给已同步的 default branch；如果把实现绑定到这里，finalization 无法证明 branch/worktree 已精确移除。Runtime 会在写入 Work Item 前拒绝 primary worktree 和已知 default branch。没有明确远端 default base 的 linked worktree 也会被拒绝；这是 fail-closed 的拓扑检查，不是绕过 provider 的方式。
  普通 Work Item 在 `close` 前也执行同一拓扑边界：如果当前位于 primary worktree 或检测到的 default branch，Runtime 会在写入 close decision 或 cleanup receipt 前拒绝。应返回该 Work Item 的专用 linked worktree；这样不会生成无法清理的绑定，已验证的工作结果也会保留给后续清理。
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
- 人可以且只能通过 repository-local 的 `decisionEvidence` projection 记录这个有界 review。
  严格 receipt 必须绑定 `decisionId`、Work Item、repository、Contract digest、preflight 决定 digest、
  snapshot digest、actor、时间戳和理由。有效 receipt 只允许跨过 checkpoint；它不能证明测试、scenario、
  verification 或 release 已完成。缺失、过期、foreign、格式错误或符号链接 receipt 都必须保持停止。
- review receipt 采用 append-only 方式。Contract 或 repository snapshot 变化后，新的 receipt 写入带 digest 后缀的 decision path；旧 receipt 保留为历史 evidence，绝不覆盖。`work-item recover` 记录独立且严格的 `retry`、`successor` 或 `supersede` decision，并绑定 predecessor 的 Contract/Summary/Outcome/event digest 与当前 Runtime。`supersede` 要求已绑定 successor，并将 predecessor 归档为明确的历史终态，保持原始 bytes 不变；它不会让 verification 自动变绿，也不会重写 predecessor。被替代项既不是当前成功也不是当前失败，后续由 successor 负责。
- Recovery receipt 是 append-only 链。当 canonical `<id>.recovery.json` 只是较早的 retry 时，CI 会解析有效的 digest-suffixed `<id>.recovery.<digest>.json` successor/supersession receipt，并在每个 parity 投影中绑定选中的路径。候选无效或有歧义时保持 fail-closed；gate 不会把 retry 当作 terminal successor。当 retry 的 predecessor Contract、Summary、Outcome 或 Events digest 在新鲜验证后不再匹配归档记录时，CI 会将其视为已消费的历史证据，并继续检查真正的 finalization decision。绑定仍然匹配且 Summary 明确为 blocked 的 retry 仍是当前 recovery 边界。
- 归档 manifest 仍为 `archived` 的 Work Item，也可以在原始 archive 之后追加一个有效的 `supersede` recovery decision（例如 provider PR base 无法与冻结的 Contract base 对齐）。Runtime 随后可以通过显式 recovery 路径关闭 predecessor，但不得改写 archive manifest 或任何归档 artifact bytes。普通 archived Work Item 如果绑定了 resource context 却没有有效的 provider finalization receipt，Outcome 必须保持 yellow/not-ready；无效 recovery candidate 绝不能绕过这个 finalization gate。
- 如果经审查的治理修复合法地修改了已归档 Contract，应使用 `work-item revalidate-archived`，不要编辑历史 evidence，也不要用过期 Contract digest 重用普通 `work-item recover`。该命令以 append-only 方式记录 `contract_amendment_revalidation` successor decision，绑定当前 archive manifest/Contract 与完整历史 verification evidence，并在 predecessor 仍 pending close 时创建 `not_ready` successor。Successor 负责新的 intent、scope、verification、finalization 和 human close；只有其绑定 repository 的终态 evidence 才允许 predecessor 进行历史 close。历史缺失或矛盾时仍 fail closed，任何 predecessor bytes 都不会改写。
- 如果已选定的 recovery 包含多段 successor，应在完整 lineage 可用后只使用一次 `work-item recover-selected-successor-lineage`。这是 append-only 聚合 receipt：每条相邻 edge 和每个 archived 节点都必须绑定准确的 Contract、Summary、Outcome、Events、verification、archive、close、finalization、provider PR 及人工决定 evidence。有效聚合 receipt 只能把其覆盖的节点投影越过 pending close，不会创建新的 successor、晋级不完整历史或替换任何历史 bytes；缺失、stale、foreign、malformed、分叉或歧义成员继续 fail closed。
- 只能在实现后才能执行的高风险必需 scenario，可以在 Contract `scenarioCoverage` 中保持 `unverified`，
  但必须同时提供非空 `expected`（或 `expectedResult`）和具体 `verificationPlan`。这只是实现计划证据，
  不是完成证据；Summary scenario guard 与 `finish` 仍然要求真实执行 evidence。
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
  必须核验归档证据、decision、合并 PR head、同步后的 default branch、干净
  worktree 和精确 branch 删除。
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

## Pending parity 登记

`docs/reference/pending-parity-registry.json` 是严格 typed 的临时桥接，只供已归档的
代码 Work Item 在同一 scope PR 中无法安全加入三语 parity 行时使用。它不是 parity
evidence，也绝不表示“已实现”。每条记录绑定 repository、完整 Work Item ID、GitHub PR、
Contract base、canonical finalization head、准确的 archive/evidence/finalize 路径、三条
准确的“进行中”行与 RFC 3339 创建时间。`headRevision` 必须等于 canonical receipt 的
PR、branch、worktree head；`registryBaseRevision` 单独绑定仅修改 registry 的一个 commit
之直接父提交，避免把已评审 base merge 与 finalization identity 混淆。

门禁始终先执行正常 archive、verification 与 finalization 校验。只有准确的 feature
branch 或 pull-request 条目才能把三条 `missing_parity_entry` 投影为
`pending_parity_registration`。未知/重复字段、foreign identity、不安全路径或 symlink、
缺失/不匹配 record、其他祖先、非 registry 追加、部分 parity 与 malformed JSON 全部
fail closed。在 default branch、合并后或任一 parity 行已存在时，条目成为
`stale_pending_parity_registration`。后续变更必须原子加入全部三语行并删除条目，绝不
改写 predecessor `.ai` records。

修改 parity 的 Work Item 使用另一条自包含路径。如果 Contract scope/acceptance 或 active
Summary changed paths 明确拥有 `docs/reference/reference-parity*` 或 parity registration，
light 治理门禁要求在 verification 前写入三条 lifecycle-bound 行；standard 与 strict 继承
同一静态检查。普通代码 Work Item 分类为 `active_non_parity`，不会被强制扩大到文档 scope。
每行预列未来 archived Contract、verification、canonical finalize 与 close 路径，并使用条件
状态 `进行中 → 验证关闭后已实现`（英文与日文 ledger 使用对应本地化文本）。Git 必须证明该行
commit 严格早于 verification evidence 的加入。缺失、partial、错误状态、foreign path 或仅在
archive 后加入的行全部 fail closed。同一行无需改写 archived evidence，即可在 active、等待
merge/close 与 closed 状态保持真实。该路径不放宽 pending registry 的 default-branch stale 规则。

实际操作至少使用两个 commit：第一个 commit 先写入三语条件 parity 行及其文档登记；只有该
commit 已在 feature branch 可见后，才能执行 verification 并加入 Runtime evidence。不得将登记
与 verification evidence 合并到同一 commit。若顺序错误，应保留不可变交付并创建明确的 recovery
successor，不得改写历史。

Pull-request merge ref 是 default branch 与 feature snapshot 的组合树，不是对 feature
snapshot 的简单重放。如果 default branch 带入较新的权威 lifecycle decision，每条 parity
行都必须在保留合并前 receipt 的同时登记该 decision。即使 push head 已绿色，缺少较新的
close 路径也必须 fail closed。Runtime recovery successor 保留 predecessor bytes，并在提升
交付前验证准确的 base-plus-feature 拓扑。

recovery evidence 不仅在记录时校验，也会在读取时重验。current recovery candidate 在影响
Outcome 投影或 superseded archive 行为之前，Runtime 会重新检查 regular-file 与文件名边界、
repository 和当前 Runtime identity、predecessor Contract/Summary/Outcome/Events digest、
时间戳、decision shape，以及准确的 successor Contract 绑定。malformed、foreign、stale、
tampered 或 ambiguous candidate 会落入稳定的 `recovery_decision_invalid` 边界，且不能移动
active artifacts。历史 archive 的不可变 bytes 与历史投影保持不变；该 current-read 规则不会
追溯改写或重新分类它们。

由新 Runtime 创建的 successor 必须包含 `predecessorWorkItemId`、
`predecessorContractDigest` 和 `recoveryDecisionPath`。对于早于这些字段的历史 successor，
只有在 recovery receipt 精确绑定 predecessor/successor/repository digest，且 successor
具备已验证 archive、严格 verification evidence 和已确认的结构化 close 时才兼容。新的
append-only supersede receipt 会记录 `successorBindingMode: legacy_terminal_evidence`；任意
缺失、foreign、stale、malformed、symlink 或不完整的终态 evidence 仍保持
`recovery_decision_invalid`。这是明确受限的历史兼容投影，不是无条件的 green 结果，也不会
重写 predecessor bytes。

`retry` 是显式的生命周期转换，不是绿灯声明。如果失败门禁把 active Work Item 留在
`finish_ready`，Runtime 只把当前 Summary 恢复到合法的 `checkpointed` 重试点，并清除临时
失败投影。blocked Outcome 与 predecessor digest 仍由追加式 recovery receipt 引用；必须
重新执行 `verify` 与 `finish` 才能生成新的当前 Outcome。其他生命周期状态拒绝 retry。
superseded manifest 直接绑定复制的报告 digest，因此不会为了嵌入生成的 task-report digest
而重写历史 Outcome bytes。

当人工授权的 retry 是由 `finish.lifecycle` 失败触发时，Runtime 可以设置显式的
`recoveryRetryPending` 标记。该标记只允许基于已记录 recovery receipt 再执行一次新的
验证；它不会伪造绿色 preflight。只有替换后的 report 与事件绑定都成功，`finish` 才会清除
该标记；部分完成的 retry 会继续可见并可恢复。

合并不等于 Work Item 关闭。Hosted checks 通过后，准确的 branch 和 worktree 还必须经过
独立的资源收尾边界：

```text
finalize-plan → finalize → finalize-verify → close
```

这些就是 Runtime 提供的命令。每次调用都必须显式带 `--repo`，并提交带身份绑定的
context/receipt；Runtime 不会隐式删除资源。Work Item 只有在 verification 后才能 archive，
且只有 `finalize-verify` 接受身份绑定的 `Deleted` receipt 后才能 close。`Retained`
只能表示中间 merge observation 或旧记录的历史事实，不能授权新的 close；旧的已关闭记录
只能按上文追加有限的 deleted reconciliation。Archived verification evidence 保持为不可变的
历史事实；Runtime 升级后不把它重新标记为当前结果，而是显示为历史 evidence。新的
finalization receipt 始终绑定执行 close 的 Runtime。`pending:<stable-reference>` provider 哨兵值与 `unknown` 一样属于
provisional，不能通过 `finish` 或 `archive`；在记录 verification 和终态生命周期 evidence 前，必须替换为准确的已审查资源上下文。

结构化 close 后还必须完成受控文档 projection 与 default-branch terminal check：

```text
close → promote closed docs → terminal CI
```

在已同步的 detached closure context 运行 `cargo run --locked --offline -p
cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> <id> --promote`，
再运行 `cargo run --locked --offline -p cockpit-repository --bin
cockpit-promotion-evidence-input -- <repo> --check-all`。Rust 命令会先验证 regular non-symlink 的 archive、
verification、线性 finalization、sequence-2 deleted、merge 与结构化 close identity。
它只修改三份准确 Work Item 文档中 machine-owned lifecycle frontmatter，以及三份
reference-parity 文档中的准确 Work Item 行；不会改写正文或任何 `.ai` lifecycle truth。
输入无效时会在写入前 fail closed，stale projection 无法通过 quality gate。这是显式
repository workflow 命令，不是 Runtime Core 自动修改 Markdown。

这里有一个有界的终态例外：如果文档晋级 Work Item 的 archived Contract 使用精确的 docs-only scope，且包含它自己的三语页面和三份 parity ledger，它本身就是投影边界。关闭后，它的预归档条件行仍然是有意保留的；`--check-all` 会验证终态证据，但不会为了重写同一个 Work Item 而递归创建 successor。混合、通配符或格式错误的 scope 仍按正常规则 fail closed。

## 干净源码发布

公开的干净源码用专门的源码发布模式，不把私有工作项或回执提交到仓库。常规 PR CI 通过并合并后，用确切的源码提交、已合并的 PR、常规 CI 运行号及计划标签执行只读预演。有上一正式版本时传入上一标签；省略只允许用于 GitHub 已核实的首次发布。预演汇报源码、版本、正式平台、标签冲突和类型化计划，不创建标签，也不授予发布权。要在正式 Actions 工作流核对同一套条件，只选 `source_only_preview=true`，不要选择 `publish_candidate`；预演不构建或上传发行包。

预演成功后，有发布权的仓库维护者或管理员创建不可变的附注标签，再从默认分支通过 `publish_candidate=true`、`source_only_pull_request` 和 `source_only_ci_run` 触发正式发布。入口重新核对实际标签、发起者的托管权限、CI 和检出的源码。严格质量检查、五平台构建、SBOM、哈希、安装和公开验收不变。此路径不关闭私有工作项。

## Work Item 受管发布的标签顺序

只有 PR 已合并且有效的 pre-merge finalization receipt 已提交后，才能创建 Release tag。
Source quality 只在该不可变 tag 的 receipt 已绑定身份，并且 Git 证明 receipt 中记录的
PR head 是 tag commit 的祖先时，才将其识别为 `awaiting_merge_close` 边界。这不会关闭
Work Item，也不会豁免清理。发布后的 binary 必须继续执行 `finalize`、`finalize-verify`
和结构化 human `close`；普通分支、无法证明的 tag 或格式错误 receipt 仍然 fail-closed。

- `finalize-plan` 记录准确的 Work Item branch/worktree、provider PR、合并 head、remote、
  default branch 和清理计划；绝不删除 branch 或 worktree。
- `finalize` 只有在 PR、head、dirty 状态和保护检查通过后，才能处理准确的已合并
  branch/worktree。禁止静默删除 branch。
- `finalize-verify` 校验绑定 identity 的 finalization receipt 和仓库本地后置条件。provider
  侧状态来自委托证据；Runtime 不会直接查询 provider。默认分支同步和 worktree 干净状态由
  readiness 单独检查。provider 错误、identity 不匹配或观察不完整都必须是 `unknown`，保持
  Work Item 打开以便恢复，不能作为继续执行的许可。
- `retain` 必须是明确的人类决定，包含 owner、理由、范围和过期/复核条件。保留资源不能
  静默变成清理成功，也不能授权新的 `close`；旧的已关闭记录只能按上文追加有限的
  deleted reconciliation。
- 只有 `finalize-verify` 以 `Deleted` 成功后才能 `close`。任意失败都保留 retry identity，
  并交付可见的 yellow/red Outcome。

## Agent provider 表面

Adapter 只是把上述规则投影到仓库本地的薄层，不是第二套 policy engine。
`agent install` 必须显式执行并记录 ownership。新的 Cursor 安装使用 provider
原生的 `.cursor/rules/ai-cockpit.mdc`。如果仓库已经有受管理的
`.cursor/rules/ai-cockpit.md`，升级时保持这个 legacy target，不重命名也不覆盖
用户文件。Runtime 不会自动安装 `AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、Cursor
规则，也不会修改全局 provider/MCP 配置。

生成的 managed section 与上文保持相同的 Contract-first、暂停、Summary、可见
Outcome 和 closure 语义。它只是 advisory discovery guidance；当前治理状态始终
以显式 Runtime 查询为准，provider prompt 不能授予权限。

有效历史验证证据只证明工作结果，不得抑制 Runtime 所拥有的普通清理绑定。
结果保证与精确的分支／worktree 清理身份是两个独立事实，必须都保留为可审计证据。

## 跨 checkout 的 closeout recovery

当可信的 archive、verification、provider 和 close evidence 只存在于同一逻辑 repository 的另一个
checkout，而当前 checkout 缺少本地投影时，先运行只读命令：
`work-item closeout-recovery-plan --repo <destination> --source-repo <source> --id <work-item>`。
它必须验证两个 checkout 的不同身份、Runtime repository identity、archived Contract、verification
evidence、close decision、finalization 链及 provider facts。remote URL 相同不能证明 repository identity。
对于历史 provider-bound Work Item，即使 archived Contract 的 `resourceContext` 为 `null`，仍要验证有效的
归档 resource context。

只有独立的 `work-item closeout-recover` 写入命令可以导入精确验证过的 evidence。plan 返回
`allowed: true` 不代表获得写权限；仍需要 Runtime 当前准入，以及针对确切 destination 的授权。写操作会锁定
destination Work Item，重新验证 source/destination 快照，不覆盖不同 bytes，逐文件原子安装 immutable
证据、记录 recovery receipt、检查最终投影，最后才安装 close decision 作为生命周期提交标记。检测到失败后，
保留每个已发布 canonical 路径，不以 unlink 回滚。close marker 之前可留下准确文件，Work Item 仍未关闭；
发布后的确认失败可能已有 committed 或 uncertain 结果，应重新查询 status，按相同不可变字节重试。
临时文件不是证明。这是可恢复的多文件操作，不是单一 filesystem transaction。

MCP 中使用只读 `work_item_closeout_recovery_plan`，只有显式写入时才用
`work_item_closeout_recover`。两者都需要 `workItemId` 和绝对路径 `sourceRepo`；MCP 绑定的 repository
就是 destination。通过 `tools/list` 确认 schema。linked worktree 和 independent clone 只有在 Runtime 验证
相同逻辑 repository identity 后才受支持。完成后核对 destination 的 lifecycle projection 与 source 相同，
并确认 source bytes 未改变。

## 登记完整旧 v1 来源

仅在对准确 destination 有当前授权时使用[旧 v1 来源显式登记命令](commands.zh-CN.md#旧-v1-来源的显式现时登记)。保留完整独立 source 和完整提交，写入前另存原始 plan 及记录字节。登记是当前 `explicit_attestation`，保留历史 producer、时间、验证及 provider 事实。

只读 plan 与显式 record 是两个动作。先 R 后 G；后续合法 Retained→Deleted 通过同一受 lock 保护的 finalization 核心先固定 E 再写 T。部分状态使用 `resume` 或 `resume_extension`，绑定独立保留的原始字节及摘要。root 修复返回 pending 不会接受不完整 extension 或释放 closed/scope。发布不确定时重新查询 status，保留 canonical 文件。

完整登记后无需保持原 source 在线；显式外部依赖仍须有效。普通 close、v2 及未登记 v1 不自动迁移，全部本地登记锚点一起丢失或回滚不可检测。严格字段角色与有限预算见命令参考。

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

通过完整的原生 `governanceProfile.taskAuthorization` 显式选择；旧模式和严格模式不变。CLI `start --task-authorization <policy.json>` 或 MCP `work_item_start.taskAuthorization` 保存类型化声明。新任务需要本人审阅时，先分阶段起项（MCP `prepare:false`；CLI 不传 `--prepare`），完整保存场景、命令与来源，再 preflight、真实审阅、checkpoint。MCP 原有默认 `prepare:true` 保持兼容。

策略包括 `schemaVersion:1`、明确的 `agentActor`、`authoritySource`、有限 `allowedActions`、其子集 `closeoutActions`、可选 RFC3339 `expiresAt`；包含公开操作时必须给出 `publicTarget` 的 `provider`、`repository`、`baseBranch`。原生审阅绑定仓库、WI、目标、文件、操作和验证标准。调用者文件、actor 字符串或自声明来源不等于真人或外部身份认证，也不授予宿主／provider 权限。

支持的操作传入真实类型化调用者（`schemaVersion`、`actor`、`authoritySource`、`assurance:"self_declared"`）：CLI `--task-caller <caller.json>`，MCP `taskCaller`。Runtime 在同一 WI 锁内重新检查，包括验证子进程实际启动和缓存漂移回退；无上下文调用不得继承配置中的 actor。Task 模式尚不支持的旧收尾登记明确拒绝。资源目标目前要求与预授权仓库及 base 一致的 GitHub PR URL；归档后绑定新资源，不改写原授权 Contract。

恢复会话时使用单 WI 的 CLI `work-item status --json --authorization-request <request.json>` 或 MCP `work_item_status.authorizationRequest`。严格请求含 `schemaVersion:1`、`caller`、`action`、精确相对 `paths` 和可选 `publicTarget`，不能与查询全部 WI 混用。响应分别说明授权、证据新鲜度、当前操作准入及 `nextAction`：继续、重验、解决当前门禁、由专用入口核验输入与阶段（`check_operation_boundary`）、检查宿主边界或停止。查询不是可缓存的许可证。范围内普通提交保留授权，但可能使测试证据过期；扩范围、权限、目标或验收／命令变化仍走原有本人或受限机械审阅规则。

交付完成、撤回或截止时间最早发生时结束授权。通过 controls 记录 `taskAuthorizationTermination`，含 `schemaVersion:1`、当前 `grantId`、`decision:"withdrawn"` 或 `"completed"`、明确 `caller`、`reason`。不可变绑定记录幂等，只缩小权限，不恢复授权、不制造业务成功。每个边界检查期限；剩余时间不足以容纳不可变的声明预算时，不启动子进程。已运行的操作在安全边界观察处理，不盲目回滚。

归档后仅允许已声明的剩余交付／资源操作；真实原生真人 close 后，只保留预授权的原生收尾发布和辅助清理，不能重新修改业务源码。收尾交付结束应记录 completed，撤回或到期则停止。真人关闭单独决定。本能力显式选择，本 WI 不用它自批、不替换共享 Runtime、不启用外部 B 或生产权限。


## 受管的廉价前检入口

checkpoint 前先保存完整 typed 计划。验收编号使用 `S01` 等规范格式，描述放在场景正文；初始映射写成 `plan` / `unverified`。规范 `work-item validate` 与 controls 拒绝非法编号，计划映射不代表测试通过或真人批准。

本仓库声明验证使用：

```sh
"<已批准固定Runtime>" verify-managed --runtime "<已批准固定Runtime>" \
  --repo <源码根目录> --work-item <ID> --workers 1 --timeout-seconds <已批准有限上限>
```

入口读取规范校验和当前 `safeActions`，只在允许且必要时刷新 preflight，再执行源码检出中的全部三项规范预检：复用现有文档／读取预算、工作流与测试消费者一致性、action 固定版本检查。任一失败都在昂贵验证前停止；前检成功不是授权或可复用通行证。用量未知或计划场景未验证本身不覆盖 Runtime 准入。Task 模式显式传 `--task-caller`，不推断身份。`--plan-only` 直接交给 Runtime，不启动前检或项目验证。入口不接受任意命令覆盖；裸 CLI／MCP 没有隐式仓库脚本钩子，hosted CI 显式组合相同源码侧前检。

### 显式用量来源与覆盖

`work-item usage import`／`work_item_usage_import` 只导入显式提供的 `openai-response-json-v1` 单个已完成 response JSON，在既有写锁内一次读取并校验摘要。计数来自来源记录，来源真实性仍为 `caller_claim`，不是受信适配器或完整任务总量；重放绑定原 response 身份与原字节。不把累计会话总数当单次调用，不读宿主会话目录、不调用 provider、不估算缺失计数。实际用量无法取得时显示 `unknown`、原因、覆盖及截止时间；Markdown、简短与完整 Outcome 一致。冻结原生报告不改字节或截止时间，历史缺字段显示 `historical_usage_not_recorded`，不从当前记录补零或补值。

`start` 的 `startAdvisory.executionChecklist`（使用 `--prepare` 时位于 `start` 内）和 `preflight` 的 `executionChecklist` 会列出当前 Contract 所需的准备工作。按需使用文档路径、frontmatter 和干净 parity 模板，在推进候选前处理提示。范围变更后重跑 preflight。`outside_declared_scope` 不是编辑许可，没有准备问题也不等于验证通过；后续回执必须在对应阶段实际取得。 范围涉及公开 CLI 帮助时，`publicHelpPreparation` 提前列出三语命令目录和已注册的 `ci_public_help` 命令。修改公开命令后先更新目录并在本机运行这项检查，再交给 CI。CI 门禁仍独立执行。

如果范围影响已登记的推送前回归，开工清单的 `prePushChecks` 会提前列出原因和 Cargo 命令。正常准入后，`verify-managed` 按实际变更选择并限时运行这些测试；有失败或源码在运行中改变，就不启动项目验证。无关变更和 `--plan-only` 不额外执行，托管 CI 与正式发布门禁也不省略。

文档范围授予编辑权限，不自动要求登记工作项。宽泛的文档通配符不触发登记；精确指定台账文件、显式策略或已有登记仍按原规则校验。只交付源码时，推送前对同一候选提交的干净检出执行检查，不要复制本机工作项或回执来让检查通过。

```text
ai-cockpit __governance-integrity-source-only --repo . --report target/governance-integrity-report.json
```

验证回执的 `status` 只作准备提示。`pending_generation` 表示还没有可用回执，不代表某个任务正在运行。只有原有验证器接受与当前 Contract、源码快照及 Runtime 绑定的回执，才显示 `ready`；`stale`、`contradictory`、`unknown` 都不算就绪。实际验证后，如果下一步已是 `finish`，直接看 `work-item status --json` 的 `verification` 和 `evidenceFreshness`，不用重跑 preflight。最终门禁仍独立检查。

## 旧 PR／MR 被替代后的收尾

目标仓库不限定 GitHub 或 main 分支。用真实替代记录和两份合同确认仓库、旧／新评审及已配置的开发基线。GitHub PR 和 GitLab MR 分别向各自的托管平台取证；平台或绑定不明时说明下一步，不写远端。

先用 `ai-cockpit work-item superseded-review-plan --repo . --id <旧工作项>` 看清单。后继工作项的开工和预检清单会提前显示同一份收尾计划，包括托管绑定或 Git 拉取远端未就绪的原因。CLI 和 MCP 也可从旧工作项的单项状态查看。加 `--observe` 只查看托管状态；`--close` 要求新工作项有本人绑定的 `close_superseded_review` 授权，并且仓库及基线准确匹配。只关闭旧 PR／MR，不合并、不重新打开、不删分支、不改历史记录。

关闭接口没有原子的提交校验。授权针对具体 PR／MR；运行前和运行后分别核对提交及状态。结果不明时，对同一对象用 `--observe` 复查；有试行记录就不重发。平台未适配或连接失败，不等于关闭成功。

开始 Work Item 时，CLI/MCP 共用的 `usageTracking` 指引提供可选的宿主无关上报方式。宿主可以用现有 usage record 命令或工具上报可归属到本 WI 的事件计数；不要把整段共享会话的累计量归给一个 WI。宿主不给计数时，Agent 可自愿以 `agent-estimate` 上报，并在证据中注明估算范围；看不到的字段保留 null。Outcome 单列估算，不混入上报总数。不扫描宿主私有日志，缺用量也不阻塞完工。

没有后继、明确撤回的审查用 `work-item withdrawn-review` 查看已归档审查和当前提交。执行要求准确 URL、提交和撤回原因，并核对托管平台已认证的审查作者。不删除分支或归档证据。
