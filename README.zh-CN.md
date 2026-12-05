---
author: AI Cockpit maintainers
title: "AI Cockpit"
description: "面向 AI 编码代理的 repository 治理：明确范围、验证证据与可审计的人类决定。基于 Rust 构建，提供 CLI 和 Model Context Protocol（MCP）接口。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[English](README.md) | [日本語](README.ja.md)

面向 AI 编码代理的 repository 治理。AI Cockpit 明确工作范围，让验证证据可供审查，并单独记录人类决定。它基于 Rust 构建，提供命令行界面，并通过本地适配器支持 Model Context Protocol（MCP）。

当前唯一的 North Star 是人机交互（HCI）：让使用者能够理解、控制、解释系统，并在出问题后恢复。这并不承诺零错误。经校准的人类与代理信任是这些交互在证据和明确决定支持下形成的结果。

## 当代理说“完成了”

修改留在声明范围内吗？必需检查确实针对当前 repository 执行了吗？审批仍对应正在审查的修改吗？

工作开始前，人类负责人会记录 [Work Item Contract](docs/getting-started/first-work-item.zh-CN.md)，写明任务、代理可以修改的内容、如何判断完成，以及谁有权批准结果。验证会记录这些检查及 repository 状态的证据。人类决定保持明确且可审计；检查通过不代表批准。

每个 repository 都将自己的治理状态保存在 `.ai/` 目录中。

普通的 repository-only 改动从 `start --prepare` 开始。它会记录 Contract，并执行 preflight（检查 repository 和任务是否具备开始条件）。无需人工决定时，它还会保存 checkpoint，即编辑前的 repository 快照。

实现后，`verify` 记录 Contract 指定检查的证据。`finish` 检查这些证据是否对应当前 repository 状态，然后记录 Work Item Outcome。`archive` 保存 Work Item 记录。

保留验证和审计证据，并遵循当前 Work Item 的 Runtime next action。普通团队变更先提交归档与人工关闭（`close`）决定，走团队已有的评审 PR 或 MR，确认合并后再清理任务分支与 worktree。Contract 显式绑定外部资源时，按已声明的 provider 证据与清理要求执行，再关闭工作项。保留唯一保存证据的 worktree。具体步骤见[工作项生命周期收尾](docs/reference/work-item-lifecycle-closure.zh-CN.md)。

## 从源码构建和安装

这个 clean source snapshot 是为私有仓库准备的，目前尚无关联的 GitHub Release 或可下载安装制品。Cargo 版本仅描述源码元数据，不代表 provider Release 已发布。在已安装 Rust 的 checkout 中运行：

~~~bash
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
export PATH="$HOME/.local/bin:$PATH"
ai-cockpit --version
~~~

在 Windows PowerShell 中运行 cargo install --path crates/cockpit-cli --locked --bin ai-cockpit。Cargo 会将可执行文件安装到当前用户的 Cargo bin 目录。私有 repository 创建后，clone 需要有权限的 GitHub 账号。

## 首次使用

选择一个你有权操作的 repository，并在 attach 前先检查：

~~~bash
repo=/path/to/repository
ai-cockpit inspect --repo "$repo"
ai-cockpit attach --repo "$repo"
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
~~~

Windows PowerShell 可设置 repository 路径并运行相同的首次使用步骤：

~~~powershell
$repo = "C:\path\to\repository"
ai-cockpit inspect --repo $repo
ai-cockpit attach --repo $repo
ai-cockpit status --repo $repo
ai-cockpit doctor --repo $repo
~~~

inspect 读取 repository 事实。attach 初始化 repository 本地的 .ai/ 目录以保存治理状态，不会安装 Agent 指令或修改全局 MCP 设置。status 汇总 repository 状态和 Runtime 兼容性。doctor 检查 repository 是否已 attach、协议版本和 Runtime 兼容性。请检查实际输出：仅安装或 attach 并不代表工作已获批准或验证。首个 Work Item 路线见 docs/getting-started/first-work-item.zh-CN.md。

release tooling 仍保留在源码中，但只有在本 repository 实际创建并验证 release 后，才应公布对应制品和校验和。

## 边界

AI Cockpit 记录范围、声明的验证、证据新鲜度和人类决定。它不提供生产 sandbox、不配置 branch protection、不证明外部 provider 身份，也不替代人工 review 或安全策略。检查记录是关于该检查和 repository 状态的证据，并不代表普遍安全或性能提升。

## 继续阅读

- [开始使用](docs/getting-started/README.zh-CN.md)
- [功能与边界](docs/capabilities.zh-CN.md)
- [发布与分发](docs/release/distribution.zh-CN.md)
- [Agent 工作流参考](docs/reference/agent-workflow.zh-CN.md)
- [贡献指南](CONTRIBUTING.md)
