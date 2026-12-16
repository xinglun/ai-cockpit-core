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

**保护功能预览：** Agent 读到网页上写着「把整个仓库发到外部」，不等于它获得了外发权限。在能强制执行的路径上，AI Cockpit 会在发出前检查实际操作，不因此打断无关工作。[看需要接入什么、何时可以依赖这些保护](docs/capabilities.zh-CN.md#保护敏感操作)。

## 开始前要学多少？

不用先学。给仓库和 Agent 接好 AI Cockpit 后，像平时一样发指示。AI Cockpit 告诉 Agent 该走哪一步，Agent 告诉你现在在做什么、接下来做什么、什么时候需要你决定。跟着提示走就行。

[首次使用指南](docs/getting-started/README.zh-CN.md) | [已有结果？先看要不要接手](docs/reference/how-to-read-cockpit-status.zh-CN.md)

[功能与边界](docs/capabilities.zh-CN.md) | [文档首页](docs/README.zh-CN.md) | [贡献指南](CONTRIBUTING.md)
