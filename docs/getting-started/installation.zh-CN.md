---
author: Ray
title: "安装 AI Cockpit"
description: "安装并校验共享 Runtime，不隐式 attach repository。"
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
---

# 安装 AI Cockpit

AI Cockpit 的程序只需安装一次，可以供多个项目使用，无需把程序复制到每个项目里。

先查看本机系统的安装进度：[macOS](../release/installation-examples.zh-CN.md#macos-安装apple-silicon-与-intel)、[Linux](../release/installation-examples.zh-CN.md#linux-gnu-安装arm64-与-x86_64)或 [Windows](../release/installation-examples.zh-CN.md#windows-x86_64-安装)。本机系统还没有已验证的安装方式时，请等待，不要继续接入仓库。

单独确认已安装 executable：

```bash
ai-cockpit --version
```

安装本身不会创建 `.ai/`、选择工程质量命令、安装 Agent adapter、证明 hosted CI，
也不会让 repository 自动达到生产可用状态。这些都是独立且需要审查的 repository 操作。

安装完成后，再用 `inspect`、`attach` 和 `doctor` 检查并连接要使用的仓库。安装不等于批准工作。

安装后按只读优先路线执行：

```bash
repo=/path/to/repository
ai-cockpit inspect --repo "$repo"
ai-cockpit attach --repo "$repo"
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
```

检查所有事实，然后继续[首次校准](first-calibration.zh-CN.md)和
[采用方配置](adopter-configuration.zh-CN.md)。私有镜像或本地 source checkout
不是公开 Release 证据；见[严格安装安全](installation-security.zh-CN.md)。

[快速开始](README.zh-CN.md) | [English](installation.md) | [日本語](installation.ja.md)
