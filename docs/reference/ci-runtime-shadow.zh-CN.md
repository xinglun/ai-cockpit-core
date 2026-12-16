---
author: Ray
title: CI Runtime Verification Shadow
description: 使用类型化仓库质量路由，并以固定不可变 Runtime 执行 shadow 验证。
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# CI Runtime Verification Shadow

> 需要 shadow 时，使用同一次路线作业构建的 Runtime 及其 SHA-256。

开发 CI 根据已经验证的 Git 差异和门禁清单选择检查。路由回执绑定 base、实际测试的
head、变更路径、适用的 Contract、清单摘要和门禁执行顺序。执行器先校验回执，再运行检查。
Linux PR 和推送使用 Rust runner。绑定 Contract 的路由需要通过验证的 Contract 门禁报告。
发布和标签恢复在选定源码携带当前门禁清单时使用同一 runner。

已验证的路由绑定 Contract 时，CI 执行并上传 shadow。
已归档且未绑定外部资源的 PR 不运行 shadow，但仍执行普通仓库门禁。已归档且绑定
外部资源的 PR 则由只读 Contract 检查验证准确的归档 Contract、归档清单、身份和范围。
任何不匹配都会阻止继续，不能退回无 Contract 的普通路由。托管 Work Item 验证是独立
环节，只能在 active 路由通过可信调用方初始化后运行。

开发 CI 无法确定影响时会扩大检查范围。Release 独立重跑全部已登记的检查，
不复用开发 CI 的结果。

路由作业构建共享规划器并生成一份类型化路由回执。质量作业在 shadow 前将这份回执绑定到
源码 head 和实际测试的 Git 提交；仓库门禁执行器重新验证同一份回执，再按选定顺序执行
一次门禁。独立的 `ci_runtime_shadow_regression` 门禁检查执行脚本的约束；托管 CI 只有在
校验 SHA-256 后才使用共享的预编译 Rust 检查器。

PR 阶段，归档 Work Item 的文档提升和状态一致性检查需要合并后同步的记录，因此执行器将
两项标为 `not_applicable`，原因为 `deferred_until_synchronized_main`。延后不等于通过，
也不影响其余选定门禁的执行。如果选中包测试，回执会记录其实际执行范围；不适用的检查不算通过。

需要 shadow 时，先按 SHA-256 验证同一次路线作业构建的 Runtime，再核对工作区版本并执行
`verify --command git --args version`。执行器对选中的检查各执行一次。
缺少构建证据、摘要或版本不匹配以及执行失败均阻断此检查。

这是仓库 CI/release 层策略，不宣称 Runtime 全局 T0–T3 路由、affected graph 完整性、
跨 Work Item 物理执行或通用 CLI `verify --command` 语义。shadow 只证明执行身份，不能替代所选 manifest gates，
也不提供 provider/enterprise assurance。
