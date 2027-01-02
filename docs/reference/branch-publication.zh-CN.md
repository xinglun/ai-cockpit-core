---
author: Ray
title: 发布 Work Item 分支
description: 受管分支发布入口检查什么，以及管不到什么。
audience: [maintainer]
status: current
authority: translation
canonical: docs/reference/branch-publication.md
verificationGate: docs_acceptance
---

# 发布 Work Item 分支

**当前源码的边界。** 下文描述当前源码中的实现，不代表已安装的版本或已连接的工具一定支持。

`ai-cockpit work-item publish-branch --repo <工作区> --id <work-item>` 把当前已提交的分支推送一次。MCP 工具 `work_item_publish_branch` 行为相同，并要求 `apply=true`。

## 推送时检查什么

- Work Item 是普通（非委托）且活动中的 WI，Contract 已授权并打过检查点，没有正在等待决定的规则变更。
- 当前分支不是开发基线，自 merge base 以来改动的每个路径都在 Contract 范围内。
- 开发基线上的现行项目规则允许向配置的目标发布。开发基线从未有过规则文件的仓库不增加限制。文件以前存在、现在没有时不发送：要停用规则，应经批准提交一个空规则文件。入口需要已记录的开发基线：首次接入时有多个候选会询问，其他情况用 `attach --development-base <remote>:<branch>` 设置。远端必须是本地路径或规范 SSH，本入口不支持 HTTPS。浅克隆历史无法判断时同样不发送。这项检查发现不了远端历史被改写，或开发基线、远端被切换。
- 发送前立即重新确认精确的提交、规则和目标。推送是带 lease 保护的快进推送，目标为本地或规范 SSH 远端，不使用仓库的 hook 和配置。

结果为 `refused`（未发送）、`awaiting_approval`、`published` 或 `unconfirmed`。 现有入口没有同步会话，普通 Contract 与受管分支发布按相同的当前规则审查。Contract 变更后须重新预检并建立检查点。发送结果未确认时只回读远端，不重复发送。再次运行命令时，若远端分支尖端不同且检查通过，仍可能发送。

发送前，入口先在 `.ai/evidence/publications/` 下记录将要发布的内容；写不进去就不发送。之后追加每次尝试的结果，`ai-cockpit audit query` 可列出尝试和已记录的决定。没有结果的尝试可能已到达远端，也可能没有。这些是本地记录，不是远端出具的证明。

## 规则要求复核时

Agent 停下来，把请求展示给负责人。负责人用 `work-item branch-publication-decision` 记录决定，参数为 `--request`、`--human-decision approve_branch_publication` 或 `reject_branch_publication`、`--actor`、`--authority-source`、`--reason`。MCP 不能记录决定。一个决定只覆盖一组提交、目标和规则；新提交需要重新决定。

## 保证等级

检查只适用于经过本入口的推送。任何持有 Git 凭据的人（包括 Agent）都可以直接推送或记录决定，因此报告写明 `otherRemoteAccess:not_controlled`、`approval:self_declared`、`independentApprovalVerified:false`。限制远端本身是托管服务的职责。

## 把发布声明为交付物

用 `--deliverable project_operation:publish_branch` 启动的 Work Item，需要项目能力声明中列出该操作。它的 Contract 按本入口执行时使用的同一套当前规则审查：规则拒绝时在启动和预检阶段就拒绝；要求审查时，则在发布时针对确切提交作决定。
