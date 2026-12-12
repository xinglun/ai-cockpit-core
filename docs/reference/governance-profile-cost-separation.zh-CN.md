---
author: Ray
title: 治理 profile 与成本分离
description: 保持 profile 强度、verification strength、assurance 与操作级升级彼此独立。
audience:
  - contributor
  - maintainer
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 治理 profile 与成本分离

影响计划决定开发 CI 运行哪些检查，不代表保证等级，也不是成本目标。Release 独立重新执行所有必需检查。详见 [CI 与 Release 证据](ci-release-evidence.zh-CN.md)。

必须保持以下维度分离：

- `VerificationTier`（`T0`–`T3`）描述 verification strength；
- `EvidenceAssurance`（`SelfDeclared`、`RepositoryVerified`、`ProviderVerified`、`EnterpriseVerified`）描述 evidence provenance；
- cost observation 只描述已测量的工作量，仅供 advisory 使用。

验证强度与证据来源由策略或受保护门禁规定。如果必须提供托管方验证的证据，本机结果不能替代。耗时和缓存不能降低证据要求，也不会授予权限。每个对象仓库保有自己的上下文。
