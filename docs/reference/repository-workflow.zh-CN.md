---
author: Ray
title: 仓库工作流
description: 面向仓库的 Work Item、评审、归档和清理流程。
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: translation
canonical: docs/reference/repository-workflow.md
verificationGate: docs_acceptance
capabilityClaims:
  - repository_workflow
---

# 仓库工作流

[English](repository-workflow.md) · [简体中文](repository-workflow.zh-CN.md) · [日本語](repository-workflow.ja.md)

AI Cockpit 对一个有界变更使用一个 Work Item、一个专用分支/worktree 和一个经过评审的 Pull Request。安装在机器上的 Runtime 可以共享，但 Contract、证据和 repository identity 按请求隔离。

## 从开始到评审

Agent 可以使用 `start --prepare --deliverable repository_work --source <reference>` 一次完成来源追加和
preflight 持久化；只有不存在阻塞或人工确认边界时，才创建一次
before-edit checkpoint。要求评审或被阻塞时必须在编辑前停止；黄色的
verification-pending 不代表验证已通过。MCP `work_item_start` 采用相同语义。

起项前先声明交付项。修改本仓库用 `--deliverable repository_work`；执行已声明的项目操作用 `--deliverable project_operation:<id>`。MCP 的 `deliverable` 使用同样的值。如果操作不受支持或无法确认，停止起项，不换成交付别的东西。来源资料只提供背景，不授予权限。 项目操作需要与当前仓库和源码快照匹配的能力映射。声明缺失或过期时只能记为未确认，不能当成批准。交付项准入不授权实际操作；执行时仍须核对该操作需要的权限和宿主支持。

1. 使用 Runtime 认可的开发基线。优先使用已配置且能解析到本地确切跟踪提交的基线；解析失败不能回退到其他分支。没有配置时，使用能够唯一确定的基线。只有在既无远端也无远端跟踪 ref 时，才可使用主 worktree 中已有提交的具名本地分支。启动只检查本地 Git ref，不会执行 fetch。适用路径见[工作项生命周期收尾](work-item-lifecycle-closure.zh-CN.md)。
2. 从该精确提交建立专用 linked worktree 与任务分支；符合原地作业条件的纯本地主 worktree 可以直接使用。
3. 使用显式 scope、out-of-scope、authority、acceptance 和 required evidence 运行 `ai-cockpit start --repo <worktree> --deliverable repository_work --id <id> --intent <text> --goal <text>`。
4. 运行 preflight 和 checkpoint。黄色或红色是可见的人工评审条件，不是编辑或完成的许可。
5. 只修改声明范围，用同一个 `--repo` 和显式 argv 记录验证，然后运行 `finish` 与 `archive`。
6. 交付路径需要托管评审时，按团队的 PR/MR 流程将变更交付到绑定的目标，并等待必需检查。不得以本地合并代替必需评审。

### Finalization 上下文按条件适用

`resourceContext` 是可选的。`start` 不会凭空创建外部 provider、Pull Request
或发布资源上下文。没有这类资源的 Work Item 可以直接使用普通的
`finish → archive → close` 生命周期，不需要 provider finalization 证据。如果
Contract 声明了 provider、Pull Request、分支/worktree 资源或其他外部资源，必须在
verification/终态步骤前使用显式的 `work-item finalize-plan` 绑定它。`pending` 和
`pending:<stable-reference>` 仍是临时哨兵，不能授权 `finish` 或 `archive`。

如果有效归档是在绑定该资源之前创建的，Runtime-aware 的 `finalize-plan` 入口可以在
`.ai/decisions/` 下追加一条绑定精确 Contract 与 archive manifest digest 的资源交接记录。
它会校验原始归档 Contract 和 manifest，并保持两者不变；相同上下文重复调用是幂等的。
这不会替换 Contract、创建 successor 或授权 provider 清理；`finalize`、`finalize-verify`
和 `close` 仍然是独立门禁。

## 仓库级串行边界

