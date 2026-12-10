---
author: AI Cockpit maintainers
title: "首个 Work Item"
description: "从 authorized Contract 到 reviewed close 的完整 Runtime 原生路线。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - cli_lifecycle
---

# 首个 Work Item

一个 Work Item 对应一项有明确边界的变更。团队仓库已有远端时，在主 worktree
接入时选择实际存在的远端跟踪开发分支，例如 `origin:main`、`origin:master` 或
`origin:develop`。用 `ai-cockpit attach --repo <clone> --list-development-bases`
查看候选，再用 `ai-cockpit attach --repo <clone> --development-base origin:develop`
指定分支。同步所选跟踪 ref，并从该精确提交创建专用任务分支与 worktree。
接入默认值和无远端流程见[工作项生命周期收尾](../reference/work-item-lifecycle-closure.zh-CN.md)。
每条仓库命令都显式指定 `--repo`。

本教程以普通流程为主。Contract 显式绑定外部资源时，请按
[外部资源绑定流程](../reference/work-item-lifecycle-closure.zh-CN.md#外部资源绑定流程)
安排合并、验收、归档与关闭的顺序。

## 准备 Contract 并验证变更

使用实际人工授权、范围和验收条件。`start --prepare` 记录 Contract，运行 preflight，
并在无需人工决策时创建 checkpoint。

```bash
repo=/path/to/task-worktree
id=WI-990001-example
ai-cockpit start --prepare --repo "$repo" --id "$id" \
  --intent "完成有边界的示例变更。" --goal "交付经过评审的示例。" \
  --scope 'docs/**' --out-of-scope 'src/**' --risk normal --authority authorized \
  --acceptance "示例与声明的检查通过。" --required-evidence verification
```

审查生成的 Contract，核对实际来源、范围、排除项、验收条件、验证和授权。
检查记录的基线提交。使用远端跟踪开发分支时，还要核对固定的远端与 refs。
生成的 Summary、证据、Outcome、归档和决定记录由 Runtime 管理。

建立 checkpoint 后，完成范围内的改动，在本地提交本次要验证的源文件。材料评审读取已提交的文件；如果 `.ai/` 之外还有已暂存、未暂存或未跟踪的改动，就无法生成评审请求。生成的工作项记录由 Runtime 管理。用以下命令查看材料，并针对这次提交刷新 preflight。

```bash
ai-cockpit work-item material-review plan --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --contract "$repo/.ai/work-items/active/$id.contract.json"
```

核对只读计划中的路径、发现和未知项。仅在当前 preflight 允许 `run_verification` 时执行已声明的验证。如果需要决策，请停下并按 Runtime 的指引处理。

```bash
ai-cockpit verify --repo "$repo" --work-item "$id" --command cargo --args test,--workspace --workers 1
ai-cockpit finish --repo "$repo" --id "$id"
```

使用 Contract 声明的工程命令。Cargo 只是示例。范围明确、有真实改动且基础检查完成时
可进入评审。只有所需验证、授权和当前证据均满足时才可合并。Draft PR 或 MR 用于发起评审。
验证、团队合并批准和 Runtime 的关闭决定各有独立的证据要求。

Preflight 若需要人类决定，展示 Runtime review，只请求该具体决定；`verification_pending` 只能继续
收集声明证据，剩余 unknown 由 Runtime 保留。

## 展示可见 Outcome

把面向人的交接作为独立可见消息输出：

```bash
AI_COCKPIT_LANGUAGE=zh-CN ai-cockpit work-item outcome --repo "$repo" --id "$id"
```

交接以 `Outcome: 🟢`、`Outcome: 🟡` 或 `Outcome: 🔴` 开始，并包含状态、unknown、证据、
human decision 与 next action。只有 current green Outcome 可以继续。JSON lookup 或 folded tool
result 不能替代交接。

## 归档并交付普通变更

```bash
ai-cockpit archive --repo "$repo" --id "$id"
```

1. 在本地提交归档。Runtime 允许关闭且有权人已作出明确决定时，
   [记录关闭决定](#记录人工关闭决定)，并在推送前提交生成的关闭记录。
2. 团队仓库有远端时，推送任务分支，通过团队已有的评审 PR 或 MR 合并到所选开发分支。遵循团队要求的检查。
   Contract 明确要求的托管证据须通过相应托管检查收集。无远端的仓库参见
   [普通本地流程](../reference/work-item-lifecycle-closure.zh-CN.md#普通本地流程)。
3. 确认任务分支的精确 head 已合并到预定目标，归档和关闭记录也已进入目标。
   squash 或 rebase 后以团队确认的合并记录为准。同步目标分支后，按团队现有 Git 流程
   只清理本次的 worktree、本地任务分支和远端任务分支。唯一证据仍在 worktree 或合并
   尚未核实时，保留 worktree。清理后从仍存在的 checkout 运行仓库命令。

## 显式绑定外部资源时收尾

遵循[外部资源绑定流程的顺序及证据要求](../reference/work-item-lifecycle-closure.zh-CN.md#外部资源绑定流程)。
完成要求的合并与验收后，按该流程归档、同步指定基线，并按已接受的计划准确清理
provider 资源。在取得所需清理证据前保留分支。使用仍存在的 checkout 记录绑定身份的
观察，并在记录关闭决定前验证终态回执。

```bash
repo=/path/to/synchronized-surviving-checkout
ai-cockpit work-item finalize --repo "$repo" --id "$id" --input /path/to/provider-receipt.json
ai-cockpit work-item finalize-verify --repo "$repo" --id "$id"
```

## 记录人工关闭决定

按上方适用流程确定何时记录关闭决定。填写实际决定人、适用策略、理由、
当前证据和决定时间。下例展示明确批准。

```bash
decision_time=$(date -u +%Y-%m-%dT%H:%M:%SZ)
ai-cockpit close --repo "$repo" --id "$id" --human-decision approved --actor human:repository-owner --authority-source repository-review-policy --reason "已审查的范围和当前证据支持关闭决定。" --evidence-ref ".ai/evidence/WI-990001-example.verification.json" --policy-ref "repository-review-policy" --decided-at "$decision_time" --resume-condition none
```

## 如何解读完成证据

分别核对验证记录与人工关闭决定。绑定外部资源的工作还应核对 provider 收尾记录。
失败或未知的迁移保持开放，保留证据与恢复条件。既有记录保持原样，未声明的用户可见收益保持未知。

[标准采用指南](standard-adoption-guide.zh-CN.md) | [English](first-work-item.md) | [日本語](first-work-item.ja.md)
