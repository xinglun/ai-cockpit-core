---
author: Ray
title: 测试架构
description: Rust 工程的分层、负向优先验证与质量门归属。
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: translation
canonical: docs/reference/test-architecture.md
verificationGate: docs_acceptance
capabilityClaims:
  - layered_verification
---

# 测试架构

[English](test-architecture.md) · [简体中文](test-architecture.zh-CN.md) · [日本語](test-architecture.ja.md)

验证采用分层、负向优先方式。只有仓库中存在明确证据时，某层才会报告为 verified；不可用的层报告为 `not_applicable` 或 `unknown`，不会被静默标绿。

| 层 | Rust 证据边界 |
| --- | --- |
| Protocol/schema/state machine | `cargo test --workspace`、typed protocol tests、lifecycle 和 property 回归 |
| Repository transaction 与 lifecycle | attach、Contract、checkpoint、verify、finish、archive、close、recovery、isolation 的 repository/CLI 集成测试 |
| Verification executor | 有界 argv 执行、worker 限制、复用 identity、失败保留和 scope 测试 |
| Security/adversarial | conformance 与荒诞案例 fixture、path/symlink/identity 篡改、prompt-injection 与 weakening 回归 |
| Hosted platform | GitHub Actions Windows/runtime 与 V1 semantic oracle；Provider 状态仍是外部证据 |
| Release/adopter | 不可变公开归档、checksum/SBOM/provenance、新 adopter 与 N-1 upgrade harness |
| Documentation/governance | 三语 metadata、parity、inventory、status-promotion 和 governance-integrity 检查 |

开发 CI 按实际 Git 差异和登记的依赖选择检查。未运行不算通过。Release 重新执行完整的必需检查计划。详见 [CI 与 Release 证据](ci-release-evidence.zh-CN.md)。

本地检查只证明仓库事实，不能证明 Provider approval、enterprise identity、完整外部消费者兼容或普遍测试覆盖。`target/` 下报告和生成 receipt 是证据输出，不得手工编辑。

仓库证明要求未配置 Git 过滤器时，在不读取系统和全局 Git 配置的子进程中精确运行该用例一次。这样可以隔离 Git LFS 设置，同时保持共享进程环境不变。

发布中断后，以发布开始时的记录核对恢复结果。此前的验证已将进程信息写入 Summary。与验证前的快照相比，只有 Summary 的 `processCleanup` 和 `updatedAt` 字段可以不同，其他记录必须逐字节一致。

证据读回只观察数据，不触发恢复、应用写入、发布或批准。MCP 在一次读取请求后收到 EOF，按包含排版和末尾换行的原始字节计算摘要。内存夹具 `ordinary_receipt_readback` 只比较 `attempt_id` 和 `receipt_digest`。合成夹具 `ordinary_rule_readback_observation` 只比较分支最新提交、规则、端点、仓库和引用，与回执格式无关。两者都不开启日志或发送变更。`ordinary_verification_file_reopen` 中仅保留摘要的发布省略 `receipt` 键。读取门禁账簿不决定准入或退役。

分支夹具中，`agent` 分支上已设检查点的工作项仅覆盖 `notes.txt`，开发基线发布 `rules`。受理时核对项目是否支持该操作。发布审批仅覆盖确切请求和提交。重试不构成批准，其他请求的决定不能沿用。工作项不能自行清除或弱化规则。容量夹具在合成所有者批准待决请求后原样重提规则。规则保留夹具中加强保护无需决定。

在 macOS 上，新编译的提供方桩程序首次启动可能超出观察时限。夹具在观察前先无参数运行一次，确认退出码为 3。

归档测试无需解包即可将导出内容与固定树比对。根级导出排除规则不决定文档的编辑职责。每次只发送一个请求，确保大树下两条管道的数据量都有界。

组合检查读取 Git 的时间预算固定。主机繁忙时，预算可能在待测规则执行前耗尽。夹具只对该限时拒绝重试，最多四次。
