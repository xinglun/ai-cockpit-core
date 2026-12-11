---
author: Ray
title: "参考"
description: "面向用户的命令、配置和恢复参考。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - reference_index
---

# 参考

这里按用途查精确命令、规则和证据边界。如果还不确定该查什么，先用文档首页按任务选择。

## 命令与配置

- [命令参考](commands.zh-CN.md)——命令分组、必需绑定和输出行为。
- [配置参考](configuration.zh-CN.md)——`.ai/cockpit.toml`、profile 和生成记录。
- [治理配置级别](governance-profiles.zh-CN.md)——与风险相称的 Light/Standard/Strict 路由及 assurance 边界。
- [Work Item 编写指南](work-item-style-guide.zh-CN.md)——由人拥有的 intent、scope、验收和可执行验证指导。
- [Agent 工作流与评审边界](agent-workflow.zh-CN.md)——Work Item、Outcome、发布与安全规则的本工程适配。

## 结果、恢复与验证证据

- [如何阅读 Cockpit 状态](how-to-read-cockpit-status.zh-CN.md)——面向人的颜色、证据和下一步阅读顺序。
- [排查与恢复](troubleshooting.zh-CN.md)——停止状态和安全下一步。
- [面向人的 Outcome](outcome-report.zh-CN.md)——可读结果、风险、证据和下一步。
- [Work Item 生命周期关闭](work-item-lifecycle-closure.zh-CN.md)——评审合并、归档、精确清理与恢复。
- [Verification 路线](verification-route.zh-CN.md)——类型化阶段、正交 tier/assurance、计划、回执和 CI 边界。
- [实现知识](implementation-knowledge.zh-CN.md)——确定性、证据绑定的记录和查询边界。
- [Verification 证据复用 Runtime](verification-evidence-reuse-runtime.zh-CN.md)——有限规划、受保护节点和身份绑定 receipt。
- [Verification 证据复用决策](verification-evidence-reuse.zh-CN.md)——新鲜度绑定、失效和可测量的调用减少。
- [Verification fixture 边界](verification-fixture-boundary.zh-CN.md)——隔离本地 fixture 及其证据限制。
- [并行 Work Item：范围、槽位和交接](parallel-work-items.zh-CN.md)
- [跨 WI 协调：命令与写入边界](cross-wi-coordination.zh-CN.md)

## 项目接入示例

- [C# 技术栈适配](csharp-adaptation.zh-CN.md)——Rust 原生的 C#/.NET adopter 映射与明确的安装边界。
- [Android fixture 适配](android-fixture-adaptation.zh-CN.md)——逐文件的 Rust 原生 Android fixture 映射与明确的安装边界。
- [Flutter fixture 适配](flutter-fixture-adaptation.zh-CN.md)——逐文件的 Rust 原生 Flutter fixture 映射与明确的安装边界。
- [iOS Swift Package fixture 适配](ios-swift-fixture-adaptation.zh-CN.md)——逐文件的 Rust 原生 Swift Package 映射与明确的安装边界。
- [Python fixture 适配](python-fixture-adaptation.zh-CN.md)——逐文件的 Rust 原生 Python fixture 映射与明确的安装边界。
- [TypeScript Web fixture 适配](typescript-fixture-adaptation.zh-CN.md)——逐文件的 Rust 原生 TypeScript/Web fixture 映射与明确的安装边界。
- [Mixed-monorepo fixture 适配](mixed-monorepo-fixture-adaptation.zh-CN.md)——不复制工具链、对混合 Python/Node 示例逐文件记录 Rust 原生边界。

## 维护与审计资料

本区仅供维护者和审计人员查用，不是使用 Runtime 或安装公开发行版的前置步骤。

- [发布维护与分发策略](../release/distribution.zh-CN.md)
- [CI 与发布证据](ci-release-evidence.zh-CN.md)
- [协作不变量覆盖情况](collaboration-invariant-coverage.zh-CN.md)——将十条协作语言不变量映射到既有自动化测试覆盖,引用确切测试,并说明剩余边界。
- [协作语言契约](collaboration-language-contract.zh-CN.md)——将交流节点(开始、授权、验证、阻断/恢复、合并、Outcome、交接)映射到既有 Runtime 事实的横向索引。
- [协作场景矩阵](collaboration-scenario-matrix.zh-CN.md)——由状态与转换生成的协作场景矩阵,明确区分实际观测、既有文档与人工构造的案例。
- [输入信任数据流](input-trust-dataflow.zh-CN.md)——来源分类和 fail-closed 输入处理。
- [已安装 Runtime 生命周期](installed-lifecycle.zh-CN.md)——共享 Runtime 的安装、attach、升级和回滚边界。
- [指令可追溯性](instruction-traceability.zh-CN.md)——source path、Work Item、证据和关闭之间的关系。
- [Work Item Intelligence 集成边界](wiii-v2-integration-audit.zh-CN.md)——只读 Rust 投影及非 wire 兼容边界。
- [性能测量与基线状态](../performance/baseline.zh-CN.md)——如何测量当前 Runtime，并区分本地观测与发布证据。
- [日语能力评估边界](japanese-capability-assessment.zh-CN.md)——有证据边界的多语言覆盖，不宣称一般流畅度。
- [最终替代验收](final-replacement-acceptance.zh-CN.md)——可重复的 conformance 和无复制边界。
- [Repository Protocol v1](../protocol/v1/specification.zh-CN.md)——规范存储和 receipt contract。
- [参考源对照记录（维护者用，不是当前操作指南）](reference-parity.zh-CN.md)

[文档首页](../README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md)
