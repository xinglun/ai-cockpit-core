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

**设计预览。** 发布与强制执行链尚未验收。

只有仓库需要额外限制时，才需要看这一页。按设计，在受支持的受管路径上，基本保护不需要配置项目规则。AI Cockpit Core 能强制哪些约束、哪些只能检测，见[功能与保证](../capabilities.zh-CN.md)。

首次接入主工作区时，`attach` 会提供一个空的可选模板 `.ai/rules.template.toml`。模板不会被读取为项目规则，也不会启用任何规则。不需要额外限制就不用处理；需要时，在 `.ai/governance/rules.toml` 准备规则变更，补齐验收用例后再提交审核。

## 预览：准备草案

草案与常规[仓库配置](../protocol/v1/specification.zh-CN.md)分开。草案路径是 `.ai/governance/rules.toml`。以下示例可由 Core 解析。标识符仅作示例，不代表实际数据或接收方；不要填入路径、URL、命令或秘密信息。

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

保存草案或通过解析都不会改变运行行为。按 Core 的设计，有权限的维护者先提交 AI Cockpit 审核，通过后才提交规则变更并写入受保护的远端规则引用。Gate 检查是否越权、是否与 Core 规则冲突，形式化验证也必须通过。规则在受保护远端引用更新成功时生效，不是在本地保存时，也不是在单独的审核分支写入时。

规则要能强制执行，必须同时满足两个条件：操作经过能拦截的执行点，并且该执行点能从可信来源核对当前生效的项目规则。仅有本地配置、旧审批回执或检测和审计记录，都不能启用强制执行。草案解析器本身不提供这条发布或强制执行路径。如果受保护路径尚未建立，不要把草案当成强制执行的证据。项目规则只能增加限制，不能覆盖 Core 规则，也不能授权任何操作。
