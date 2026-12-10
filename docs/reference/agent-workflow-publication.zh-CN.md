---
author: AI Cockpit maintainers
title: "Agent 源码发布"
description: "Agent 源码发布"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Agent 源码发布

[原始流程与入口](agent-workflow.zh-CN.md) · [English](agent-workflow-publication.md) · [日本語](agent-workflow-publication.ja.md)

## 干净源码发布

公开的干净源码用专门的源码发布模式，不把私有工作项或回执提交到仓库。常规 PR CI 通过并合并后，用确切的源码提交、已合并的 PR、常规 CI 运行号及计划标签执行只读预演。有上一正式版本时传入上一标签；省略只允许用于 GitHub 已核实的首次发布。本地只读预检会报告源码、版本、正式目标、标签冲突和类型化发布计划，不构建安装包、不创建标签，也不授予发布权。在[托管工作流](../../.github/workflows/release.yml)中选择 `source_only_preview=true` 而不是 `publish_candidate`，会验证源码并为全部五个目标构建软件包和 SBOM。软件包作为工作流运行产物上传，不是公开 Release 的下载资产。该模式跳过发布汇总和正式发布。

预演成功后，有发布权的仓库维护者或管理员创建不可变的附注标签，再从默认分支通过 `publish_candidate=true`、`source_only_pull_request` 和 `source_only_ci_run` 触发正式发布。入口重新核对实际标签、发起者的托管权限、CI 和检出的源码。严格质量检查、五平台构建、SBOM、哈希、安装和公开验收不变。此路径不关闭私有工作项。

## Work Item 受管发布的标签顺序

只有 PR 已合并且有效的 pre-merge finalization receipt 已提交后，才能创建 Release tag。
Source quality 只在该不可变 tag 的 receipt 已绑定身份，并且 Git 证明 receipt 中记录的
PR head 是 tag commit 的祖先时，才将其识别为 `awaiting_merge_close` 边界。这不会关闭
Work Item，也不会豁免清理。发布后的 binary 必须继续执行 `finalize`、`finalize-verify`
和结构化 human `close`；普通分支、无法证明的 tag 或格式错误 receipt 仍然 fail-closed。

- `finalize-plan` 记录准确的 Work Item branch/worktree、provider PR、合并 head、remote、
  绑定的目标分支和清理计划；绝不删除 branch 或 worktree。
- `finalize` 只有在 PR、head、dirty 状态和保护检查通过后，才能处理准确的已合并
  branch/worktree。禁止静默删除 branch。
- `finalize-verify` 校验绑定 identity 的 finalization receipt 和仓库本地后置条件。provider
  侧状态来自委托证据；Runtime 不会直接查询 provider。绑定目标分支的同步和 worktree 干净状态由
  readiness 单独检查。provider 错误、identity 不匹配或观察不完整都必须是 `unknown`，保持
  Work Item 打开以便恢复，不能作为继续执行的许可。
- `retain` 必须是明确的人类决定，包含 owner、理由、范围和过期/复核条件。保留资源不能
  静默变成清理成功，也不能授权新的 `close`；旧的已关闭记录只能按上文追加有限的
  deleted reconciliation。
- 只有 `finalize-verify` 以 `Deleted` 成功后才能 `close`。任意失败都保留 retry identity，
  并交付可见的 yellow/red Outcome。
