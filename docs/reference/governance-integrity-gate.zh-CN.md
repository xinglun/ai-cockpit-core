---
author: AI Cockpit maintainers
title: 治理完整性门
description: "对当前 Work Item、证据、终态决定和文档绑定执行 fail-closed 的动态盘点。"
audience:
  - maintainer
  - reviewer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# 治理完整性门

注册门禁 `docs_governance_integrity` 从仓库记录动态发现 Work Item，不维护固定
ID 清单。它检查当前发布周期、证据身份、终态决定、Outcome 和三语 parity 绑定。
Finding 是确定性的，任何不完整都会 fail-closed。

## Recovery 不是完成

拥有合法 `.ai/decisions/<WI>.recovery.json` 的前置 Work Item 会被报告为
`lifecycleState: recovered`。该回执必须绑定前置 Work Item、非空 successor、
repository identity、原因和 evidence refs。Recovered predecessor 可以保留红色/阻断的
不可变 Outcome；门不会把它提升为绿色，也不会把它当作合并或发布批准。

缺失、malformed、foreign 或绑定不足的 recovery 回执仍然是错误。Successor 必须独立
通过自己的 Contract、证据、Outcome、parity 和终态决定检查。

如果合法 retry 回执对应的归档 Summary 仍记录了已修复的 blocked finish，则它属于已消费的
历史记录，而不是新的终态决定。其归档前 parity 顺序警告在合并和 close 后仍标记为历史；但
malformed 或 foreign 的 retry 记录仍然 fail-closed。

## 分离的 pull request 检出

托管 pull request 作业可能使用 detached merge checkout，既没有
`refs/remotes/origin/HEAD`，也没有事件中的 base branch 元数据。此时质量门只把不可变
Contract 的 `resourceContext.baseBranch` 作为窄范围的默认分支回退。只有当回执与 Contract
的 resource context 完全一致时才接受；repository、PR URL/number、provider、remote、分支、
worktree、base/head revision、Runtime、证据和 Contract digest 检查仍然全部必须通过。如果
外部事件或 remote 声明了不同的 base branch，回执会被拒绝。缺失或矛盾的 identity 仍然
fail-closed。

## Finalization head 绑定

在 `feature_branch` 与 `pull_request` 阶段，pre-merge finalization receipt 只有在其
branch、pull request 和 worktree head 都解析到 reviewed checkout head 时才有效。后续
checkout 只允许 canonical finalization transition 或明确列出的同一 Work Item 治理记录
进行受限 append。pending parity registry 是唯一明确的 repository 级治理追加，用于在
三语 parity 行完成前保持已关闭 Work Item 可见；代码、测试、无关证据或其他 repository
变化都会要求重新生成 receipt，并以 fail-closed 处理。

## 动态 Work Item 文档投影

如果当前 Work Item 的 Contract 或 active Summary 明确拥有
`docs/reference/reference-parity*` 或 parity registration，它就是 parity/documentation
Work Item。轻量门在 verification、archive 或 close 之前，要求
`docs/work-items/<WI>.md`、`docs/work-items/<WI>.ja.md` 和
`docs/work-items/<WI>.zh-CN.md` 三个 regular、非 symlink 投影。frontmatter 必须有效并绑定
`workItemId`；该检查不会改写生成的 `.ai` 历史记录。

同一检查也适用于当前发布周期内的 archived parity Work Item。缺失、malformed、foreign 或
symlink 文档都会失败关闭。普通代码 Work Item 仍保持 `active_non_parity`，不会被强制创建
文档。该策略是动态的，并通过 repository-bound gate 继承到 adopter repository；不需要复制
Rust Runtime。

本门不选择 verification tier 或 assurance。风险/阶段/策略选择，以及逐文件参考源
一致性，属于独立验证边界，不能从本盘点中推断。

## 合并后的关闭过渡

Archive 会在经过 review 的分支上、provider merge 之前生成；finalization 和权威的
close 回执则在 merge 之后记录。因此，默认分支可能短暂出现“已有归档 Work Item、但
尚未有 close 记录”的状态。对于真实 GitHub `push` 到配置的默认分支，只有同时满足
以下条件时，质量门才会识别这个过渡：`HEAD` 是精确的双父 merge commit，且该 merge
新增了该 Work Item 的 archive Contract。此时报告
`lifecycleState: awaiting_merge_close`，不会错误地产生 `missing_terminal_decision`。

这不是 bypass，也不是永久宽限。下一次非过渡的默认分支检查必须看到 provider
finalization/close 回执；直接提交、格式错误的 merge、无关的 archive、历史遗留的未关闭
Work Item，或缺失/矛盾的 GitHub context，仍然 fail-closed。Workflow 继承 GitHub 不可变的
`GITHUB_EVENT_NAME`、`GITHUB_REF`、`GITHUB_SHA` context，不使用分支本地或进程级的“当前项目”状态。
