---
author: Ray
title: "AI Cockpit"
description: "面向 AI 编码代理的 repository 治理：明确范围、验证证据与可审计的人类决定。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[English](README.md) | [日本語](README.ja.md)

把代码交给 AI 做，最后却只能听它说「完成了」？AI Cockpit 让你看到：它获准改哪里、实际改了什么、跑了哪些检查、现在要不要你接手。

比如，你请它只改 README 的一句话，不动代码。它说「完成了」以后，你能对照约定看实际改动和检查结果。缺了哪项检查，也能看到哪里还没确认。

## 开始前要学多少？

不用先学一套流程。拿一个熟悉的小任务试一次：告诉代理哪里能改，做完看结果。术语用到时再认识。本地试用也不用搭服务器或配置团队 CI。

[首次使用指南](docs/getting-started/README.zh-CN.md) | [已有结果？先看要不要接手](docs/reference/how-to-read-cockpit-status.zh-CN.md)

[功能与边界](docs/capabilities.zh-CN.md) | [文档首页](docs/README.zh-CN.md) | [贡献指南](CONTRIBUTING.md)
