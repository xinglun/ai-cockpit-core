---
author: Ray
title: 验证执行缓存策略
description: 让 Cargo 验证缓存可复用且占用可控。
audience: [adopter, contributor, maintainer]
status: current
authority: explicit-user-authorization
verificationGate: docs_acceptance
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

## 经链接到达的程序

验证身份记录的是实际会执行的文件，而不只是用来找到它的名字，因此链接改指向后需要重新验证。

链接不能把程序带过仓库边界：

- 仓库外的名字指向仓库内容时，拒绝执行；
- 仓库内的路径指向仓库外时，只有当你自己的 `PATH`（忽略仓库内的条目）本来就提供同一个文件时才放行，虚拟环境里的解释器属于这种情况。

无法确认身份的链接程序会以 `verification_executable_link_unconfirmed` 或 `verification_executable_identity_unavailable` 拒绝，不会退回按名字运行。请改用已安装程序的名字声明，或使用与实际文件位于边界同一侧的路径。
