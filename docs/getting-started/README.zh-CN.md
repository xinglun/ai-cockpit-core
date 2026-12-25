---
author: Ray
title: "快速开始"
description: "安全安装共享 Runtime 并 attach 第一个 repository。"
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - adopter_onboarding
---

# 快速开始

已经接入？像平时一样给 Agent 发指示，比如「修一下 README 的这个错字，其他地方别动」。让 Agent 跟着 AI Cockpit 的流程走，并告诉你当前进度、下一步和需要你决定的地方。你不用自己逐条执行流程命令。

## 第一次接入

1. 按[安装步骤](installation.zh-CN.md)校验并安装适合本机的公开包。没有对应的公开包，就停在这一步。
2. 运行 `ai-cockpit inspect --repo /path/to/repository`，再运行 `ai-cockpit attach --repo /path/to/repository`。
3. 运行 `ai-cockpit status --repo /path/to/repository` 与 `ai-cockpit doctor --repo /path/to/repository`。
4. 只有在需要时才安装 Agent adapter；`attach` 不修改 Agent 文件或全局 MCP 配置。
5. 请项目负责人在[首次校准](first-calibration.zh-CN.md)中确认一条本项目检查。
6. 在同一仓库[试跑一个小工作项](first-work-item.zh-CN.md)。已准备工作项就继续用同一个，没有就直接开始。

准备启用外部评审、托管 CI 或在组织内推广时，再见[采用方配置](adopter-configuration.zh-CN.md)。这些决定不属于一次小范围的本机试跑。

安装是共享 Runtime 操作；repository attach 是显式操作，会创建 repository-local `.ai/`。
一份 Runtime 可以服务多个 repository，但不会共享它们的 Work Item、evidence 或 active context。

## 区分首次使用的四个阶段

首次使用路线包含四种不同的决定。前一个阶段成功，不代表后一个阶段已经获批：

1. **安装：** 选择适合本机的公开包，先校验，再按[步骤安装](installation.zh-CN.md)。
2. **Repository attach：** 检查目标并创建 repository-local `.ai/` 状态；attach 不批准工作，
   也不安装全局 Agent 设置。
3. **校准：** 检查只读 profile candidate，并确认项目自有的质量命令，参见
   [Repository profile 校准](calibration.zh-CN.md)。
4. **首个受治理 Work Item：** 声明 scope 和 authority，通过 preflight 与 checkpoint，收集证据，
   交付可见 Outcome，并取得人工决定，参见[首个 Work Item](first-work-item.zh-CN.md)。

按[工作项生命周期收尾](../reference/work-item-lifecycle-closure.zh-CN.md)选择普通
交付流程或显式外部资源绑定流程。两条流程都分别保留验证证据和人工决定。

## 读者路线

- [30 秒开始](30-second-start.zh-CN.md)——inspect、attach、status 与 doctor。
- [安装](installation.zh-CN.md)——不可变公开 Runtime 与 repository 分离。
- [Repository profile 校准](calibration.zh-CN.md)——确认一条工程自有质量命令。
- [标准采用指南](standard-adoption-guide.zh-CN.md)——完整采用顺序。
- [安全与 Release 验证](security-release-verification.zh-CN.md)——供应链与外部证据边界。
- 示例：[Android](examples/android.zh-CN.md)、[iOS](examples/ios.zh-CN.md)、[Java](examples/java.zh-CN.md)。

完成首个 Work Item 后继续阅读[功能](../features/README.zh-CN.md)和
[运维](../operations/README.zh-CN.md)。

[文档首页](../README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md)
