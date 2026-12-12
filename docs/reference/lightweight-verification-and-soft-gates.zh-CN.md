---
author: Ray
title: "轻量验证与软门"
description: "按比例选择验证强度，同时不削弱强制治理控制。"
audience: [adopter, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 轻量验证与软门

[English](lightweight-verification-and-soft-gates.md) · [日本語](lightweight-verification-and-soft-gates.ja.md)

开发 CI 只有确认候选改动不影响某项检查，才可以跳过它。跳过不算通过。已验证的差异不足以确定影响范围时，保守扩大检查范围。详见 [CI 与 Release 证据](ci-release-evidence.zh-CN.md)。

告警告诉读者要注意什么、下一步可以做什么，不能替代必需检查，也不授予执行权限。必需检查失败时要修复，或按该环节明确授权的流程交人决定。即使开发 CI 已通过，Release 也全量重跑，不复用结果。

对象仓库使用自己的 Work Item、Contract 和仓库上下文。其他仓库的结果不能当作本仓库的证据。结果怎么读，见 [验证语义](verification-semantics.zh-CN.md)。
