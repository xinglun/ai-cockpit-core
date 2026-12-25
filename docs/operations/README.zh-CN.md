---
author: Ray
title: "运维"
description: "运行、验证、恢复、升级并验收 AI Cockpit repository。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_operations
---

# 运维

## 找到安全的下一步

- 想知道现在能不能继续，先[读当前状态](../reference/how-to-read-cockpit-status.zh-CN.md)。
- 想知道是否需要人接手，先[读最近一次 Outcome](../reference/outcome-report.zh-CN.md)。
- 遇到报错或警告，查看[故障排查](../reference/troubleshooting.zh-CN.md)里的下一步。
- 按[功能与边界](../capabilities.zh-CN.md)执行受治理 Work Item 流程并处理停止条件。
- 在[参考](../reference/README.zh-CN.md)查找精确命令和恢复细节。
- 要升级或回退，打开[运行程序升级步骤](../reference/upgrade.zh-CN.md#runtime-升级)；要核对你安装的公开包，打开[安装校验](../release/distribution.zh-CN.md)。
- 用[版本策略](../architecture/versioning.zh-CN.md)区分共享 Runtime 升级和显式 repository migration。
- 用[性能验收](../../tests/performance/README.zh-CN.md)与[对抗性验证](../security/adversarial-validation.zh-CN.md)查找测量或负向 evidence。
- 报告说旧资源已隔离、无法确认原来的占用是否停止时，查看[谁需要接手、哪些工作能继续](../reference/cross-wi-coordination.zh-CN.md#旧资源预约隔离)。

要确认公开安装是否通过验收，请核对与你的安装包及平台匹配的回执。没有对应回执就是待确认；从源码构建或冒烟通过不是同一项检查。

使用 MCP 时，用 `work_item_outcome` 看人接下来需要做什么；`work_item_get` 则是供程序读取的工作项原始信息。

[当前路线](../current/README.zh-CN.md) | [快速开始](../getting-started/README.zh-CN.md) |
[English](README.md) | [日本語](README.ja.md)
