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
