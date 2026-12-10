---
author: AI Cockpit maintainers
title: "Provider 交接与收尾恢复"
description: "Provider 交接与收尾恢复"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Provider 交接与收尾恢复

[原始流程与入口](agent-workflow.zh-CN.md) · [English](agent-workflow-provider-operations.md) · [日本語](agent-workflow-provider-operations.ja.md)

## Agent provider 表面

Adapter 只是把上述规则投影到仓库本地的薄层，不是第二套 policy engine。
`agent install` 必须显式执行并记录 ownership。新的 Cursor 安装使用 provider
原生的 `.cursor/rules/ai-cockpit.mdc`。如果仓库已经有受管理的
`.cursor/rules/ai-cockpit.md`，升级时保持这个 legacy target，不重命名也不覆盖
用户文件。Runtime 不会自动安装 `AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、Cursor
规则，也不会修改全局 provider/MCP 配置。

生成的 managed section 与上文保持相同的 Contract-first、暂停、Summary、可见
Outcome 和 closure 语义。它只是 advisory discovery guidance；当前治理状态始终
以显式 Runtime 查询为准，provider prompt 不能授予权限。

有效历史验证证据只证明工作结果，不得抑制 Runtime 所拥有的普通清理绑定。
结果保证与精确的分支／worktree 清理身份是两个独立事实，必须都保留为可审计证据。

## 跨 checkout 的 closeout recovery

当可信的 archive、verification、provider 和 close evidence 只存在于同一逻辑 repository 的另一个
checkout，而当前 checkout 缺少本地投影时，先运行只读命令：
`work-item closeout-recovery-plan --repo <destination> --source-repo <source> --id <work-item>`。
它必须验证两个 checkout 的不同身份、Runtime repository identity、archived Contract、verification
evidence、close decision、finalization 链及 provider facts。remote URL 相同不能证明 repository identity。
对于历史 provider-bound Work Item，即使 archived Contract 的 `resourceContext` 为 `null`，仍要验证有效的
归档 resource context。

只有独立的 `work-item closeout-recover` 写入命令可以导入精确验证过的 evidence。plan 返回
`allowed: true` 不代表获得写权限；仍需要 Runtime 当前准入，以及针对确切 destination 的授权。写操作会锁定
destination Work Item，重新验证 source/destination 快照，不覆盖不同 bytes，逐文件原子安装 immutable
证据、记录 recovery receipt、检查最终投影，最后才安装 close decision 作为生命周期提交标记。检测到失败后，
保留每个已发布 canonical 路径，不以 unlink 回滚。close marker 之前可留下准确文件，Work Item 仍未关闭；
发布后的确认失败可能已有 committed 或 uncertain 结果，应重新查询 status，按相同不可变字节重试。
临时文件不是证明。这是可恢复的多文件操作，不是单一 filesystem transaction。

MCP 中使用只读 `work_item_closeout_recovery_plan`，只有显式写入时才用
`work_item_closeout_recover`。两者都需要 `workItemId` 和绝对路径 `sourceRepo`；MCP 绑定的 repository
就是 destination。通过 `tools/list` 确认 schema。linked worktree 和 independent clone 只有在 Runtime 验证
相同逻辑 repository identity 后才受支持。完成后核对 destination 的 lifecycle projection 与 source 相同，
并确认 source bytes 未改变。

## 旧 PR／MR 被替代后的收尾

目标仓库不限定 GitHub 或 main 分支。用真实替代记录和两份合同确认仓库、旧／新评审及已配置的开发基线。GitHub PR 和 GitLab MR 分别向各自的托管平台取证；平台或绑定不明时说明下一步，不写远端。

先用 `ai-cockpit work-item superseded-review-plan --repo . --id <旧工作项>` 看清单。后继工作项的开工和预检清单会提前显示同一份收尾计划，包括托管绑定或 Git 拉取远端未就绪的原因。CLI 和 MCP 也可从旧工作项的单项状态查看。加 `--observe` 只查看托管状态；`--close` 仍检查新工作项中本人绑定的 `close_superseded_review` 授权，且仓库及基线必须准确匹配。内置 GitHub 和 GitLab 适配器不能把已批准的准确 HEAD 作为关闭条件，因此不会发出关闭请求。需要关闭时，请到托管页面核对旧 PR／MR；处理后用 `--observe` 刷新状态。这个流程不合并、不重新打开、不删分支、不改历史记录。

关闭接口没有原子的提交校验。授权针对具体 PR／MR；运行前和运行后分别核对提交及状态。结果不明时，对同一对象用 `--observe` 复查；有试行记录就不重发。平台未适配或连接失败，不等于关闭成功。

开始 Work Item 时，CLI/MCP 共用的 `usageTracking` 指引提供可选的宿主无关上报方式。宿主可以用现有 usage record 命令或工具上报可归属到本 WI 的事件计数；不要把整段共享会话的累计量归给一个 WI。宿主不给计数时，Agent 可自愿以 `agent-estimate` 上报，并在证据中注明估算范围；看不到的字段保留 null。Outcome 单列估算，不混入上报总数。不扫描宿主私有日志，缺用量也不阻塞完工。

没有后继、明确撤回的审查用 `work-item withdrawn-review` 查看已归档审查和当前提交。GitHub 和 GitLab 关闭时不能原子校验 HEAD，Cockpit 不会发送仅授权给指定提交的撤回请求。如需撤回，在平台页面查看并关闭，再刷新计划。Cockpit 不删除分支或归档证据。
