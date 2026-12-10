---
author: AI Cockpit maintainers
title: "采用方配置"
description: "采用前必须由 repository owner 决定的审查、安全、恢复、profile 与 CI 配置。"
audience:
  - adopter
  - security
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - adopter_onboarding
---

# 采用方配置

AI Cockpit 提供 repository-local 治理机制，但不会替采用方选择人员、provider identity、
安全联系人或组织 policy。请在独立且经过审查的 Work Item 中完成：

- 保护团队所选开发分支，并对该目标应用仓库批准的评审策略。接入时的选择及未选分支时的
  默认行为见[选择开发分支](../reference/work-item-lifecycle-closure.zh-CN.md#已有远端时选择开发分支)。
- 配置 CODEOWNERS 或等价 provider rule，使用真实 owner；
- 在 `SECURITY.md` 中公布私密漏洞报告路线、支持版本、响应预期与披露 policy；
- 指定恢复和事件 owner，以及安全 stop/resume 路线；
- 确认工程质量命令及其 coverage 边界；
- 让 hosted CI 运行 repository-owned gates，并保留 provider 证据；Work Item 记录中不得放 secrets；
- 记录哪些 identity、approval、signing、provenance 与 retention 声明仍属外部责任。

使用 Runtime facts 检查 repository，但不要把它们当成 provider 证明：

```bash
repo=/path/to/repository
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
ai-cockpit agent doctor --repo "$repo" --json
```

本地结果为 green 不代表 branch protection 或 required review 已启用。外部证据缺失或矛盾时
保持 Unknown，由负责人员或 provider 解决。

[标准采用指南](standard-adoption-guide.zh-CN.md) | [English](adopter-configuration.md) | [日本語](adopter-configuration.ja.md)

## 可选的文件大小设置
完成仓库接入后，仓库维护者可在主工作树的 `.ai/cockpit.toml` 添加以下配置。省略该段即不启用。等于 `red_bytes` 算黄灯，超过才算红灯。

```toml
[file_size]
red_action = "report_only"

[file_size.source]
yellow_bytes = 131072
red_bytes = 163840

[file_size.documentation]
yellow_bytes = 26215
red_bytes = 32768
```

对象仓库只报告警告，不阻断验证或收尾。旧的 `red_action = "block"` 配置仍可读取，但按告警处理；可用 `debt_baseline` 区分已有维护债和新增超限。Core 继续执行自己的[强制源码大小限制](../reference/source-file-budget.zh-CN.md)。
