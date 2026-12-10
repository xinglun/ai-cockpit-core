---
author: AI Cockpit maintainers
title: "Pending parity 与旧源码"
description: "Pending parity 与旧源码"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Pending parity 与旧源码

[原始流程与入口](agent-workflow.zh-CN.md) · [English](agent-workflow-parity.md) · [日本語](agent-workflow-parity.ja.md)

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

## 登记完整旧 v1 来源

仅在对准确 destination 有当前授权时使用[旧 v1 来源显式登记命令](commands.zh-CN.md#旧-v1-来源的显式现时登记)。保留完整独立 source 和完整提交，写入前另存原始 plan 及记录字节。登记是当前 `explicit_attestation`，保留历史 producer、时间、验证及 provider 事实。

只读 plan 与显式 record 是两个动作。先 R 后 G；后续合法 Retained→Deleted 通过同一受 lock 保护的 finalization 核心先固定 E 再写 T。部分状态使用 `resume` 或 `resume_extension`，绑定独立保留的原始字节及摘要。root 修复返回 pending 不会接受不完整 extension 或释放 closed/scope。发布不确定时重新查询 status，保留 canonical 文件。

完整登记后无需保持原 source 在线；显式外部依赖仍须有效。普通 close、v2 及未登记 v1 不自动迁移，全部本地登记锚点一起丢失或回滚不可检测。严格字段角色与有限预算见命令参考。
