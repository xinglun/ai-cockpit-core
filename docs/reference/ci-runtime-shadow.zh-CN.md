---
author: AI Cockpit maintainers
title: CI Runtime Verification Shadow
description: 使用类型化仓库质量路由，并以固定不可变 Runtime 执行 shadow 验证。
audience:
  - adopter
  - contributor
  - maintainer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# CI Runtime Verification Shadow

> 需要 shadow 时，使用同一次路线作业构建的 Runtime 及其 SHA-256。

`ai-cockpit gate-plan` 根据 changed paths、Contract
risk 与 workflow stage 选择 `light`、`standard` 或 `strict`。未知路径、release-owned
路径、高风险、merge 与 release stage 都升级为 `strict`。类型化 route receipt 绑定
Git base/head、changed paths、Contract 路径与 digest、manifest byte digest、选择原因和
有序 gate ID。门禁 runner 根据当前仓库事实校验 receipt，只执行选定的规范门禁。
Linux PR 和推送使用 Rust runner。绑定 Contract 的路由需要通过验证的 Contract 门禁报告。
发布和标签恢复在选定源码携带当前门禁清单时使用同一 runner。

只有选定 profile 为 `standard` 或 `strict` 且路由有 Contract 时，CI 才执行并上传
shadow。已归档且未绑定外部资源的 PR 不运行 shadow，但仍执行普通仓库门禁。已归档且绑定
外部资源的 PR 则由只读 Contract 检查验证准确的归档 Contract、归档清单、身份和范围。
任何不匹配都会阻止继续，不能退回无 Contract 的普通路由。托管 Work Item 验证是独立
环节，只能在 active 路由通过可信调用方初始化后运行。

profile 为累加关系。`light` 执行文档与治理策略回归；`standard` 再加入 Cargo fmt、
Clippy、package gates、不可变 Runtime shadow 与源码 conformance；`strict` 继续加入
release、workflow、performance、adopter 与 source-archive gates。Pull request 使用
path/risk route；merge push 的 stage floor 是 strict。release source quality 始终显式
请求 `strict`，并上传 route receipt 与 gate report。

路由作业构建共享规划器并生成一份类型化路由回执。质量作业在 shadow 前将这份回执绑定到
源码 head 和实际测试的 Git 提交；仓库门禁执行器重新验证同一份回执，再按选定顺序执行
一次门禁。独立的 `ci_runtime_shadow_regression` 门禁检查执行脚本的约束；托管 CI 只有在
校验 SHA-256 后才使用共享的预编译 Rust 检查器。

PR 阶段，归档 Work Item 的文档提升和状态一致性检查需要合并后同步的记录，因此执行器将
两项标为 `not_applicable`，原因为 `deferred_until_synchronized_main`。延后不等于通过，
也不影响其余选定门禁的执行。非 light profile 要求工作区包测试覆盖率，并且只在存在普通
回执文件时上传；合法的 `light` 路由不要求也不上传该文件。

需要 shadow 时，先按 SHA-256 验证同一次路线作业构建的 Runtime，再核对工作区版本并执行
`verify --command git --args version`。规范仓库 profile 只由选定门禁执行一次。
缺少构建证据、摘要或版本不匹配以及执行失败均阻断此检查。

这是仓库 CI/release 层策略，不宣称 Runtime 全局 T0–T3 路由、affected graph 完整性、
跨 Work Item 物理执行或通用 CLI `verify --command` 语义。shadow 只证明执行身份，不能替代所选 manifest gates，
也不提供 provider/enterprise assurance。