Runtime 在写入新 Contract 前读取当前检出中的 active 与 archive Contract，取得其中记录的待处理 worktree 和分支绑定。
它也会列出 Git worktree 清单，但这不表示会跨检出读取 Contract。当既有开工检查判定当前 worktree 或分支与另一个 Work Item 记录的绑定冲突时，阻止新 Work Item。
记录中的绑定（包括历史绑定）本身并不证明资源实际正被占用。没有此类绑定的 active Work Item 只给出告警；
本说明依据的合成 CLI 实测中，它没有阻止无关的 Work Item。其他既有开工检查照常适用。
Replacement 不会暗中终止 predecessor；应使用显式 recovery/supersede decision 并保留 predecessor bytes。
MCP、带远端的仓库及 checkpoint 之后的阶段未验证。

## 合并、关闭和清理

交付顺序取决于 Contract 是否声明了外部资源：

```text
有外部资源：
已认可的基线 → 任务分支/worktree → start
→ finalize-plan → preflight → before-edit checkpoint → 实现 → verify → finish
→ 评审 PR → merge
→ Contract 声明的 hosted、candidate、release 或 public-artifact 证据（如适用）
→ archive → synchronize the bound target → perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close
→ clean closure/control context

无外部资源：
已认可的基线 → 任务分支/worktree → start
→ preflight → before-edit checkpoint → 实现 → verify → finish → archive → close
→ 适用时走 PR/MR 评审与合并
→ 适用时同步绑定的基线，并清理对应任务分支/worktree
```

有外部资源时，PR 合并前不得删除分支，也不能让 Provider 自动删除绕过 finalization。合并和必要验收后，
由有权操作的人按已接受的计划执行精确 cleanup；`finalize` 只记录观察到的绑定 identity receipt，Runtime
不会删除 branch/worktree。`finalize-verify` 在 close 前校验 receipt；`close` 只记录终态决定，不删除资源。close 后的 cleanup 仅指
closure/control context。无外部资源时先 close；如需评审交付，先确认已评审合并并同步绑定的基线，再清理对应任务分支/worktree。随后运行
`ai-cockpit work-item ordinary-cleanup --repo <repository> --id <work-item>` 记录清理结果。
声明 `ready_on_base` 前仍须有结构化人工决定、归档证据、适用时同步完成的绑定基线，以及干净的 worktree。`finish` 只建立源码验证就绪状态；如果 Contract 声明了后续 hosted、candidate、release 或
public-artifact 证据，必须先完成这些阶段，`archive` 才会评估其严格完成边界。有外部资源的
Work Item 还需要合并 PR identity 和已删除的 finalization receipt。已验证的历史 shared-worktree 或 direct-merge receipt
可以在 `historical_low` assurance、明确人工授权和 repository 绑定的 Git 事实下使用窄化
`retained` 例外；它不适用于新的 Work Item，也不会升级历史 evidence。任何失败的后置条件
都会保持可见并 fail closed。

close 后立即同步文档投影：

```sh
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repository> --check-all
```

如果检查报告文档过期，应创建范围狭窄的文档晋级 Work Item，运行 helper，并在声明 `ready_on_base` 前重新检查。Helper 只更新读者可见的状态/parity，不重写 Contract、证据、archive 或 decision 历史。

如果文档晋级 Work Item 声明了精确的 docs-only scope，并包含它自己的三语页面和三份 parity ledger，它就是一个有界的自投影终态边界。该 Work Item 关闭后，`--check-all` 仍会验证不可变的终态证据，但会接受它自己的预归档 `进行中 → 验证关闭后已实现` 投影；不能仅为了重写自身而继续创建 successor。混合、通配符或格式错误的 scope 不享受此例外，仍然 fail closed。

## 恢复与采用

