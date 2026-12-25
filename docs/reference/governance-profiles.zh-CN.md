---
author: Ray
title: 治理配置级别
description: Work Item 的检查点策略，以及验证、证据和授权的边界。
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: translation
canonical: docs/reference/governance-profiles.md
verificationGate: docs_acceptance
---

# 治理配置级别

[English](governance-profiles.md) · [简体中文](governance-profiles.zh-CN.md) · [日本語](governance-profiles.ja.md)

Work Item 可以指定哪个阶段需要检查点验证，以及必须包含哪些检查。`checkpointPolicy` 的可用值见 [Contract 字段](contract-fields.zh-CN.md)。这是 Work Item 的设置，不决定开发 CI 档位，也不触发 Release。

## 验证、证据和授权

- `VerificationTier` 说明需要多强的验证，`EvidenceAssurance` 说明谁或什么能为证据作证。两者都不授予合并、发布或改 Scope 的权限。
- 开发 CI 按影响范围选测。Release 独立执行全量并取得新证据，详见 [CI 与 Release 证据](ci-release-evidence.zh-CN.md)。
- 执行时的判定使用已声明的影响事实，不会推断所有调用者或外部使用者。如果删除、重命名或退役需要这类证据，就把它写入 Contract；不能确认时保持未知并交审。详见 [参考实现对照](reference-parity.zh-CN.md)。

什么时候需要人接手，见 [如何阅读 Cockpit 状态](how-to-read-cockpit-status.zh-CN.md)。
