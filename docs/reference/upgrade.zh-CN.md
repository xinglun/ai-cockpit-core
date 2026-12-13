---
author: Ray
title: 升级
description: 升级共享 Runtime 和仓库绑定，但不把它误认为项目已就绪。
audience:
  - adopter
  - maintainer
status: current
authority: translation
canonical: docs/reference/upgrade.md
verificationGate: docs_acceptance
capabilityClaims:
  - runtime_upgrade
---

# 升级

[English](upgrade.md) · [简体中文](upgrade.zh-CN.md) · [日本語](upgrade.ja.md)

已安装 Runtime 的升级和仓库 schema migration 是两种不同操作。Runtime-only upgrade 通常只改变机器上的共享 binary，不改变仓库 `.ai/` bytes。Migration 是显式、经过评审的仓库 Work Item，需要计划、备份/回滚证据和人工决定。

## Runtime 升级

Rule ID: `runtime.upgrade`

保留旧 Runtime 是为了在需要时由操作人选择并恢复已验证的旧二进制。仓库迁移只能按另行评审的备份和恢复计划回退。本版本不承诺自动回滚，也不承诺所有升级失败都能恢复。

安装前使用不可变公开 Release archive，并验证 manifest、SHA-256 和 Runtime identity。保留当前 Runtime 以便回滚，直到新 binary 通过 doctor 和 release acceptance。安装后每个仓库仍需显式 attach 和 request-scoped 命令：

```sh
ai-cockpit inspect --repo /path/to/project
ai-cockpit compatibility --repo /path/to/project
ai-cockpit doctor --repo /path/to/project
```

Runtime 不会 commit、push、创建/合并 PR，也不会编辑全局 Agent/MCP 配置。如果需要改变 managed adapter，应在目标仓库用独立的显式 `agent install` Work Item 完成。

在 repository migration 或 managed-file replacement 前，先确认不会无意中改变 active Work Item。
Migration plan 必须列出受影响路径、schema/version 过渡、备份位置、回滚条件和人工决定；计划
缺失、格式错误、冲突或过期时停止写入。仅升级 Runtime 不会激活新的 project profile，也不会
宣称仓库已就绪。

如果检测到项目拥有或已分叉的治理文件，保留当前 bytes 并生成冲突报告供评审，不能覆盖文件或
手工修改生成的 evidence。Managed Agent adapter（包括 Cursor rule）必须显式在仓库内安装，并
具有 ownership 与 detach 路径；Runtime 升级不会静默注入它们。

仓库迁移需要维护窗口：先结束当前 WI，停止本 checkout 的新旧 Runtime/CLI/MCP，并且先处理 linked worktree。活动或无法确认的工作一律在写入前拒绝。中断时出现 `MIGRATION_PENDING` 就保留迁移意图和相关文件，只读检查 `compatibility`，不要删除标记或手工改写记录。下次通过新 Runtime 执行 attach、start 或 migrate apply 时，系统会续作原来已批准且可验证的迁移，无需再次批准。外部改写、无法识别的计划或归属不明会保全并报告，不会被盲目覆盖。没有通用回滚。

CLI 的 `status`、`observe` 和已连接 MCP 的对应工具只展示同一个待完成状态，不会续作。
迁移待完成时不能对该 checkout 启动新的 MCP 服务。先用新 Runtime 的 `attach` 或
`migrate apply` 续作原事务，再连接 MCP。`start` 只有在交付项通过准入之后，才能续作迁移。

同 schema 更新不改仓库配置、规则或现有 WI。先让已运行的命令结束，再重启或重连长期运行的 MCP 会话；旧会话仍使用启动时的 Runtime 身份。写入前用 `compatibility` 核对新版本和二进制摘要；MCP 使用者也应核对重连后 `initialize` 响应里的 `serverInfo`。若 WI 状态显示验证证据过期，保留原回执，并按当前状态重新验证；仅版本号相同不能作为完成依据。绑定旧 Runtime 的未完成操作应走其受支持的恢复入口，不要直接在新 Runtime 上重放。

## Repository migration

先运行 `ai-cockpit migrate plan --repo <path>`，只使用命令要求的显式 approval 应用经过评审的计划。Migration 必须保留 Contract、evidence、decision、knowledge 和 archive 历史；不能仅因 Runtime 版本变化就重写旧证据。Migration 未完成或不兼容时，仍可使用只读诊断，但有状态的 lifecycle 写入会 fail closed。

参考源的 installer、`Makefile.ai`、Python 模块和 provider marker 文件不会复制到 Rust 仓库。语义边界是共享的外部 Runtime 加隔离的 repository Protocol。

因此，参考源的 installer/Make 命令只是说明性资料。实际使用安装的 binary、不可变 Release
证据，以及带显式 `--repo` 的目标仓库命令。
