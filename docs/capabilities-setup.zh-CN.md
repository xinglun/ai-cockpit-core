---
author: AI Cockpit maintainers
title: "仓库准备与 Agent 接入"
description: "检查、Attach、迁移仓库和显式接入 Agent 的操作说明。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# 仓库准备与 Agent 接入

[功能与边界](capabilities.zh-CN.md) · [English](capabilities-setup.md) · [日本語](capabilities-setup.ja.md)

## 准备步骤

### 检查 repository

**可以这样理解：**“不修改任何东西，显示 repository 状态。”

```bash
ai-cockpit inspect --repo /path/to/repository
```

命令报告 repository root、Git head、changed paths、tree/diff digest、dependency
fingerprint、读写计数和 runtime identity。如果 discovery 或 Git 失败，应先停止并修复路径。

### Attach 和 Observe repository

**可以这样理解：**“为受治理的 Work Item 准备这个 repository。”

```bash
ai-cockpit attach --repo /path/to/repository
ai-cockpit observe --repo /path/to/repository
```

Attach 创建最小的 repository-owned scaffold：

```text
.ai/
├── cockpit.toml
├── project.json
├── agent-interface.json
├── work-items/active/
├── work-items/archive/
├── evidence/
├── decisions/
└── knowledge/
```

它不会把 Runtime 实现或 provider 配置复制到目标。初始 profile 是
`calibration_required`；确认质量命令后才可用于受控 reuse：

```bash
ai-cockpit profile confirm --repo /path/to/repository \
  --program cargo --args test,--workspace
```

`agent-interface.json` 是 repository-local discovery fact，记录稳定的 repository identity 和 Runtime
能力；它不是 Agent prompt、provider 安装、授权或全局 MCP 设置。

其中的 `capabilities` 数组是当前 Runtime 完整且稳定的命令能力注册表。它只说明“可以发现哪些接口”，不表示某个仓库已经验证、授权或具备所需证据。注册表覆盖 attach/inspect、兼容性与迁移计划/应用、profile 确认/提案、preflight/gate/verify、Work Item 脚手架/生命周期/Outcome/恢复/终结/并行插槽、evidence/audit、能力查询、knowledge、Agent adapter、MCP 和诊断。Agent 应先读取该清单，再用 `ai-cockpit --help`（以及相关子命令的 `--help`）或 MCP `initialize` → `tools/list` 查询精确参数和 schema。列出的能力不能绕过显式 `--repo`、preflight、人类复核、证据要求或生命周期门禁。

### Runtime 升级与 repository migration

Runtime 升级和 repository migration 是两件事。兼容的 Runtime 升级不会重写 `.ai/`，也不会产生全局
current repository。先针对显式 repository 检查安装的 Runtime：

```bash
ai-cockpit compatibility --repo /path/to/repository
ai-cockpit migrate plan --repo /path/to/repository
```

如果结果是 `MIGRATION_REQUIRED`，先审查 plan，再显式批准：

```bash
ai-cockpit migrate apply --repo /path/to/repository --approved
```

Migration receipt 记录 source/target schema、迁移前后 digest、Runtime version 和 Runtime digest。
迁移只修改 versioned protocol files 和 migration record；archive Work Item、evidence、decision、
knowledge 保持 byte-for-byte historical record。`INCOMPATIBLE` 会在写入前停止，需要理解该 schema
的 Runtime。

当仓库由更新的 Runtime 打开时，`migrate plan` 和 `status` 还会输出
`historicalFinalization` 清单。已有有效 close 绑定的旧 receipt 会投影为
`historical_verified`，assurance 为 `historical_low`；待处理或不可读取的 predecessor 会保持为
`recovery_required` 或 `invalid`。可先使用只读的
`work-item finalize-recovery-plan` 检查事实，再进入显式 recovery 或完整 direct-merge
`finalize` 路径。历史 bytes 永不改写，历史状态也不会授权新的 Work Item。

当 attached protocol files 完整存在时，有状态的治理操作（`preflight`、Work Item 创建/生命周期、
`verify`、knowledge/profile 写入、Agent adapter 写入以及受治理的 MCP 调用）必须先得到
`COMPATIBLE`。`MIGRATION_REQUIRED` 或 `INCOMPATIBLE` 会在创建新 record 或 evidence 前停止。
compatibility、migration plan、observe、status 和 doctor 等只读诊断仍可用，以便审查下一步安全操作。

如果归档后的 Contract 经审查被合法修复，`work-item revalidate-archived` 会创建 append-only 的
`contract_amendment_revalidation` successor。它绑定当前 archive/Contract，同时保留历史 evidence bytes；
predecessor 会保持 pending，直到 successor 独立完成 verification、finalization 和 human close。无效历史
evidence 不能被提升为当前结论。

### 显式连接 Agent

`attach` 只创建 repository facts，不修改 `AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、
`.cursor/` 或 home 目录配置。需要 Agent 宿主发现本 repository 时，显式选择 provider：

```bash
ai-cockpit agent list --repo /path/to/repository
ai-cockpit agent install --repo /path/to/repository --provider codex
ai-cockpit agent doctor --repo /path/to/repository --json
```

Adapter 只在选定的 repository surface 写入带 marker 的片段，并写入
`.ai/adapters/<provider>.json`；无关字节会保留。`doctor` 根据当前事实推导
`UNATTACHED`、`DISCOVERY_AVAILABLE`、`VERIFIED`、`DEGRADED` 或 `CONFLICT`，不会把 prompt 当作治理权威。
如果 managed section 被修改或有歧义，`repair` 和 `detach` 会拒绝覆盖：

```bash
ai-cockpit agent repair --repo /path/to/repository --provider codex
ai-cockpit agent detach --repo /path/to/repository --provider codex
```

Discovery、adapter 安装、连接、验证和合规是不同状态。MCP 是可选能力；CLI 在没有 MCP 时仍可用，
这些命令不会修改 provider 的全局配置。

managed section 会把 Agent 指向 `.ai/README.md`，它是 repository-local 的规范使用交接说明。
每个 repository-bound 命令都必须显式带 `--repo`，并遵循受治理的生命周期；它不会授予 provider
权限，也不会配置全局 MCP endpoint。

### 诊断准备度

```bash
ai-cockpit doctor --repo /path/to/repository
```

Doctor 报告 runtime version/digest、protocol state、repository identity 和可操作问题。它不是
通用 security scanner，也不声称外部 identity、provider、branch 或生产 control 已满足。

企业采用者还应阅读[企业治理边界](security/enterprise-governance.zh-CN.md)，了解 assurance level、策略优先级、
委托证据、敏感数据持久化、保留和外部审计导出的边界。
