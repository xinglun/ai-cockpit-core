---
author: AI Cockpit maintainers
title: "产品边界"
description: "说明 AI Cockpit 负责什么，以及哪些责任仍属于采用者或 provider。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - product_boundary
---

# 产品边界

## 产品身份

AI Cockpit 是面向 AI 辅助工程的 Repository Governance Layer。当前唯一的 North Star
是人机交互（HCI）：让使用者能够理解、控制、解释系统，并在出问题后恢复；这不承诺
零错误。经校准的人类与代理信任是这些交互的结果。核心规则是 Evidence over
Self-Declaration。

治理链是：

```text
Evidence → Governance Decision → Human Control
```

## HCI 验收

每条异常、阻断和恢复路径都由 Core 收集可得证据、区分已知与未知，并执行已授权且安全的恢复。
只有人必须作业务或安全决定时，才用一句话说明现状和影响，再给出少量可执行的选择，让人能够继续
或安全退出。验收必须证明用户无需自行查日志、猜命令或重复填写已知输入。保留证据和现有人工决定点，
不得为继续流程将未知结果写成已知。

## 范围内

- 确定性的 repository 观察；
- 受边界约束的 Work Item Contract；
- scope、authority、evidence 和生命周期决策；
- fail-closed verification planning 与 evidence reuse；
- repository 内的事实、决定、证据和 knowledge projection；
- CLI 以及只读/验证型 MCP adapter。

## 明确不属于范围

AI Cockpit 不是 Agent Runtime、Workflow Engine、Security Sandbox、通用
prompt-injection detector、identity provider、合规证书，也不替代人工审查。
Provider identity、branch protection、production isolation、签名、SBOM、
provenance 和企业策略属于外部证据或 adopter 责任。

## 架构约束

- 不能从 binary 路径推断 Runtime root。
- 不能把 runtime 代码复制到对象 repository。
- Repository Protocol version 与 Runtime version 独立。
- MCP 与 CLI 使用同一 application services，不能各自拥有治理规则。
- 人类决定可以解决 workflow 问题，但不能把未验证的 check 变成 pass。