恢复是 append-only 且绑定 identity。snapshot 变化、receipt 过期或 provider 冲突必须记录为 retry、successor 或 supersede decision；不能编辑旧证据来把后续状态变绿。安装、升级、adapter 设置和历史 finalization recovery 是独立的仓库操作，适用时使用不可变公开 Release。`work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>` 是不可变旧 finalization 的唯一兼容路径：它绑定 predecessor digest、repository/Work Item/Contract base、当前 Runtime、actor、authority、reason 和 timestamp，但不编辑 predecessor。没有命令会选择进程级 current project，也不会修改 provider 全局 Agent 或 MCP 配置。

由新 Runtime 创建的 successor 必须携带准确的 predecessor Work Item、Contract digest、recovery path 和 repository 绑定。对于在这些 Contract 字段存在之前创建的历史 successor，Runtime 只在 recovery receipt 本身同时绑定 predecessor/successor，且 successor 具备已验证 archive、严格 verification evidence 和已确认 close decision 时提供窄化兼容路径。新追加的 recovery receipt 会标记 `successorBindingMode: legacy_terminal_evidence`；缺失、foreign、stale、malformed、symlink 或不完整 evidence 仍落入 `recovery_decision_invalid`，不能授权任何转换。该兼容投影不会把未完成 successor 变成 green，也不会重写 predecessor bytes。

入口门禁只有一个窄化的 recovery 例外：active successor 的 Contract 明确命名 predecessor
后，Runtime 仍必须先验证唯一且绑定本仓库的 recovery receipt。该 receipt 可以授权 successor
与其 predecessor 的关系；对于另一个已经通过 manifest 校验的历史 scope，只有确定性的文件名
后缀证明其与候选 scope 不相交时，才可以跳过该历史 scope。普通 Work Item 遇到未知 scope
关系仍然 fail closed。缺失、malformed、foreign、stale、symlink 或 digest 不匹配的 evidence
永远不能取得此例外。

一个 predecessor 只能有一条已选定的 successor lineage。已有有效的
`successor` receipt 后，若再次为同一 predecessor 指向不同 Work Item，Runtime
会以稳定边界 `recovery_decision_invalid:competing_successor` 拒绝；应继续原
lineage，或显式记录 `supersede`，不能把多个 successor 留给人从文件名中猜测。
这样可以让 recovery graph 确定，并在不重写历史 bytes 的前提下保持终态决策可审计。

如果经审查的修复合法地修改了已归档 Contract，应使用 `work-item revalidate-archived` 记录
`contract_amendment_revalidation` successor decision。它绑定当前 archive manifest 与
Contract digest，同时保留历史 Contract 和 verification evidence digest，创建
`not_ready` successor scaffold，并让 predecessor 保持 pending，直到 successor 达到已
验证、已 finalization 且有人类确认 close 的终态。predecessor bytes 永不改写；无效历史
evidence 不能用于创建 successor。

如果已归档 predecessor 中还保留了一个目标从未完成绑定的旧 successor 尝试，或旧
`legacy_terminal_evidence` 标记与较新的严格 predecessor 绑定 successor Contract 冲突，
较新的有效 `supersede` receipt 可以解决这类历史残留。Runtime 只有在该较新 receipt
有效且按记录的决定时间胜出时，才把旧记录视为历史；此例外只识别确定性的旧标记兼容错误。
malformed、foreign、被篡改或更新但无效的记录仍然 fail closed。Runtime 不会重写任何
Contract、Summary、Outcome、Events、Evidence 或 recovery receipt bytes。

Repository readiness 对入口门禁使用同一边界。已归档 predecessor 只有在 recovery
receipt 有效，且选定的 successor 已归档，并同时具备通过 manifest 校验、绑定本仓库的
Contract/Summary、已验证 Outcome 和已确认 close decision 时，才会从 `pending close`
列表中移除。缺失、stale、foreign、malformed、symlink 或仍未关闭的 successor 都不会
抑制该 blocker。这样既不会让一条已完成的 recovery lineage 永久阻塞整个仓库，也不会
让未经证明的 successor 悄悄隐藏历史债务。

这是 Rust-native 的语义工作流。参考源的 `make` 命令、Python 模块和生成历史只是比对材料，不是本仓库的命令或 Runtime authority。
