---
author: Ray
title: "AI Cockpit"
description: "面向 AI 编码代理的 repository 治理：明确范围、验证证据与可审计的人类决定。基于 Rust 构建，提供 CLI 和 Model Context Protocol（MCP）接口。"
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


AI Cockpit 帮你审查 AI 编码代理交付的工作：它获准改哪里、实际跑过哪些检查、现在还需要谁做决定。三件事分开记录，不用只凭代理说「完成了」来判断。

**开始需要什么？** 本地使用不需要搭后端，也不用先配置团队 CI。有对应平台的公开包就安装；只有源码时才用 Rust 构建。接入前可以先只读检查仓库，觉得合适再接入。

**第一次来？** [选一个你有权操作的仓库，先试一次](docs/getting-started/README.zh-CN.md)。不用先配团队 CI，也不用先安装代理适配器。[已经看到一条结果？先看该不该接手](docs/reference/how-to-read-cockpit-status.zh-CN.md)。

## 当代理说“完成了”

比如，你请代理只改一页文档，不动代码。开工前先说清能改哪个文件、要跑哪项检查。这份约定叫 **Work Item Contract（工作项约定）**。完工后，你可以对照实际改动和检查记录。如果证据缺失，或不再对应当前改动，结果应说明还不知道什么、下一步怎么办。检查通过不等于真人批准。

可以直接用命令行，也可以通过本地 MCP 适配器接入。各仓库在自己的 `.ai/` 目录保存记录，不共用工作状态。

## 从源码构建和安装

Cargo 版本标识当前检出的源码，不代表仓库可见性，也不能证明已有发布或安装包可用。在已安装 Rust 的 checkout 中运行：

~~~bash
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
export PATH="$HOME/.local/bin:$PATH"
ai-cockpit --version
~~~

在 Windows PowerShell 中运行 cargo install --path crates/cockpit-cli --locked --bin ai-cockpit。Cargo 会将可执行文件安装到当前用户的 Cargo bin 目录。

## 首次使用

按[首次使用导览](docs/getting-started/README.zh-CN.md)确认目标仓库、显式接入，再试一次小改动。选你有权操作的仓库，先检查再接入。接入会创建本地 `.ai/` 状态，但不批准修改，也不改变全局代理设置。

实际命令与证据顺序见[首个工作项](docs/getting-started/first-work-item.zh-CN.md)：从 `start --prepare` 的开工检查（preflight）和编辑前快照（checkpoint），到 `verify`、`finish`、`archive`，再走适用的真人 `close` 路径。按自己工作项的结果走，不要脱离上下文复制后面的命令。

## 边界

AI Cockpit 记录范围、声明的验证、证据新鲜度和人类决定。它不提供生产 sandbox、不配置 branch protection、不证明外部 provider 身份，也不替代人工 review 或安全策略。检查记录是关于该检查和 repository 状态的证据，并不代表普遍安全或性能提升。

## 继续阅读

- [文档首页](docs/README.zh-CN.md)：按手头任务选入口。
- [功能与边界](docs/capabilities.zh-CN.md)：能确认什么，不能确认什么。
- [安装与校验](docs/getting-started/installation.zh-CN.md)：选择并验证公开安装包，或查看仅有源码时怎么安装。
- [Agent 工作流参考](docs/reference/agent-workflow.zh-CN.md)：命令和证据的详细规则。
- [贡献指南](CONTRIBUTING.md)：参与开发 AI Cockpit。
