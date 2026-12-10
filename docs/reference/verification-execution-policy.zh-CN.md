---
author: AI Cockpit maintainers
title: 验证执行缓存策略
description: 让 Cargo 验证缓存可复用且占用可控。
audience: [adopter, contributor, maintainer]
status: in_progress
authority: explicit-user-authorization
lastVerifiedBy: documentation-acceptance
---

# 验证执行缓存策略

Runtime 启动 Cargo 验证命令前，会先解析执行环境：

- `CARGO_INCREMENTAL=0`，关闭对有界验证收益很低的增量产物；
- 如果调用者提供显式的 `CARGO_TARGET_DIR`，Runtime 会保留它（发布/适配器验收把目标目录放在隔离的 `CARGO_HOME` 下）；否则在 `$HOME/.cache/ai-cockpit-verify-target`（或平台等价位置）下按规范化的 checkout 使用不同的子目录。同一 checkout 内可复用编译产物；linked worktree 只共享缓存父目录，不共享编译产物；
- 非 Cargo 命令保持其声明的环境不变。

这项策略属于 Runtime 执行边界，不是 shell 约定。有效环境会进入验证观察身份，
因此策略或工具链变化不会静默复用不相关的 receipt。规划仍在任何子进程启动前完成。

仓库本地的 `target` 不是默认验证目录。清理任何构建缓存前，请确认实际使用的 target 目录，并确认没有 `cargo` 或 `rustc` 进程正在使用它。不要把 `cargo clean` 当作日常验证清理。

该策略只控制缓存位置，不授予验证、授权、合并、发布或人工批准状态。
