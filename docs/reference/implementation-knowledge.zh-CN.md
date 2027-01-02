---
author: Ray
title: 实现知识
description: 面向已完成 Work Item 的确定性、证据绑定知识记录。
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: translation
canonical: docs/reference/implementation-knowledge.md
verificationGate: docs_acceptance
capabilityClaims:
  - evidence_bound_knowledge
---

# 实现知识

[English](implementation-knowledge.md) · [简体中文](implementation-knowledge.zh-CN.md) · [日本語](implementation-knowledge.ja.md)

实现知识是已验证并归档 Work Item 的派生投影，不是 Agent 记忆、第二事实源或设计权威。
Contract、验证证据、归档和最终 Outcome 仍是权威记录。

## 查询

```text
ai-cockpit knowledge query --repo /path/to/repository \
  --topic <topic> --component <component> \
  --state archived --work-item-id <id>
```

`archived` 匹配两个版本索引中投影记录的状态。该值本身无法证明验证通过、结案、部署或清理完成。

Runtime 对提供的条件采用 AND 语义，返回稳定且绑定仓库的记录。`--v2` 返回包含 truth state、confidence、证据引用、unknowns 和 snapshot digest 的 `KnowledgeV2Record`。
显式查询可能在仓库本地的 `.ai/knowledge/` 下物化或重建派生索引；响应会报告
`projection.materialization`、`projection.path` 和
`projection.writeBoundary=repository-local-derived`。这次写入不会授权新变更，也不会修改 Contract、evidence、archive 或 decision 权威记录。

生命周期命令不会静默物化 Knowledge。派生索引缺失、损坏、过期或不完整时，只有显式查询路径会从归档来源重建并重新验证，或明确返回 partial/unknown。
source digest 仅用于缓存校验；归档记录仍是事实来源。

## 已归档工作项的事实

普通索引查询支持按 topic、component 和 state 筛选，CLI 还支持 `--v2`。
使用归档 experience 视图时，可按需要选择以下 CLI 用法：

- 已知归档：`ai-cockpit knowledge query --repo <repository> --experience --work-item-id <archived-id>`
- 查找范围重叠的归档：`ai-cockpit knowledge query --repo <repository> --experience --context-work-item <active-id>`

MCP 的 `knowledge_query` 对应传入 `{"view":"experience","workItemId":"<archived-id>"}`
或 `{"view":"experience","contextWorkItemId":"<active-id>"}`。两个入口的上下文参数都要求使用
experience 模式。CLI 的 `--experience` 不能与 `--v2`、`--topic`、`--component`、
`--state` 同用。MCP 的 experience 视图不接收 `topic`、`component` 或 `state`。

两边都考虑排除项。
范围重叠只是线索，不证明当前适用，也不构成授权。此视图只读，不创建索引。

查询分别显示当前 HEAD、已核验的当前 Contract 摘要和历史验证快照，并引用校验过的
归档和可验证回执。范围无法证明重叠、当前工作项不可读、查询中范围变化或达到上限时，
返回部分覆盖，不当作「确认无匹配」。归档不证明已发布、关闭或清理。

首次编辑前提示只推荐用当前工作项 ID 查询。启动时不为此读取归档、索引或额外读取
Contract。只有显式查询才观察最新有效 Contract；只有完整查询确认无匹配时，才可
在同一仓库扩大范围一次。查询不是启动前提。

当前范围还有待审变更时，按工作项范围查询只返回部分覆盖，不列出候选，也不建议扩大范围。新的有效范围获准后，流程会在开始编辑该范围之前提示一次聚焦查询。重放、等价范围和只改文字都不会生成新提示。流程不自动执行查询。

## 与参考源的明确差异

参考文档还描述日期、合并提交、`latestKnownRecord` 和显式 supersession 过滤器。当前 Rust 投影只公开上面的仓库绑定过滤器；这些维度不会被静默推断，也不属于本版本 CLI/MCP contract。未来增加时必须有独立 Contract、Schema、测试和三语文档。

Knowledge 不是语义搜索、向量检索、模糊推荐、RAG，也不保证新仓库具有相同实现。空结果不证明主题从未处理；日期、supersession 和收益只有在证据中明确记录时才显示。

## 共享 Runtime 与对象工程继承

安装的 Runtime 可以共享，但每次查询都必须带显式 `--repo`。索引、记录、证据和 adapter 状态保留在该仓库的 `.ai/` 中；对象工程继承的是只读证据边界，不是参考仓库的生成记录或 Python/Make 命令。
