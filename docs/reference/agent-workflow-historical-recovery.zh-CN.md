---
author: Ray
title: "历史 Work Item 恢复"
description: "复核旧 Work Item 的证据，并在保留原始记录的前提下选择恢复入口。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# 历史 Work Item 恢复

[工作流程和路径](agent-workflow.zh-CN.md) · [English](agent-workflow-historical-recovery.md) · [日本語](agent-workflow-historical-recovery.ja.md)

- 如果 active Work Item 的完整 typed schema-v2 verification evidence 来自旧 Runtime，
  使用显式的 `ai-cockpit archive-historical --repo <repository> --id <work-item>` 兼容命令。
  它只校验旧 receipt 以及 repository、Contract、源码绑定，不重跑源码验证，也不改写 evidence。
  普通 `archive` 仍绑定 current Runtime，之后仍必须完成 finalization 和 close。

- review receipt 采用 append-only 方式。Contract 或 repository snapshot 变化后，新的 receipt 写入带 digest 后缀的 decision path；旧 receipt 保留为历史 evidence，绝不覆盖。`work-item recover` 记录独立且严格的 `retry`、`successor` 或 `supersede` decision，并绑定 predecessor 的 Contract/Summary/Outcome/event digest 与当前 Runtime。`supersede` 要求已绑定 successor，并将 predecessor 归档为明确的历史终态，保持原始 bytes 不变；它不会让 verification 自动变绿，也不会重写 predecessor。被替代项既不是当前成功也不是当前失败，后续由 successor 负责。

- 如果经审查的治理修复合法地修改了已归档 Contract，应使用 `work-item revalidate-archived`，不要编辑历史 evidence，也不要用过期 Contract digest 重用普通 `work-item recover`。该命令以 append-only 方式记录 `contract_amendment_revalidation` successor decision，绑定当前 archive manifest/Contract 与完整历史 verification evidence，并在 predecessor 仍 pending close 时创建 `not_ready` successor。Successor 负责新的 intent、scope、verification、finalization 和 human close；只有其绑定 repository 的终态 evidence 才允许 predecessor 进行历史 close。历史缺失或矛盾时仍 fail closed，任何 predecessor bytes 都不会改写。

- 如果已选定的 recovery 包含多段 successor，应在完整 lineage 可用后只使用一次 `work-item recover-selected-successor-lineage`。这是 append-only 聚合 receipt：每条相邻 edge 和每个 archived 节点都必须绑定准确的 Contract、Summary、Outcome、Events、verification、archive、close、finalization、provider PR 及人工决定 evidence。有效聚合 receipt 只能把其覆盖的节点投影越过 pending close，不会创建新的 successor、晋级不完整历史或替换任何历史 bytes；缺失、stale、foreign、malformed、分叉或歧义成员继续 fail closed。
