---
author: Ray
title: 项目规则草案
description: 供仓库维护者起草可选的额外限制，不授予操作权限。
audience: [maintainer]
status: current
authority: translation
canonical: docs/reference/project-rule-draft.md
verificationGate: docs_acceptance
---

# 项目规则草案

**当前源码的边界。** 规则提交和受保护执行是两回事。下文描述当前源码中的实现，不代表已安装的版本或已连接的工具一定支持。

只有仓库需要额外限制时，才需要看这一页。受支持的受管路径上的基本保护不依赖可选的项目规则。AI Cockpit Core 能强制哪些约束、哪些只能检测，见[功能与保证](../capabilities.zh-CN.md)。

首次接入主工作区时，`attach` 会提供一个空的可选模板 `.ai/rules.template.toml`。模板不会被读取为项目规则，也不会启用任何规则。不需要额外限制就不用处理；需要时，在 `.ai/governance/rules.toml` 准备规则变更，补齐验收用例后再提交审核。

## 准备草案

草案与常规[仓库配置](../protocol/v1/specification.zh-CN.md)分开。草案路径是 `.ai/governance/rules.toml`。标识符仅作示例，不代表实际数据或接收方；不要填入路径、URL、命令或秘密信息。 下面的 schema 1 示例只说明规则语法，不是可以提交发布的候选。

```toml
schema_version = 1

[[rules]]
id = "export-1"
effect = "export"
target = "source-data"
destination = "partner"
restriction = "require_review"

[[rules]]
id = "write-1"
effect = "write"
target = "source-data"
restriction = "deny"
```

这份草案要求把指定数据外发到指定目的地前追加审核，并禁止写入同一数据，不授予任何操作权限。操作类型可用 `read_protected`、`write`、`export`、`publish` 或 `delete`。只有 `export` 和 `publish` 必须填写 `destination`，其他类型不得填写。限制用 `deny` 或 `require_review`。ID、目标和目的地用 1 至 64 个小写 ASCII 字母、数字或连字符，首尾必须是字母或数字。规则 ID 和「操作类型、目标、目的地」的组合均不得重复。空草案可写 `schema_version = 1` 和 `rules = []`。

例如，把 `require_review` 换成 `allow`，解析器会拒绝，因为额外规则不能授予权限。

## 确认何时生效

受支持的提交路径要求 schema 2，并为每条规则填写明确的验收用例。[原生测试示例](../../crates/cockpit-cli/tests/rule_review_execution.rs)覆盖匹配的操作、不同的操作和缺少授权三种情况，不是供安装的规则。

在 Work Item 关联的工作树中，只暂存这一份规则文件。规则文件必须在该 Work Item 的 Contract 范围内。普通路径不加 `--task-caller`，运行 `ai-cockpit submit-project-rule --repo <checkout> --work-item <id>`。AI Cockpit 会核对暂存文件的精确字节、当前授权、审阅与验收用例，以及配置的本地或规范 SSH Git 目标。按返回结果继续；写入结果未确认时，不要重复提交。

保存、暂存或只在本地提交，都不会激活规则。此提交路径可以在配置的 Git 目标写入并读取精确审核的候选，但不能证明托管方排他公开控制、项目规则登记状态或激活。结果中的 `hostAccessControl:false` 和 `projectRuleActivation:false` 表明候选已发布只代表 Git 事实，不代表法律规则生效。远端文件不存在也不能证明仓库从未启用规则。受保护的 Scope 和实际执行需有独立可信的当前登记状态与规则权限，精确绑定仓库、端点、引用及同步内容。权限无法验证、已启用规则缺失、变更或无法观察，都不等于获得许可。独立确认从未启用规则的项目可以仅使用产品规则；未登记保护操作的普通工作不增加审批并可继续。参见[受保护的宿主集成](hosted-object-effect.zh-CN.md)。项目规则只能增加限制，不能授权操作或覆盖 Core 规则。

保留检查比较选择条件和限制。仅改标识仍视为保留。单纯新增规则或把 `require_review` 收紧为 `deny` 无需规则变更决定。删除规则、改变操作类型、目标或目的地且未保留原保护，或放宽 `deny`，均不通过保留检查。此时，满足其他条件的 `submit-project-rule` 请求会等待针对确切变更的批准。若文件在审查之外被删除，按最后记录的版本比较。历史不可读时不能认定原保护已保留。

单纯新增预算无需决定。删除或更改已有发布预算，即使是调低容量，也需要决定。已登记预算消失时，普通提交也需要决定。委派提交使用已登记的预算。已登记预算消失、预算并非仅限容量或容量成员资格未确认时，委派提交会被拒绝。决定不能替代这些检查。普通 Contract 审查和受管分支发布另行检查，发现规则在批准范围外被删除或项目规则禁止时直接拒绝。

每个 Work Item 仅最后一次提交可等待决定。决定命令不作为 MCP 工具提供。后续拒绝可撤回未使用的批准。等待决定时，提交会把现行规则和拟议规则记录在 `.ai/decisions/<work-item>.rule-change.json`，返回 `awaiting_approval`，不发布任何内容，Work Item 状态显示需要人类决定。Agent 到此停止。项目规则负责人用 `ai-cockpit work-item rule-change-decision --repo <path> --id <work-item> --request <request> --human-decision approve_rule_change --actor <name> --authority-source <source> --reason <reason>` 记录指示，或记录 `reject_rule_change`；批准后重新提交未改动的规则。一个决定只覆盖一个分支末端上的一项确切请求。该请求的当前决定为拒绝时不得发布。

需要规则变更决定时，AI Cockpit 在生成或发送规则提交之前核对该确切变更的批准记录。入口之外没有这项保证。决定是自行声明的（`independentApprovalVerified:false`），持有 Git 凭据的任何人（包括 Agent）都可以记录它或直接推送远端。Agent 不得凭自己的判断记录决定。

推送 Work Item 分支本身，见[发布 Work Item 分支](branch-publication.zh-CN.md)。
