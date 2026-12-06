---
author: AI Cockpit maintainers
title: "命令参考"
description: "当前 CLI 命令面及其修改或 evidence 边界。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - cli_commands
---

# 命令参考

Agent 可用 `ai-cockpit help --format json` 获取公开 CLI 目录；在末尾追加命令路径（如 `work-item status`）可只查询该命令。输出是一个带 `schemaVersion: 1` 的 JSON 对象，不需要仓库或网络。它说明命令参数，不代表当前调用者拥有执行权限。

<!-- AI_COCKPIT_PUBLIC_CLI:BEGIN -->
## 完整 CLI 目录

从当前 Clap 命令树生成；包括继承的全局参数与内建 help/version 参数。这里只列名称，具体语义请查询对应命令的 --help；help [COMMAND]... 使用相同的公开命令路径。

<details>
<summary>完整 CLI 目录</summary>

| 命令 | 参数名称 | 可见命令别名 |
| --- | --- | --- |
| `ai-cockpit` | `--task-caller`, `-V / --version`, `-h / --help` |  |
| `ai-cockpit inspect` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit preflight` | `--contract`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit observe` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit isolation-manifest` | `--check-containment-of`, `--mask-ancestors-of`, `--output`, `--paths-file`, `--root`, `--source-checkout-output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit attach` | `--development-base`, `--list-development-bases`, `--non-interactive`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit status` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit compatibility` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate plan` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate apply` | `--approved`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit start` | `--acceptance`, `--authority`, `--development-review`, `--goal`, `--id`, `--intent`, `--out-of-scope`, `--prepare`, `--repo`, `--required-evidence`, `--risk`, `--scenario-coverage`, `--scope`, `--source`, `--task-authorization`, `--task-caller`, `--verification`, `-h / --help` |  |
| `ai-cockpit checkpoint` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit finish` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive-historical` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit close` | `--actor`, `--authority-source`, `--decided-at`, `--evidence-ref`, `--human-decision`, `--id`, `--json`, `--language`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit verify` | `--archived-recovery`, `--args`, `--base-revision`, `--command`, `--fresh`, `--node`, `--plan-only`, `--repo`, `--stage`, `--task-caller`, `--timeout-seconds`, `--work-item`, `--workers`, `-h / --help` |  |
| `ai-cockpit gate` | `--base-revision`, `--contract`, `--repo`, `--report`, `--runner`, `--stage`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-report` | `--repo`, `--report`, `--route-receipt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-plan` | `--base`, `--contract`, `--head`, `--hosted-verification-orchestration`, `--hosted-verification-repository`, `--manifest`, `--profile`, `--receipt`, `--repo`, `--risk`, `--stage`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit local-gates` | `--base`, `--contract-gate-report`, `--contract`, `--expected-head`, `--final-candidate`, `--impact-receipt`, `--manifest`, `--profile`, `--repo`, `--report`, `--result`, `--risk`, `--route-receipt`, `--stage`, `--task-caller`, `--timeout-seconds`, `-h / --help` |  |
| `ai-cockpit impact-plan` | `--final-candidate`, `--manifest`, `--receipt`, `--repo`, `--route-receipt`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit release-plan` | `--input`, `--output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence bundle` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence bundle plan` | `--input`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence import` | `--metadata`, `--raw`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence observe` | `--metadata`, `--raw`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence list` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence list-observations` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence policy` | `--classification`, `--disposal-action`, `--expires-at`, `--persistence`, `--repo`, `--retention-days`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence purge-plan` | `--now-epoch-seconds`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit cognitive-benefit` | `--binary`, `--check`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit export` | `--actor`, `--cursor`, `--display-timezone`, `--event-type`, `--from`, `--limit`, `--output`, `--repo`, `--reported-model`, `--task-caller`, `--to`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit audit query` | `--actor`, `--cursor`, `--display-timezone`, `--event-type`, `--from`, `--limit`, `--repo`, `--reported-model`, `--task-caller`, `--to`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item new` | `--id`, `--mode`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item revalidate-amendment` | `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item amend` | `--id`, `--input`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item amendments` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item revalidate-archived` | `--actor`, `--authority-source`, `--evidence-ref`, `--id`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--successor`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item approach` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item outcome` | `--delivery`, `--display-timezone`, `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `--view`, `-h / --help` |  |
| `ai-cockpit work-item usage` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item usage import` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item usage record` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest plan` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest review` | `--manifest`, `--repo`, `--review`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest start` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest check` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest outcome` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest inspect` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest terminate` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest ledger` | `--manifest-digest`, `--repo`, `--task-caller`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item reconcile-artifacts` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item retire` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item superseded-review-plan` | `--close`, `--id`, `--observe`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item withdrawn-review` | `--apply`, `--confirm-url`, `--expected-head`, `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-plan` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-verify` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item ordinary-cleanup` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item process-cleanup` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-recovery` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-recovery-plan` | `--id`, `--merge-commit`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item legacy-closeout-source-plan` | `--id`, `--input`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item legacy-closeout-source-record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item closeout-recovery-plan` | `--id`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item closeout-recover` | `--id`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item status` | `--all`, `--authorization-request`, `--id`, `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item inspect` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item declare` | `--conflicts-with`, `--depends-on`, `--id`, `--parallelizable`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item validate` | `--id`, `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item controls` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item recover` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reopen` | `--delegated`, `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item scope-review` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reopen-delegate` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item recover-selected-successor-lineage` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item boundary` | `--file`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot acquire` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot release` | `--id`, `--lease-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot list` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination inspect` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination register` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination report-impact` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination publish-outcome` | `--generation`, `--id`, `--outcome-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination request-pause` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination pause-unknown-composition` | `--attempt`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination track-unknown-composition` | `--attempt`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination acknowledge` | `--repo`, `--request-id`, `--state`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination resume` | `--generation`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination recover` | `--consumer-generation`, `--consumer-work-item-id`, `--event-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination check-environment-drift` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination record-environment-drift` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item composition` | `--generation`, `--id`, `--input`, `--repo`, `--retry-attempt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit capability` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit capability show` | `--format`, `--language`, `--repo`, `--surface`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit diagnose` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit knowledge` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit knowledge query` | `--component`, `--repo`, `--state`, `--task-caller`, `--topic`, `--v2`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit profile` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit profile confirm` | `--args`, `--program`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit profile propose` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit mcp` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit doctor` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent first-start` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent gitlab-observe` | `--merge-request-iid`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent list` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent install` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent doctor` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent repair` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent detach` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |

</details>
<!-- AI_COCKPIT_PUBLIC_CLI:END -->

`work-item process-cleanup --repo <checkout> --id <wi>` 仅检查该 WI 的 Summary
进程记录，并向仍持有且能核实子进程身份的监督器请求有界终止与回收。数值 PID 和临时
邮箱名只用于关联记录，不能授权独立命令直接发信号。监督器失联、请求过期、终止失败
或身份无法确认时报告 Unknown；直接子进程已回收也不能证明所有后代已退出。当前保留
句柄的清理路径只在 macOS 建立，Linux 和 Windows 仍共享记录与 Unknown 语义。
在 macOS 上，正式命令成功仅覆盖本 WI 登记并持有、且已确认直接回收的进程。收据记录
`unmanagedDescendantsUnproved`，Outcome 明确提示未登记的逃逸后代未证明退出。受管理进程
身份或回收不明时仍为 Unknown，不能生成成功收据或可复用节点。


历史兼容必须显式且保持低 assurance。旧的共享主 worktree 记录可以使用
`historical.kind=shared_worktree_retained` 与 `assurance=historical_low`；它必须绑定主
repository worktree，并且仍需要人工 close 决定。没有 PR 的本地合并可以使用
`historical.kind=direct_merge_no_pr`、`pullRequest.number=0` 和
`historical://direct-merge/<mergeCommit>` URL，但必须绑定真实 merge commit、两个
parents、base revision、repository identity 与 authority。Runtime 会对照 Git 验证这些事实，
绝不会编造 PR。Readiness 会报告 `historicalDebt` 与 recovery action，同时保持 pending-close
fail-closed。

对于缺少 `historical` 字段的旧 receipt，Runtime 只有在
`provider=local`、Contract 与 receipt 完全一致、且两者 worktree 路径都解析到 Git 主
checkout，同时分支与干净 worktree 仍被保留时，才会只读推导
`shared_worktree_retained` 投影而不改写 receipt。结果会标记为
`historical_low`；外部 provider、linked worktree、缺少 context 或拓扑不明确时仍然
fail-closed。无法确定时请使用 `finalize-recovery-plan` 和显式 recovery receipt。

新的 Work Item 对成功合并的交付仍要求当前 finalization head 的 disposition 是
`deleted`。明确关闭但未合并的失败交付可以使用 `abandoned`，但 receipt 必须证明
branch 与 worktree 已删除，且唯一 failure code 是 `unmerged_pull_request`、没有
merge commit。`abandoned` 是失败终态记录，不是成功或已合并的治理投影。`retained`、
`blocked` 或 `unknown` 的 head 会在写入 close decision 前停止。唯一的窄兼容
例外是已经验证的历史 `shared_worktree_retained` 或 `direct_merge_no_pr` receipt：它可以
保留主 worktree，但必须是 `assurance=historical_low`、有明确人工授权且 Git 事实绑定到本
repository。该例外不适用于新 Work Item，也不会把历史 evidence 升级为 provider assurance。
对于旧 Runtime 已经产生的不可变记录，`work-item finalize` 允许在 close 后追加一条严格绑定的
deleted transition，作为有限的历史 reconciliation。该 transition 必须绑定已关闭 root
的路径和 digest，并作为 append-only cleanup observation 验证；它不会重写 close receipt。

`work-item finalize` 将首个 receipt 写入 `.ai/decisions/<id>.finalize.json`。普通 PR receipt 的 `pullRequest.baseRevision` 保持 provider 实际比较基线。没有 `contractBaseRevision` 的旧 receipt 仍必须等于归档 Contract 不可变的 `baseRevision`；新的 receipt 可以携带 `contractBaseRevision`，但该值必须等于 Contract base，因而允许 provider 比较基线不同。记录与 `finalize-verify` 都会拒绝缺失、错误或相互矛盾的 binding。窄范围的历史 `direct_merge_no_pr` 例外把 `pullRequest.baseRevision` 绑定到真实 merge commit 的第一 parent，并把不可变 Contract base 记录为 `historical.contractBaseRevision`；它不会使用 provider 的 `contractBaseRevision`，也不会提升历史 assurance。receipt 的 `contractDigest` 仍绑定准确的归档 Contract。`finalize-recovery-plan --merge-commit <sha>` 会推导历史记录的这两个值，因此 bundled historical merge 不需要修改事实或虚构 PR。归档前 rebase 要刷新 active Contract 绑定；归档后必须走 recovery，不能改写 receipt 或 archive。若该不可变链根已存在，typed transition envelope 必须绑定唯一 head 的 predecessor digest 与下一 sequence；Runtime 追加 `.finalize.<digest>.json`。`finalize-verify` 返回 `headPath`、`headDigest` 和 `sequence`，`close` 会绑定这些值。当 receipt commit 推进了全部对齐的 head 时，sequence-1 merge observation 还可以绑定 `governanceAppendRevision`。Runtime 要求祖先区间只有新增；除同一 Work Item 的普通 finalization receipt 外，唯一允许的 evidence 新增是完整的固定 schema 文件对 `.ai/evidence/<id>/quality-route-post-finalize.json` 与 `.ai/evidence/<id>/repository-gates-post-finalize.json`。每个路径必须是 `A`-only、`100644` regular blob，且其归档 Contract、PR revision、route digest、manifest、profile 与 passing gate 绑定必须一致。这对文件是 evidence 而非 authority，不能替代仍然必需的 finalization receipt 新增；也不会授权任意 evidence 路径或归档修改。

所有 repository 命令都接受显式 `--repo <path>`。产生记录或 decision 的命令在 stdout
保持 JSON。`finish`、`archive`、`close` 默认还会在 stderr 输出本地化的面向人交接；
其 `--json` 只抑制该 handoff。`work-item outcome` 默认在 stdout 输出本地化的面向人
交接结果；适配器应为当前对话语言传入 `--language en|zh|zh-CN|ja`，未传入时使用
locale fallback。需要稳定机器接口时使用 `--json`。失败或 unknown 不能算 pass。

| 分组 | 命令 | 边界 |
| --- | --- | --- |
| 只读 | `inspect`、`observe`、`status`、`compatibility`、`migrate plan`、`capability show`、`diagnose`、`doctor` | 读取 repository 状态或 evidence，不静默修复。 |
| 派生投影 | `knowledge query` | 仅通过显式查询物化或复用仓库本地 `.ai/knowledge/` 索引；报告 `projection.writeBoundary=repository-local-derived`，不会改变治理权威记录。 |
| 准备 | `attach`、`profile confirm`、`profile propose` | 创建/更新协议状态、确认 profile，或输出只读候选。 |
| 迁移 | `migrate apply --approved` | 只应用经过审查的 repository schema migration，并写入绑定 Runtime 的 migration receipt。 |
| 治理写入入口 | `preflight` | 评估 Contract 并持久化显式 preflight 投影。输入不变时重复调用幂等并返回 `changedPaths`；不完整或不确定的 Contract 为需人工确认的 yellow，不能越过 checkpoint。 |
| Work Item | `work-item new`、`start`、`status`、`checkpoint`、`finish`、`archive`、`close`、`validate`、`controls`、`amend`、`amendments`、`activation-recovery`、`revalidate-amendment`、`recover`、`revalidate-archived`、`finalize-recovery`、`closeout-recovery-plan`、`closeout-recover`、`legacy-closeout-source-plan`、`legacy-closeout-source-record` | `amend --request` 接受绑定当前 Contract digest 且带明确理由的 schema-aware 变更；`--input --reason` 保留为旧的追加型 adapter。历史查询只读。修订会使受影响 evidence 失效；应查询 `work-item status` 并按 Runtime 当前准入的下一动作继续（通常是 `run_preflight`，但并非固定）。跨 checkout 的 plan 只读；recovery 是独立的显式写入。 |
| 显式用量 | `work-item usage record --repo <path> --input <request.json>` | 仅在当前 Runtime 准入 `record_usage` 时追加严格的 `UsageRecordRequest`；同一请求重放幂等。provider/host 来源标签只是调用方声明，并非已验证遥测。`capability show --surface work-item-usage-record` 只读描述 CLI/MCP 参数。 |
| 材料审阅 | `work-item material-review plan --repo <path> --id <id>` / `work-item material-review record --repo <path> --id <id> --input <decision.json>` | `plan` 只读生成针对已提交且非 `.ai` 源码干净快照的规范请求，并显式保留扫描器 Unknown。对经过验证的 successor lineage，它还可显示 predecessor 曾审阅过的精确 Unknown 条目作为只读参考；不会豁免它们或满足当前请求，任何身份变化仍未解决。只有 Contract opt-in 与新鲜 Runtime 准入均允许时，`record` 才接受严格类型化决策并绑定不可变 sidecar 与 Summary 指针。审阅者身份是 self-declared，不是人的身份认证、provider/host 证明或发布批准，也不会把 Unknown 变成机器 Clean。Stage 1 尚无 opt-in，因此 Unknown 不可豁免。用 `capability show --surface work-item-material-review-plan` 与 `--surface work-item-material-review-record` 查看两种传输的参数。 |
| 并行 Work Item | `work-item boundary`、`work-item declare`、`work-item slot acquire|release|list` | 绑定 Contract 并行路径并管理 repository-local slot；unknown 时序列化。 |
| 跨 Work Item 协调 | `work-item coordination inspect|register|report-impact|publish-outcome|request-pause|acknowledge|resume|recover|check-environment-drift|record-environment-drift` | 检查和漂移查询只读；登记漂移是受影响动作前的显式持久化写入。 |
| Verification | `verify` | 执行有界命令、记录 evidence，并可绑定 Work Item。 |
| 外部 evidence | `evidence import`、`evidence list`、`evidence policy`、`evidence purge-plan` | 将精确 provider bytes 绑定到 Work Item，声明有界持久化策略，或生成确定性的非破坏性处置计划。 |
| Audit | `audit query`、`audit export`、`audit cognitive-benefit` | 查询或导出绑定 repository 的事件，或运行固定的 Rust cognitive-benefit 评估；均不授予发布权限。 |
| Adapter | `agent list/install/doctor/repair/detach`、`mcp` | 管理显式选择的 repository-local Agent adapter，或通过 stdio 提供 JSON-RPC；所有操作都绑定 `--repo`。 |

## Contract 修订与环境漂移

用 `work-item amend --request <request.json>` 提交当前类型化、绑定 digest 的修订，
用 `work-item amendments` 只读查询历史。CLI 与 MCP 各自接受的输入以当前命令帮助和
`tools/list` schema 为准，不要跨传输推断字段支持。声明的 caller 元数据不是宿主认证证明，
也不会记录人工 `confirm_review` 决定。

敏感修订使此前的 preflight 过期后，只有 Runtime 准入时才运行新的 `preflight`。该操作可以生成
绑定当前 repository、Work Item、Contract digest 和 repository snapshot 的待确认 review request。
如果有效的 recovery retry 仍在等待，且修订已将 preflight 重置为 `not_run`，也可通过该路径生成
request；retry 不能代替修订审阅。生成 request 不会记录人工决定，也不等于 `confirm_review`；
在记录匹配的身份绑定人工决定之前，verification 和执行仍会被阻止。

`work-item amend --repo <repo> --id <id> --request <request.json>` 接受
`ContractAmendmentRequest`：包含 `schemaVersion`、唯一的 `changeId`、当前
`expectedContractDigest`、非空变更理由 `reason` 和有序 `changes`。操作包括 `add`、`set`、
`clear`、`remove`、`replace`、`reorder`。未知或受保护路径会被拒绝，Runtime 会校验完整的新
Contract。digest 不匹配时明确冲突，不会自动 rebase；相同 request 和 `changeId` 重试会返回
原 receipt。`work-item amendments` 以只读方式查询追加式历史。

`check-environment-drift` 只读检查 Runtime 观察到的漂移。`record-environment-drift` 明确将
观察事件写入共享 repository state；输入只绑定 Work Item 与 generation，不接受调用方自报的
环境 digest。受影响动作前必须刷新 admission；无关动作只有在各自重新准入后才能继续。
恢复通过追加 resolution 完成，不删除旧事件。request-scoped observation ledger 不是跨进程事件总线。

## 跨 checkout 的 Work Item closeout recovery

`work-item closeout-recovery-plan --repo <destination> --source-repo <source> --id <work-item>`
是只读操作。它先确认 source 和 destination 是不同 checkout、但具有相同的 Runtime repository
identity，再验证 archived Contract、verification evidence、close decision 和 provider finalization
binding，并列出精确文件及 digest。即使 archived Contract 的 `resourceContext` 为 `null`，只要
Runtime 归档的 resource-context record 中存在 provider binding，也必须验证并报告该 binding。

`work-item closeout-recover` 接受相同参数，是单独的显式写入操作。它会重新验证 source 和
destination 状态，只导入已验证的 Work Item evidence，不修改 source bytes，拒绝冲突的 destination
文件，并最后写入 close decision。检测到竞态或写入失败时，保留所有已发布的规范路径供检查及同字节重试，
不通过删除已发布文件回滚。close marker 后的失败报告已提交或状态未知，必须重新读取 status。close decision 写入前进程
中断时，可能留下精确的 immutable 文件，但 Work Item 仍未关闭，重试可幂等续作。这不是多文件
filesystem transaction。`allowed: true` 不授予写入权限；还需要针对准确 destination 的最新
Runtime admission 和授权。

新恢复先写 `.ai/decisions/<id>.cross-checkout-closeout-origin.json`（schemaVersion1），
再写 `.ai/decisions/<id>.cross-checkout-closeout-recovery.json`（schemaVersion2）。origin 声明
必需收据的准确路径和版本，绑定 repository/WI、canonical Contract、source snapshot、
provider/Runtime、原 close 和完整原始 payload 清单；收据单向绑定实际 origin 摘要，没有循环
哈希或时间过期机制。必需证明缺失、格式错误、错绑或非普通文件时投影为 `archived`、blocking
和 `close_decision_invalid`；status 退出0不代表关闭成功。支持从同一已验证 source 重试恢复
缺失证明，不改历史字节。恢复后的 checkout 经校验可作为后续 source；destination 按自己的
已验证事实生成证明。

普通 close 和无 origin 的旧 v1 收据保留原校验及不可变重试语义，不自动迁移。旧唯一收据若
早已删除，无法反推来源；全部新来源证明也被删除后没有独立可信锚点，不声称检测任意证据
丢失。历史 `not_ready` 与 `historical_evidence_not_revalidated` 保持可见，恢复不重跑或提升历史验证。

不可变 close 指定的历史 provider head 继续保持绑定。旧 Retained close 之后，仅按既有
post-close reconciliation 规则允许追加下一条 Deleted transition：完整链、前驱、序号、
repository/WI/provider/resource/Contract、历史 Runtime 和实际清理后置条件都必须有效。
仅该解析验证通过的精确路径可作为原清单之外新增的适用 decision。若后续 source 在采集前已
存在清理 transition，其新 origin 必须将它纳入完整清单。原证据缺失或改写、分叉、无关新增
记录或不支持的 head 仍拒绝关闭投影。

MCP 提供对应的只读 `work_item_closeout_recovery_plan` 和显式写入
`work_item_closeout_recover`。两者都必须提供 `workItemId` 和绝对路径 `sourceRepo`；MCP server
绑定的 repository 就是 destination。调用前通过 `tools/list` 发现确切 schema。

MCP 提供 `work_item_amend`、`work_item_amendments` 和 `work_item_environment_drift`。
漂移工具区分只读 `action=check` 与显式写入 `action=record`。变更后的 Contract 携带受保护的 `requiredRuntimeCapabilities`；不支持所需能力的 Runtime 会在动作准入前被拒绝。调用前应检查 `tools/list` 的实际 schema。

## 旧 v1 来源的显式现时登记

此独立 opt-in 只适用于仍可完整读取的旧 v1 closeout。它追加当前登记人的 `explicit_attestation`，不认证旧 producer，不改原时间或字节，不重跑历史验证，也不自动迁移普通 close、v2 或未登记 v1。

```text
ai-cockpit work-item legacy-closeout-source-plan --repo <destination> --source-repo <absolute-independent-source> --id <id> --input <request.json>
ai-cockpit work-item legacy-closeout-source-record --repo <destination> --id <id> --input <exact-plan.json>
```

Plan 只读。Register 要求独立 Git common directory、相同逻辑 repository identity、完整源码字节已提交在完整 `sourceRevision`，以及 schemaVersion `1`、`operation: "register"`、`actor`、`authoritySource`、`reason` 和明确的 `sourceAccepted: true`。Record 是另行授权的写入，会复核观察、固定目录身份和 source。fresh Register 或 Extend plan 必须仍匹配执行 Runtime，且不超过 300 秒；受约束 resume 和准确 committed replay 无此 TTL。`recordedAt` 是只读模板的观察时刻，返回的 `publicationObservedAt` 是发布观察时刻。写入前应在两个 checkout 之外独立保留准确原始 plan、内嵌记录字节及摘要；重新计算一组自洽摘要不能替代原始绑定。

| operation | 输入及效果 |
| --- | --- |
| `register` | 完整固定 source 与当前声明；准备不可变 root requirement R 和 registration G。R 确定性包含准确 G 字节，并先发布。 |
| `resume` | `originalRegistrationBytes`、`originalRequirementRawDigest`；验证原历史及存留 root 或有效 extension 锚点，只补回原始 R/G。无需重新接受 source 或保留在线原 source。 |
| `extend` | 准确序列化的 typed `transitionBytes`，当前 `actor`、`authoritySource`、`reason`；先固定 extension E，再追加唯一合法 Retained→Deleted transition T。root 登记前已有的 Deleted 必须包含在原清单中。 |
| `resume_extension` | `originalExtensionBytes`、`originalExtensionRawDigest`；验证原 root、历史与追加条件后只恢复固定 E/T，不重新生成时间、actor 或 Runtime 元数据。 |

四种请求都拒绝其他操作的字段。已提交的准确重试先返回原结果，再考虑下一序号。普通 finalize 和显式 record 共用同 WI lock 保护的唯一写入核心。canonical 文件不覆盖；不同字节、非普通文件、依赖缺失、分叉、身份错误或资源仍在均 fail closed。ASCII 大小写别名保留证明义务；canonical 证明缺失、不可读或冲突时阻断，单独增加别名不使原本完整的 canonical 证明失效。raw 与 canonical 摘要是独立义务。

extension 证明不完整时，root 修复可返回 `state: "pending"`、`rootState: "committed"`；closed 与 scope 释放仍阻断，须另以原绑定修复 extension。发布后确认失败会报告 `commit_state_unknown`；保留全部 canonical 路径，查询 status，只按准确原始字节重试。不得以 rollback 删除已发布证明。

MCP 提供 `work_item_legacy_closeout_source_plan`（`workItemId`、可选绝对路径 `sourceRepo`、严格 `request`）及 `work_item_legacy_closeout_source_record`（`workItemId`、严格 `plan`），与 CLI 使用相同 repository 服务；先用 `tools/list` 发现嵌套 schema。选定清单上限 128 文件／4 MiB，输入及固定 plan 上限 8 MiB，MCP transport 行上限 16 MiB。依赖深度、重复工作、读文件和目录枚举均有有限预算；超限是错误，不是部分接受。

完整登记后可离线原 source checkout；显式外部依赖仍保留原可用性要求。格式错误的 canonical 名称及 ASCII 大小写别名仍保留证明义务。若某一登记代次的全部本地锚点一起丢失或回滚，没有独立可信 registry 就无法检测。也包括后续 extension 的 E 和 T 一起消失、较早 R/G 仍在的情形：该 root 不记得后来 extension。独立保存的 E 只有显式提交时才能提供这段历史，status 不自动发现外部副本。历史 `not_ready` 仍是历史事实。

## 重要选项

## MCP 工具使用

Agent 应按以下顺序发现能力：启动绑定仓库的 stdio 服务，调用
`initialize`，调用 `tools/list`，再按照 schema 描述的参数调用具体工具。每次
`tools/call` 都绑定到仓库；在执行任何仓库操作前，会拒绝未知字段、错误类型、缺失必填字段和相互冲突的别名。

| 工具 | 参数 | 常用调用 |
| --- | --- | --- |
| `status`、`work_item_list`、`repository_observe`、`capability_show` | `{}`；`capability_show` 还可选 `surface`、`format` 和 `language` 获取只读接口描述。 | 读取仓库事实或能力注册表。 |
| `gitlab_merge_observe` | `mergeRequestIid`（正整数） | 只读观察可信宿主绑定的 GitLab MR。未配置宿主时返回 `unknown`。 两条已绑定 MR 及其落地历史经验证后，宿主可报告同步源 ref 存在或在观察时不存在。判定不存在，须由同一认证身份确认对精确 ref 的完整可见性。该结果不能证明曾执行删除，也不授予终结权限。 |
| `work_item_get`、`work_item_outcome`、`work_item_validate` | 必须提供且只能提供一个 `workItemId`（或旧别名 `id`）；`work_item_outcome` 可选当前对话语言 `language`（`en`、`zh`、`zh-CN`、`ja`）及人类可读生命周期视图的 IANA `displayTimezone`。 | `{"workItemId":"WI-990003-example","displayTimezone":"Asia/Tokyo"}` |
| `work_item_status` | `{"all":true}`，或只提供一个 Work Item id。 | `{"all":true}` |
| `preflight` | 必填、相对仓库的 `contract` 路径。 | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `blockers`、`safe_actions` | 可选、相对仓库的 `contract` 路径。 | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `knowledge_query` | 可选 `topic`、`component`、`state`、`workItemId`。 | `{"topic":"verification"}` |
| `evidence_get` | `path`、`evidencePath`、`id` 三者只能提供一个。 | `{"id":"WI-990003-example"}` |
| `delegated_evidence_list` | 必填 `workItemId`。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_controls`、`work_item_recover` | 一个 Work Item id，加一个对象：分别为 `controls`/`input` 或 `receipt`/`input`。 | `{"workItemId":"WI-990003-example","controls":{...}}` |
| `work_item_usage_record` | 必填严格的 `request` 对象：仓库/Work Item 身份、来源事件与标签、计量单位、可为空的令牌数、证据引用及摘要。与 CLI 共用 Runtime 准入的 Rust 服务。 | `{"request":{"schemaVersion":1,"repositoryId":"sha256:<digest>","workItemId":"WI-990003-example","sourceEventId":"turn-1","sourceKind":"agent-declared","role":"implementer","phase":"implementation","unit":"turn","evidenceRef":".ai/evidence/source.json","evidenceDigest":"sha256:<digest>"}}` |
| `work_item_material_review_plan` | 只读生成 active Work Item 的规范请求，要求非 `.ai` 已提交源码干净；保留原始扫描器 Unknown。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_material_review_record` | 必填 `workItemId` 与严格类型化 `decision`；与 CLI 共用 Rust 服务，重新检查 Contract opt-in 和新鲜 Runtime 准入。`reviewerActor` 是 self-declared，不认证真实人员，也不授予 human/provider/release approval；Stage 1 尚无 opt-in。 | `{"workItemId":"WI-990003-example","decision":{"schemaVersion":1,"decision":"accept_permitted_unknowns","requestDigest":"sha256:<digest>","reviewerActor":"agent:Raydot","authoritySource":"user-delegation:<source>","assurance":"self_declared","evidenceRefs":[{"path":"docs/review.md","digest":"sha256:<digest>"}],"rationale":"已审阅精确的有界语法材料。","residualRisk":"有界扫描器对该语法仍不完整。"}}` |
| `audit_query` | 只读查询：精确 Work Item／模型／actor／事件过滤；`from` 包含、`to` 不包含，且只作用于 Runtime `recordedAt`。支持 1–100 条分页、cursor 和 IANA `displayTimezone`；未知时间与页内用量小计保持独立。 | `{"workItemId":"WI-990003-example","eventType":"work_item_started","limit":50,"displayTimezone":"Asia/Tokyo"}` |
| `work_item_closeout_recovery_plan`、`work_item_closeout_recover` | 两者都需要 `workItemId` 和绝对路径 `sourceRepo`；前者只读，后者显式地向 MCP 绑定的 destination checkout 写入已验证 evidence。 | `{"workItemId":"WI-990003-example","sourceRepo":"/absolute/path/to/source"}` |
| `verify` | 可选 `workItemId`、`command`、字符串数组 `args`、有限的 `timeoutSeconds` 和布尔值 `planOnly`；命令必须在 allowlist 中。 | `{"workItemId":"WI-990003-example","command":"cargo","args":["test","--locked","--workspace"],"timeoutSeconds":600,"planOnly":true}` |
| `work_item_parallel` | `action` 为 `inspect`/`acquire`/`release`/`list`；前三者需要 id，`release` 还需要 `leaseId`。 | `{"action":"inspect","workItemId":"WI-990003-example"}` |
| `work_item_amend`、`work_item_amendments` | 修订工具需要 `workItemId` 和严格 typed `request`；历史查询只需 `workItemId`，且只读。 | `{"workItemId":"WI-990003-example","request":{...}}` |
| `work_item_environment_drift` | 需要 `action=check|record`、`workItemId`、`generation`；check 只读，record 持久化观察到的漂移。 | `{"action":"check","workItemId":"WI-990003-example","generation":2}` |

需要面向人的结果时，请调用 `work_item_outcome`，并原样展示其文本内容，不要折叠。只有自动化才使用 `--json`；原始 `work_item_get` 数据不是面向人的交接结果。返回 `isError: true` 表示停止，而不是成功的空结果。MCP 不会配置宿主 Agent、自动发消息到聊天窗口，也不会臆造 intent、authority、acceptance 或 human decision；当结果为 yellow、red、unknown 或 not_ready 时，Agent/宿主必须停止并请求人工审查。

- `verify --command <program> --args <comma-separated>` 执行显式命令且总是 fresh；`--work-item <id>`
  记录该 Work Item 的 receipt，但检测到的 Cargo/npm 命令使用动态的 profile-authorized 路径，显式自定义命令仍总是 fresh。
- `verify --timeout-seconds <n>` 使用 `1..=900` 秒的有限 timeout。省略该参数保持
  `cargo test --package` 节点的有限默认值为 600 秒，其他命令仍为 300 秒；每个显式值都是 override，
  必须由 Contract 或 repository policy 提供有限的授权上限。
  超过 Runtime 上限的值会在 spawn 前拒绝。生效 timeout 会绑定到 plan、receipt、command digest 和 reuse identity；
  到期会 fail closed 并终止整个进程树。没有显式 `CARGO_TARGET_DIR` 时，Cargo 验证使用由规范化 checkout
  路径派生的 target 目录，linked worktree 不会共享测试二进制；显式指定的 target 仍优先。
- `verify --plan-only` 只解析路由并输出确定性的计划，不启动工程验证命令。对于 Cargo workspace，计划只执行一次
  metadata 查询，并将 `cargo test --locked --workspace` 分区为绑定身份的 package 节点；正式 receipt 保留源命令、workspace
  成员、metadata digest、退出状态、有界日志和耗时。
- CLI 与 MCP 的已执行 `verify` 结果会附带仅用于展示的 `diagnosticSummary`，按 severity、lint code 和根因消息分组，并给出出现次数与受影响节点 ID。摘要从有界 stderr 原始字节派生，使用有损 UTF-8 解码；逐节点结果及原始输出字节在 `executionRecords` 中保持不变，摘要不会写入严格类型化的持久化 verification receipt。
- `verify --archived-recovery --work-item <id> --stage pull_request` 是归档 Work Item 在审查后的集成变更使源码证据
  投影过期时使用的 append-only 恢复入口。它只运行一次新的、类型化且绑定覆盖清单的 Runtime 验证，并明确记录替代的
  `evidence_class_projection` 判断。归档 Contract、Summary、Outcome、Events 和历史 verification 字节不会被覆写；
  若恢复已有效或已有矛盾候选，会在启动工程命令前失败。若归档 Contract 本身发生变化，不得使用此入口，应使用
  `work-item revalidate-archived` 创建 successor。
- `work-item recover-selected-successor-lineage --repo <path> --id <root> --input <receipt.json>` 是针对已经选定的多段 successor lineage 的 append-only close recovery 入口。Receipt 必须列出每条相邻 predecessor/successor edge，并将每个节点的 archived Contract、Summary、Outcome、Events、verification、archive manifest、close、finalization head、provider PR identity 和明确的人类决定绑定到准确字节及当前 Runtime。它不会创建 successor，也不会改写历史记录；缺失、malformed、foreign、stale、digest 不匹配、分叉或歧义 lineage 必须 fail closed。有效 receipt 只能解除其覆盖的 archived 节点的 pending-close 投影。
- 不提供 `--command` 的 `verify` 会检测 Cargo 或 npm，并可能使用已确认 profile 做跨进程 reuse。只有当前
  repository、snapshot、profile、Runtime、command、scope、stage、runner、base、toolchain、dependency 和 policy
  identity 全部精确匹配时才允许 reuse；否则执行声明的命令并报告拒绝/升级原因。耗时或缓存状态绝不会跳过 required/protected node。
- `verify --workers <n>` 要求正数，默认值为 1。绑定 Work Item 的 `verify` 默认串行；在 Runtime 能核验逐节点依赖就绪和隔离输出之前，显式 `--workers >1` 会 fail closed。独立 CI job 在共享同一不可变 route/source identity、彼此无依赖、输出隔离且资源有界时仍可并行。Receipt 的生产者与消费者保持有序串行。
- `work-item boundary --repo <path> --id <id> --file <boundary.json>` 将可选的
  `concurrencyBoundary` 绑定到 Contract。四类路径和 `maxWorkers` 会被验证；后者是 slot 容量，
  不等于 `verify --workers`。
- `work-item slot acquire|release|list` 管理 `.ai/parallel/leases/` 下的独占 lease。lease 绑定
  repository 与 Work Item；缺失、格式错误、含糊或过期状态都会 fail closed，不存在全局 current Work Item。
- `start` 要求 `--id`、`--intent`、`--goal`；要得到 green governed flow 需要 `--authority authorized`。
- `start` 或 `work-item new` 之前，Runtime 会执行 repository-scoped 入口门禁。非 `.ai` 的工作区变更、detached HEAD、已发现的远端默认 ref 与当前 HEAD 不一致，或存在没有有效 close decision 的 archived Work Item，都会 fail closed；门禁不会改写 archived bytes。`work-item recover` 创建的 successor 是显式的同一修复链续接，不是独立的下一个 Work Item。它的 preflight 仍会检查 archived scope 关系：可证明不相交且有效的历史 scope 不会成为全局 blocker；重叠只有在同一 repository 绑定的 recovery decision 下才允许；格式错误、外部身份、过期、符号链接或摘要不匹配的历史仍 fail-closed。
- 同一入口门禁还会拒绝普通 Work Item 使用 repository primary worktree 或已知 default branch。请使用 feature branch 上的专用 linked worktree。没有明确远端 default base 的 linked worktree 会被拒绝，不会被当作 ready；没有 linked worktree 的本地 calibration repository 仍保持 `status: unknown`，直到配置了可发现的 base。
- `work-item new --repo <path> --id <id> --mode <mode>` 创建 `not_ready` 骨架，只填充 snapshot-derived facts，
  人类字段保持空值或 `unknown`；过渡期 `start` 复用同一 writer。repository-local 独占 reservation
  会让重复竞争 fail closed：同一 ID 只有一个请求成功，另一个失败；不同 repository 仍然相互独立。
- `start` 激活骨架时，会根据仓库事实选择默认 Cargo 验证命令：存在 `Cargo.lock` 时使用
  `cargo test --locked --workspace`；没有 lockfile 的 Cargo 仓库使用 `cargo test --workspace`；
  非 Cargo 仓库不会臆造 Cargo 命令，必须由所有者声明批准的检查。该选择是确定性的，不能替代
  人类拥有的 intent 或 acceptance。
- `work-item outcome --repo <path> --id <id>` 按已完成内容、问题、停止、风险、未知、决定、验证、影响和下一步的顺序输出面向人的结果。
  自动化请使用 `--json`。状态标记和语言规则见[面向人的 Outcome](outcome-report.zh-CN.md)。Work Item 完成后还会绑定类型化的
  `*.task-report.json`、面向人的 `*.task-report.md` 和 append-only 的 `*.events.jsonl`；它们是绑定 evidence 的投影，
  不是额外的 authority，也不能替代 Contract 或 verification receipt。
- `work-item outcome --display-timezone Asia/Tokyo` 给面向人的结果增加标明 IANA 时区的
  生命周期时间，显示值取各事件的 recordedAt。开始、完成、归档、关闭的 UTC 证据原件保持独立；
  缺失的终态和不可靠的墙钟历时保持未知。墙钟历时包含等待，进程 `elapsedMs` 使用单调时钟。
  默认输出及不可变的 `--delivery` 字节不变。
- `work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>` 为不可变的旧
  finalization receipt 记录一条 append-only、绑定当前 Runtime 的历史分类。输入必须绑定准确的
  predecessor digest、repository/Work Item/Contract base、当前 Runtime、actor、authority、reason
  和 timestamp。旧主 worktree receipt 使用 `historicalKind=shared_worktree_retained`；无 PR 的
  历史合并必须使用完整的 `historicalKind=direct_merge_no_pr` finalization receipt。如果没有
  canonical predecessor，该命令允许把 direct-merge receipt 作为第一条 canonical record，并执行
  与 `finalize` 相同的 archive、Contract、Git parents、repository 和当前 Runtime 校验；不会创建
  recovery 分类，也不会改写历史 bytes。只有在 receipt 仍绑定同一主 worktree 及 repository/base
  事实时，才允许解析 provisional legacy Contract context。其他 mismatch 会 fail-closed，并指出
  binding 类别（例如 `resourceContext.worktree` 或 `resourceContext.baseRevision`）。predecessor
  direct-merge receipt 也可以原样保留归档 Contract 的原始 local `resourceContext`；Runtime 将其视为
  历史声明，同时仍强制绑定 receipt 的 branch、worktree、base、真实 merge parents、repository identity
  与 `historical_low` assurance。plan 还会输出使用显式 historical provider/URL、与 receipt 身份一致的
  `resourceContext`，Agent 不需要猜测应提交哪种形式。predecessor 永不改写，recovery 记录本身也不能让 Work Item 变绿。
- `work-item finalize-recovery-plan --repo <path> --id <id>` 是只读的历史恢复发现入口。
  它输出不可变 predecessor 的路径/摘要、生成它的 Runtime identity、推导出的共享主 worktree
  disposition，以及仍需人工提供的字段。没有 canonical predecessor 时追加真实的
  `--merge-commit <sha>`；Runtime 会校验真实 parents，并输出确定性的 identity facts（repositoryId、
  当前 Runtime、merge commit、parents、base revision 和 zero-PR URL），以及包含
  `pullRequest.number=0` 与 `historical://direct-merge/<sha>` 的完整类型化 receipt 骨架。
  `pullRequest.baseRevision` 是真实 merge 第一 parent，`historical.contractBaseRevision`
  是归档 Contract base；这两个确定性事实都必须保留。同时输出 archived Contract digest/base
  和 provisional context。若 archived Contract 具有非 provisional 的 resource context，plan 还会填充
  receipt/operation ID、branch/worktree identity、base branch/remote、merged 的 before/after PR 状态，
  以及带有 `historical_resource_state_unknown` 的保守 `retained` 结果，不要求 Agent 重建这些协议字段。
  只有 `actor`、`authoritySource`、`reason` 和 `timestamp` 仍由人提供；context 不完整时，
  `humanInputRequired` 会明确列出缺失字段。该命令不写入 `.ai/decisions`，不会虚构 PR 号、authority
  或 human decision。
- 对于第一条 direct merge 记录，输出的 `suggestedReceipt` 是完整协议输入。只补充
  `humanInputRequired` 列出的字段后，可以原样传给 `work-item finalize-recovery`（显式历史入口）或
  `work-item finalize`（普通记录入口）。两个入口必须接受相同的身份绑定字节；如果 Runtime 拒绝了自己
  生成的计划输出，应将失败输入保留在 `.ai/` 之外并报告 Runtime 缺陷，不要重建 receipt 或虚构 PR。
- `migrate plan --repo <path>` 在 schema 已兼容时仍保持兼容，但会额外输出
  `historicalFinalization`。已有有效 close 绑定的旧 receipt 标记为
  `historical_verified`/`historical_low`；待恢复或不可读的记录标记为 `recovery_required` 或
  `invalid`，并给出安全 action。历史发现与 schema migration 分离，不会改写 predecessor bytes。
- `finish`、`archive`、`close` 保持 stdout 生命周期 JSON 不变，并默认在 stderr
  渲染同一份已校验的人类 Outcome；机器专用输出使用 `--json`。`finish` 被阻止时，
  CLI 先输出已持久化的红色或黄色 Outcome，再返回原有 nonzero 错误，绝不会把失败门禁
  转成成功。CLI 无法强制宿主 Agent 或 UI 打开/展开对话面板；宿主必须展示 stderr
  handoff，或用 `work-item outcome` 确定性重放。
- `archive` 和 `archive-historical` 始终准备完整 Outcome。如果
  `AI_COCKPIT_OUTCOME_HOST_PROGRAM` 指向宿主适配器可执行文件，CLI 会为每个分段发送
  JSON `assistant_message` 请求，适配器必须返回实际逐消息 receipt。未设置时明确报告
  `full_handoff_only`，宿主接受和展示均为未知。发送中断后可用
  `work-item outcome --delivery` 从身份绑定的进度记录重试同一归档交付，不会再次归档或验证。
- `work-item status --repo <path> --id <id>` 是只读命令，输出生命周期、治理状态、活动健康、事实计数、阻塞项、未知项、evidence 和 source digest；不会调度任务，也不会臆造百分比。
- `work-item inspect --repo <path> --id <id>` 是兼容性、implementation approach 和并行 slot 的只读投影。
  它在内存中计算 approach，不会创建或刷新 `.ai/work-items/active/<id>.approach.json`。只有明确需要
  repository-local approach artifact 时，才使用作为写入边界的 `work-item approach`。
- archived 但没有有效 close decision 的 Work Item 是生命周期阻塞项，不是已完成项。其 `safeActions` 会明确剩余收尾：绑定资源的项需要 `finalize_resources` 或 `cleanup_resources`、`record_finalization`、`finalize_verify`，然后执行 `close_after_cleanup`（已验证为 Deleted 时可执行 `close`）；没有外部资源的项需要 `close_after_review`。Agent 必须按这些 action 执行，在 predecessor close 或显式 recovery 前不得开始下一个 Work Item。
- 顶层 `status` 还输出确定性的 `readiness` 对象。只有在命名分支干净、HEAD 与唯一发现的远端默认 revision 完全一致、没有 active Work Item 且没有等待 close 的 archived Work Item 时，`readyOnBase` 才能为 `true`。远端元数据缺失或含糊时为 `state: unknown`，绝不输出 green；`blocked` 会列出精确阻塞原因，`unclosedArchivedWorkItems` 会列出需要 close 或显式 recovery 的记录。
- `work-item status --repo <path> --all --json` 按稳定 ID 顺序聚合 active 与 archived Work Item，输出固定的
  green/yellow/red/unknown 计数、成员 diagnostics/digest、当前 repository snapshot digest 与确定性的 index digest。
  格式错误或 foreign 的成员会成为显式 unknown entry，其他成员仍然可见。这个动态 counterpart 不会写入
  `.ai/cockpit/work-items/index.json` 或逐项 status 文件；MCP 使用 `work_item_status` 和 `{"all": true}`。
- `capability show --repo <path>` 输出绑定 Runtime identity 与 repository 的 registry。观察到的技术能力、profile
  confirmation、repository binding、adopter acceptance 与 external ownership 是不同状态；仅有文件不能证明
  `adopter_accepted`，缺失、格式错误、过期或 foreign 输入保持 unknown。MCP 使用 `capability_show`。
- Outcome 试点的只读接口事实可以在 `capability show` 上增加 `--surface work-item-outcome` 获取。以下生成区域来自
  Runtime 协议投影；它只描述解析和线协议结构，不授予权限，也不代表生命周期已就绪。

使用 `cargo run --locked --offline -p cockpit-cli --bin cockpit-interface-references -- --repo <path> --write`
只刷新标记区域；文档门禁使用无副作用的 `--check` 模式。

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-outcome -->
### 接口事实: `work-item-outcome`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `delivery` | `boolean` | `no` | `false` | `—` | `—` |
| `json` | `boolean` | `no` | `false` | `—` | `—` |
| `view` | `enum` | `no` | `summary` | `summary | full` | `—` |
| `language` | `enum` | `no` | `—` | `en | zh | zh-CN | ja` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `id` |
| `language` | `enum` | `no` | `—` | `en | zh | zh-CN | ja` | `—` |
| `view` | `enum` | `no` | `summary` | `summary | full` | `—` |
| `displayTimezone` | `string` | `no` | `—` | `—` | `—` |
| `delivery` | `boolean` | `no` | `false` | `—` | `—` |
| `deliveryProgress` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-outcome -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-record -->
### 接口事实: `work-item-usage-record`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `request` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-usage-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-import -->
### 接口事实: `work-item-usage-import`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `request` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-usage-import -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-plan -->
### 接口事实: `work-item-material-review-plan`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-plan -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-record -->
### 接口事实: `work-item-material-review-record`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |
| `decision` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-query -->
### 接口事实: `audit-query`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `work-item-id` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reported-model` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `event-type` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `—` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reportedModel` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `eventType` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `50` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `displayTimezone` | `string` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END audit-query -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-export -->
### 接口事实: `audit-export`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `work-item-id` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reported-model` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `event-type` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `—` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |
| `output` | `string` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END audit-export -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN evidence-bundle-plan -->
### 接口事实: `evidence-bundle-plan`

- Schema: `v1`
- Runtime: `2.0.0`
- 参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。

#### `cli` · 传输: `argv`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |
| `work-item` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · 传输: `json-rpc`

| 参数 | 类型 | 必填 | 默认 | 枚举 | 别名 |
| --- | --- | --- | --- | --- | --- |
| `input` | `string` | `yes` | `—` | `—` | `—` |
| `workItemId` | `string` | `no` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END evidence-bundle-plan -->

- 重复执行 `observe`、`capability show`、顶层 `status` 和单项/全量 Work Item status，不会写入 tracked
  repository bytes 或 observer cache。
- `work-item validate --repo <path> --id <id> [--json]` 只读统一检查 Contract/Summary 的 scenario coverage、stable acceptance evidence、intent alignment 和可选最终维度 receipt。
  `work-item controls --repo <path> --id <id> --input <json>` 只记录显式提供的 projection 字段（包括 `evidenceClasses` 和绑定 identity 的 `decisionEvidence` review receipt），不能改变生命周期状态、Contract facts 或 verification receipt。
  `evidenceClasses` 用于明确映射 Contract 中每个非内置 evidence class：每项必须绑定当前 Contract digest、普通且非符号链接的仓库文件、locator、`passed` 状态和文件 SHA-256。缺失、修改、格式错误或 foreign evidence 会被拒绝或标记为 stale；仅将 scenario 标记为 verified 不能满足自定义 evidence class。
  可显式声明 `governanceProfile.evidenceClassStages`：`{"schemaVersion":1,"classes":[{"class":"adopter","requiredFrom":"finish"}]}`，只延后列出的已声明自定义类。`requiredFrom:"verification"` 及未列出的类仍是执行前置条件。typed amendment 自动添加受保护的 `evidence-class-stages` capability，旧 Runtime 必须拒绝该 Contract。仅在 `implementation_active` 或 `checkpointed` 状态下，尚未取得的 finish-only 项从 `evidenceClasses` 省略；不得填空 evidence 或 `unverified` 占位项。所有已提供项仍须通过原有 identity、文件、digest 与 passed 检查。未知状态、终态标记、`finish_ready` 以及 finish/archive/close 均保持完整证据要求；未验证场景仍如实保留，此声明或源码验证不会将它们升级为通过。
  `record_governance_controls` 是 active Work Item 上由 Runtime 准入的写入动作。验证已通过但必需控制项仍缺证据时，status 会撤销 `finish` 准入并推荐记录缺失证据；写入后重新查询 status 获取下一动作。
- `work-item recover --repo <path> --id <id> --input <receipt.json>` 记录绑定 identity 的 `retry`、`successor` 或 `supersede` decision。`supersede` 要求已经绑定的 successor Work Item，并把 predecessor 归档为明确的历史 `superseded` 状态；原始 bytes 不会改写。receipt 必须绑定 predecessor 的 Contract、Summary、Outcome 以及存在时的 event digest，并绑定当前 Runtime identity。既有 receipt 永不覆盖，后续 decision 使用 digest 后缀文件；recovery receipt 不会让 verification 自动变绿，也不会静默重写 predecessor。被替代的 predecessor 不是当前成功或失败，后续工作由 successor 负责。Outcome 与 archive consumer 会重验每个 current candidate 的 regular-file/文件名边界、repository 和当前 Runtime identity、predecessor digest、时间戳、decision shape 与 successor Contract 绑定。invalid 或 ambiguous candidate 以 `recovery_decision_invalid` 失败关闭；历史 archive bytes 与投影保持不可变。当 retry 的 predecessor digest 在新鲜归档的 Contract/Summary/Outcome/Events 中不再匹配时，它属于已消费历史，静态门禁会投影真正的 finalization 路径，不会虚构 recovered 终态；仍然匹配且 blocked 的 retry 继续 fail closed。
- `work-item reopen --repo <path> --id <id> --input <decision.json>` 把尚未进入默认分支、且没有 provider Release 的已归档 Work Item 退回到可修正的 `checkpointed` 状态，并应用有审计记录的 `retry` recovery。人工 decision 必须绑定 archive manifest digest、失败证据（https URL 或仓库文件）、`releaseTag`。Runtime 自己通过只读 `gh api` 查询 GitHub 的真实默认分支及其 commit（必须与本地 `origin/<default>` 一致）、该 tag 的 Release（仅 HTTP 404 视为不存在）以及远端 tag；tag 必须在本地与 GitHub 上都指向本 Work Item 的 finish commit。网络、权限或其他查询失败视为未知并停止、actor、authority、reason、resume condition 和当前 Runtime。归档 bytes 原样复制到 `.ai/work-items/archive-history/<id>/<sequence>/`，永不覆盖，并新增 `.ai/decisions/<id>.reopen.<digest>.json` receipt。已 close、retire、finalize、supersede 或已合并到默认分支的归档会被拒绝，不会触碰任何 tag，原 verification 在重新执行前保持 stale。 触发原因 `required_runtime_repair` 用于在未发布的候选发布之前必须修复的新要求或 Runtime 缺陷：它需要 `.ai/evidence/<id>` 下的仓库证据文件（至少 80 字节）说明要求及其来源，仅给出 URL 会被拒绝，且任何委任都不覆盖它。
- `work-item reopen-delegate --repo <path> --id <id> --input <delegation.json>` 记录一次人工授权（actor、authority、reason、decidedAt、`releaseTag`、`triggers: [hosted_ci_failure]`、`maxReopens` 1-5、14 天内的 `expiresAt`），保存为不可变的 `<id>.reopen-delegation.<digest>.json`。它永远不覆盖范围修订、tag、Release 或权限变化。随后 `work-item reopen --repo <path> --id <id> --delegated` 无需手写文件即可在该授权下决定：Runtime 要求恰有一份有效、未过期且次数未用完的授权；HEAD 提交对应的托管 CI 执行必须全部完成且至少一次失败（缺失、未知、进行中或全部通过都会停止）；归档已提交到 HEAD；并与人工决定一样核验 GitHub 观察结果。回执记录 actor `runtime:delegated-reopen`、授权路径与 digest、真人授权者以及失败的 CI 地址。没有有效授权时仍需要人工决定。
- `work-item scope-review --repo <path> --id <id>` 在常设授权下为普通的、仅增加范围的 Contract 修订记录计划审阅，不再需要手填文件。授权（`work-item reopen-delegate`）可携带 `scopeReview` 授予项：`allowedScopePatterns`（1-20 个模式；不得是 `**`、`.ai/**`、`.github/**` 或不安全路径）、`maxPathsPerAmendment`（1-20）、`maxReviews`（1-10）；此时 `triggers` 可以为空。Runtime 只审阅这样的修订：每项变更都只是在授予模式内增加具体路径（外加 Runtime 自己添加的 capability 声明），preflight 为最新且非红色，次数未用完。其他字段、glob、授予范围之外的路径或与 out-of-scope 重叠的情况仍由真人处理。审阅以来源 `runtime:delegated-scope-review`、授权路径与 digest 以及真人授权者记录；它只是对计划的审阅，绝不是检查已通过的证据。
- `work-item revalidate-archived --repo <path> --id <predecessor> --successor <id> --reason <text> --actor <id> --authority-source <source> --resume-condition <text> [--evidence-ref <ref>] [--policy-ref <ref>]` 是归档后 Contract 经审查修订时的正式 append-only 重验证入口。它校验当前 archive manifest，保留并以 digest 绑定历史 verification evidence，并在 predecessor 仍 pending close 时创建 `not_ready` successor。Successor 必须独立完成 start、verification、archive、finalization 和显式 close，之后 predecessor 才能 close。该命令不会改写 predecessor Contract、archive、Outcome、Events 或 verification evidence；malformed、foreign、stale 或 contradictory 历史会 fail closed。
- 如果 predecessor 已有由旧 Runtime 产生且有效的 Provider PR finalization 收据，已终态的 Contract-amendment successor 也是受支持的跨版本关闭路径。Successor 的当前 verification、finalization 和人工 close 全部绑定后，predecessor `close` 会写入 `historicalRevalidation`，标记 `assurance=historical_low`，并绑定旧收据的精确路径、摘要和序号。旧收据字节保持不可变并保留 Provider/PR 身份，绝不会被重新分类为 `direct_merge_no_pr`。Successor 未解决，或 archive、Contract、evidence、receipt、lineage 任一绑定 malformed、foreign、stale 或 contradictory 时，当前 Runtime 身份校验仍然 fail closed。
- `profile propose --repo <path>` 只读输出 `candidate`/`proposed` amendment，不会应用 profile baseline 修改。
- `agent list --repo <path>` 是只读操作；`agent install` 是唯一正常的 adapter 写入口，必须指定
  `--provider`（`auto` 只有在恰好一个无歧义安全 surface 时可用；`AGENTS.md` 默认选择 Codex）。`agent doctor --repo <path> --json`
  返回严格状态报告，并使用 0（verified）、1（degraded）、2（配置错误）、3（需要人工介入）退出码。
  如果 managed section 或 ownership record 被修改，`repair` 和 `detach` 会 fail closed；任何命令都不会写入全局 Agent/MCP 配置。
- `preflight --contract` 通常指向 `start` 生成的 `.ai/work-items/active/<id>.contract.json`。
- `inspect`、`status`、`doctor` 和 `work-item outcome` 是只读查询。`preflight` 是显式治理写入入口：持久化评估结果/投影，通过 `changedPaths` 返回实际变更路径；相同输入没有写入时返回空列表。它不会运行验证或修复。
- `work-item new` 生成的骨架状态是 `not_ready`。对它执行 `preflight` 会有意返回
  `yellow` 与 `reviewState: needs_human_confirmation`；补齐人工字段后必须重新 preflight 才能 checkpoint。
- `close --human-decision approved|confirmed|rejected` 是 human decision 记录，不是 verification evidence。
  Runtime 只接受规范 token：`approved`、`confirmed`、`rejected`、`superseded`、
  `superseded_failed_delivery`；自由说明必须放在 `--reason`。`approved` 和显式的
  `confirmed` 是正向终态决定；`rejected` 不能把 Work Item 晋级为已实现，两个
  `superseded` token 只用于明确的历史或放弃交付 close 路径。
- `evidence import --repo <path> --work-item <id> --metadata <metadata.json>
  --raw <provider-output>` 会用精确 raw bytes 的 digest 校验严格的
  `DelegatedEvidence` metadata，并在 `.ai/evidence/external/` 写入绑定
  repository/Work Item 的 receipt。`evidence list` 会重新验证这些 receipt；过期或撤销的
  provider claim 不会因此变成 authority。
- `evidence policy --repo <path> --work-item <id> --classification <value>
  --persistence <value> --retention-days <n>|--expires-at <timestamp>
  --disposal-action <action>` 写入严格 retention policy。`secret_prohibited`
  禁止 `full_capture` 和 `redacted_capture`；`digest_only` 不保存命令原始输出；
  `no_persistence` 在无法保存 completion evidence 时 fail closed。`evidence
  purge-plan --repo <path>` 只输出稳定的处置计划，不会自行删除 evidence。
- `audit export --repo <path> [--output <file>]` 输出稳定的 `AuditEvent`，包含 event ID、主题 digest、
  repository/Work Item identity 和 Runtime identity。manifest 会设置 `externalRetentionRequired: true`；
  输出文件幂等，只是交给 SIEM、WORM、S3 Object Lock 或其他外部保留方的 handoff。
- `audit query --repo <path> [--work-item-id <id>] [--from <RFC3339>] [--to <RFC3339>]
  [--reported-model <model>] [--actor <actor>] [--event-type <type>]
  [--limit <1..100>] [--cursor <cursor>] [--display-timezone <IANA>]` 输出只读类型化分页。
  时间边界只过滤 Runtime `recordedAt`，不从其他时间推断；来源变化使 cursor 返回 `stale_cursor`。
  `capability show --surface audit-query` 描述 CLI/MCP 参数。
- 给 `audit export` 增加任一查询过滤参数时，它使用同一分页结构；无过滤调用仍输出 v1 manifest。
  显式 `--output` 对旧版接受相同字节，对筛选导出接受相同来源快照和分页；已有文件保持原字节，不同结果被拒绝。
  `capability show --surface audit-export` 描述 CLI 参数。
- `audit cognitive-benefit --repo <path> [--binary <path>] [--check]` 用 Rust 执行固定的七案例评估。
  `--check` 不改写评估产物；不指定时，在所选仓库的 `.ai/evidence/` 写入 JSON，
  在 `.ai/evidence/external/` 写入 Markdown。显式 `--binary` 必须指向存在且可执行的文件；
  无效选择会明确失败，不回退到其他 Runtime、不隐式调用 Cargo 构建，也不写入评估产物。
  不存在的文件及 Unix 上无执行权限的文件会在评估前被拒绝；其他启动失败在调用所选文件时报告。
  这是与旧 Python evaluator 回退行为的一项刻意安全差异；有效显式 binary 的输出仍须等价。
  Python 仅保留为等价性测试的 oracle，不再是仓库 gate；这里不声称已有参与者研究或测得认知收益。
- Task Outcome report 使用严格类型化 JSON。每条 claim 在可用时都绑定 evidence reference；明确标记的 inference 不能当作已验证事实。
  event stream 在 Work Item finish 时 append-only，并校验 repository/Work Item identity、顺序、安全 detail 内容和 evidence reference 边界。
  archive manifest 绑定 event stream 与 report JSON/Markdown digest；close receipt 会包含最终 report 及其 digest。
- 如需可审计决定，请增加 `--actor`、`--authority-source`、`--reason`、`--decided-at`，并可重复提供
  `--evidence-ref`、`--policy-ref`、`--resume-condition`。结果的 `structuredDecision` 写入
  `.ai/decisions/<id>.close.json`；旧 flag 仍保持显式，并以可见的 `legacy-cli` provenance 记录。
- `compatibility --repo <path>` 报告安装的 Runtime 与 attached repository schema 的
  `COMPATIBLE`、`MIGRATION_REQUIRED` 或 `INCOMPATIBLE`。`migrate plan` 是只读操作；
  `migrate apply` 没有 `--approved` 就拒绝写入，也不会重写 Work Item、evidence、decision、
  knowledge 或 archive history。
- 当 attached protocol files 完整存在时，有状态治理命令必须先得到 `COMPATIBLE`；
  `MIGRATION_REQUIRED` 和 `INCOMPATIBLE` 会在创建新 Work Item、生命周期 record、verification evidence、
  profile/adapter 写入或受治理 MCP 操作前 fail closed。迁移审查所需的只读诊断仍可用。

## Verification 前的 projection 与失败恢复

如果 repository 声明了三语 reference-parity convention，必须在 `preflight` 和
`checkpoint` 之前，为新 Work Item 在 `docs/work-items/` 创建三份 regular、非 symlink 页面，
并在三个 `docs/reference/reference-parity*` ledger 中各写入且只写入一行。每个 prearchive 页面必须声明
`status: in_progress`、匹配的 `workItemId` 和 `lastVerifiedBy`；terminal 字段只能由 close 后的 promotion 写入。
Runtime 会在 `preflight`、启动 project verification 进程之前，以及写入 close decision 之前检查这一条件。
缺失或格式错误的页面/行会报告准确路径和原因，并且不会启动昂贵的 project process；没有该 convention 的
repository 继续使用通用生命周期。

一次失败本身不授权创建 successor。只要同一根因仍在当前 Contract 的 scope、authority 和 base 内，
就保留本次尝试，在当前 Work Item 中修复：amend/revalidate Contract 后使用有绑定的 `retry`。
只有 scope、authority 或 base 真正不同、变更独立、无法安全在当前范围修复、失败交付必须重新交付，
或人明确指示时才创建 successor。如果无法分类，暂停并请求人决定；不能仅为绕过当前生命周期成本而
新建 Work Item。Successor 必须通过带 predecessor 绑定的 `work-item recover` 创建，不能用裸 `start`。

## Close 后的文档提升

结构化 `close` 后运行：

```text
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> <id> --promote
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> --check-all
```

第一条命令先验证准确 regular archive Contract 及其 raw digest、passing verification
receipt、唯一线性 finalization chain、sequence-2 `deleted` head、已合并 provider identity
与 approved close bindings，然后才更新受控文档字段。写入目标仅限 `status`、
`lastVerifiedBy`、四个 `terminal*` frontmatter 字段以及三语准确 parity 行。第二条命令是
必需的 quality/terminal-CI 模式，绝不写入。missing、foreign、ambiguous、malformed、
symlinked、mismatched 或 stale 输入都 fail closed。这些 repository helper commands
不表示 Runtime Core 会自动编辑文档。

## Contract/Summary 控制验证

repository library 提供 `validate_work_item_governance_controls`，供
Agent/MCP adapter 使用一个稳定报告同时检查 scenario coverage、acceptance
evidence、intent alignment 和可选的最终维度 receipt。验证器是只读的；缺失
字段只会报告 `blocked` 或 `unknown`，不会自动补全。最终 receipt 使用参考源
完整的 20 个维度；`fourPillarProjection` 是明确命名的可选展示视图，`4D`
不是协议字段。
当 adapter 提供当前 Runtime context 时，验证器还会要求 `runtimeVersion` 和
`runtimeDigest` 匹配；独立 value helper 只保证非空及带版本的 digest 格式。

## Runtime identity

`inspect`、`doctor`、MCP `initialize` 和 verification evidence 会提供 runtime version、runtime digest、
protocol version。`ai-cockpit --version` 只输出简短的 executable version。

## Release 验收边界

Linux 和 macOS 使用预构建的维护者命令 `cockpit-release adopter-acceptance`。
Windows 本地盘使用 `cockpit-release.exe adopter-acceptance`，目标为 `x86_64-pc-windows-msvc`。
原生入口在 `cleanup.json` 中写入带类型标记的目录身份。Ctrl+C 和 Ctrl+Break 请求中断，进入失败记录和清理检查点。
带 Win32 标记的失败回执须从原输出目录续跑。本版本无法续跑使用数字设备号和 inode
身份的清理回执。请保留原回执和输出目录；若回执由旧版本生成，请使用该版本原有的
Git Bash 安装验收程序和工具。Windows 原生新运行可同时传入 `--unc-source-repo <UNC 检出>` 和 `--source-repo <本地检出>`。两个检出的提交和工作树内容必须一致。安装只用本地检出，原始共享未变化的证据记录在 `isolation.json#originalUncSource`。单 UNC 检出的新运行可用 `--source-repo <UNC 检出>`。原生命令在本地盘暂存自包含 Git 检出，保留暂存、已修改和未跟踪的普通文件，随验收临时目录一起清理。自动暂存要求普通 `.git` 目录，拒绝链接和外部 Git 对象库。原生命令拒绝超出此范围的 UNC 目录布局。
验收程序下载并固定公开
Release binary，在隔离目录中执行 adopter lifecycle，并生成 `acceptance.json` 与 `SHA256SUMS`。不得用 workspace
build 或本地 target binary 替代；验收失败也不会改变已发布 Release truth。

其中的 lifecycle 必须完整执行：verification 之前先运行 `finalize-plan`，普通归档 Work Item 必须通过
`finalize` 与 `finalize-verify`，并确认 head 为 `deleted`，然后才能用结构化决定执行 `close`。历史
shared-worktree 或 direct-merge receipt 在 Git 事实验证后可以使用文档规定的低 assurance retained
例外；retained 不能授权新的 Work Item close。

验收 receipt 还会为每个隔离 root 保存带类型的 before/after manifest。`HOME` 与 `XDG_CONFIG_HOME` 的
`allowedPrefixes` 必须为空且保持不变；只有 `TMPDIR` 与 `CARGO_HOME` 允许 Runtime 写入，且 allowlist 明确限制为
`<TMPDIR>/**` 与 `<CARGO_HOME>/**`。清理状态记录在 `cleanup.json` 以及 `cleanupState`/`cleanupError` 中；清理失败
会使验收失败，但不会撤销或改写已发布 Release truth。

Runtime 在 Work Item 进入 `finish_ready` 后会拒绝 `finalize-plan`；应在
verification 之前绑定 resource context，避免晚绑定使已记录的验证周期失效。处于 checkpointed 的 Work Item
仍可在 verification 前绑定 provisional context，作为显式恢复/准备步骤。`pending:<stable-reference>` 哨兵值与
`unknown` 一样属于 provisional；它不是已绑定的 provider 资源，必须在 `finish` 或 `archive` 前替换为真实资源上下文。

如果有效 Work Item 在绑定已评审资源前就完成了归档，Runtime-aware 入口也支持一次有界修复：
它会先校验不可变 Contract 和 archive manifest，再追加 digest 绑定的
`.ai/decisions/<work-item>.resource-context.json`。它不会重写归档字节；相同 context 重放是幂等的，
且该记录本身不会授权 `finalize`、清理或 `close`。

`cockpit-final-replacement-acceptance --source <checkout> --repo <repository>`
将已安装 Runtime 的身份、conformance 结果和 Git 跟踪路径的无复制检查记录到
`acceptance.json` 和 `SHA256SUMS`。它不配置外部参考语料。

## Activation 连续性与当下基线恢复

存在 amendment 日志的原生 `not_ready` 激活会为精确 A/B Contract、owner、Runtime、journal 和观察写入 typed prepared/committed 过渡。该边界只允许改变 `state`、`baseRevision`、`repositorySnapshotDigest`；其他人工计划字段必须先 amend。即使当前 Contract 已审阅，缺失、部分、外来或不匹配证据仍 fail closed。

符合有限条件的历史缺口使用独立显式元数据入口：

```sh
ai-cockpit work-item activation-recovery plan --repo <repository> --id <work-item>
ai-cockpit work-item activation-recovery record --repo <repository> --id <work-item> --input <decision.json>
```

Plan 只读。确定性请求枚举有限差异（适用时仅精确 legacy CSV 拆分）、当前 Contract/Summary/HEAD/owner/registration、原生环境与源码快照、原始证据 digest、checkpoint/start 锚点及保留未知。请求变化后必须重新审阅。缺失锚点、额外计划变更、checkpoint 后缺口和 pending 事务不能取得恢复许可。

只有实际授权真人针对完整请求给出 `accept_present_baseline` 后，才将真实响应保存在 `.ai/evidence/<work-item>/` 下的严格 source JSON。字段为 `schemaVersion: 1`、`kind: "human_activation_recovery_response_source"`、`requestDigest`、`response`、`humanActor`、`respondedAt`、`provenance`；provenance 指向实际请求/回复或原始记录，禁止编造回复或复用历史审阅。decision 输入精确要求 `schemaVersion: 1`、`decisionId: "activation-present-baseline-review"`、`response: "accept_present_baseline"`、`requestDigest`、`humanActor`、`recorderActor`、`assurance: "self_declared"`、`authoritySourcePath`、`authoritySourceDigest`、`respondedAt`、`reason`。source digest 是原始文件字节的 SHA-256；actor、响应、请求及时间必须一致，未知字段拒绝。

Record 在原生锁内复查 currentness，并追加独立的当下阶段证据。它不改写旧收据、不证明历史 A→B 合法、不授予业务权限，也不批准当前 Contract C。`historicalTransitionAuthentication` 保持 `unknown`，`businessAuthorityGranted` 保持 `false`，`freshContractReviewRequired` 保持 `true`。只有新的 preflight 及另行完成的当前 Contract 审阅才能恢复普通 admission。actor 标签与自报 assurance 不是身份认证；保留 source 原字节及每个部分或失败阶段。

MCP 通过同一服务提供 `work_item_activation_recovery_plan`（`workItemId`）及 `work_item_activation_recovery_record`（`workItemId`、严格 `decision`），增加两项后精确工具数为 35。不支持的旧入口及 raw governance-controls 调用不能提供恢复授权。


## 完整起项与显式受托开发审阅

CLI `start --scenario-coverage <json-file>` 接收既有 typed
`ScenarioCoverageEntry` 数组；MCP `work_item_start.scenarioCoverage` 使用同一类型及仓库校验。
初始场景必须未验证、证据为空，在首次 preflight 前保存。无效输入不创建生命周期记录；省略选项保持旧形状。

CLI `start --development-review <json-file>` 或 MCP `developmentReview` 显式选择工作项策略，
保存于 `governanceProfile.developmentReview`。默认仍严格；包含该选择的精确基线仍须正式原生所有者审阅。
actor、来源字符串或任意批准文件不能单独建立授权。

```json
{"schemaVersion":1,"reviewerActor":"agent:reviewer","authoritySource":"user:explicit-bounded-delegation","allowedChanges":["append_scenarios","fill_verification_plan","append_verification"],"preapprovedCommands":["cargo test --locked"]}
```

typed amendment 的可选 `developmentReview` 复用 AuthorityEvidence：明确 agent／来源、
`assurance=self_declared`、唯一操作 `review_development_amendment`。
只允许三类变化：追加必需、未验证、空证据且使用精确已声明／预批准命令的场景；
用该类命令补齐既有空 verificationPlan；追加有限清单中的精确预批准命令。既有顺序及检查保留。
scope、权限、风险、策略、验收标准及任意命令改写仍须真人或拒绝。

Runtime 在原生命周期锁内，将独立 `delegatedReview` 绑定到原生 prepared／committed 修订链：
所有者基线及回执、策略、repo／WI、请求、修订前后 Contract、源码快照和 Runtime。
缺失、改名、篡改、跨项或不完整记录被拒。旧所有者回执不变；代理记录不是 `decisionEvidence`，
不能解除 close、Finding、失败验证、更严格的真人／provider 策略或宿主／GitHub 审批。

这是本地来源记录，不是外部身份认证，也不承诺抵抗改写全部本地可写记录的攻击者。
本项不替换共享 Runtime、不启用生产配置。生产使用须另行显式选择并取得新所有者审阅，代理技术判断可能出错。
跨 WI 授权期限／撤销与外部 B 不在本片；隔离测试减少请求次数不等于已测量实际收益。


## 限定任务授权

通过完整的原生 `governanceProfile.taskAuthorization` 显式选择；旧模式和严格模式不变。CLI `start --task-authorization <policy.json>` 或 MCP `work_item_start.taskAuthorization` 保存类型化声明。新任务需要本人审阅时，先分阶段起项（MCP `prepare:false`；CLI 不传 `--prepare`），完整保存场景、命令与来源，再 preflight、真实审阅、checkpoint。MCP 原有默认 `prepare:true` 保持兼容。

策略包括 `schemaVersion:1`、明确的 `agentActor`、`authoritySource`、有限 `allowedActions`、其子集 `closeoutActions`、可选 RFC3339 `expiresAt`；包含公开操作时必须给出 `publicTarget` 的 `provider`、`repository`、`baseBranch`。原生审阅绑定仓库、WI、目标、文件、操作和验证标准。调用者文件、actor 字符串或自声明来源不等于真人或外部身份认证，也不授予宿主／provider 权限。

支持的操作传入真实类型化调用者（`schemaVersion`、`actor`、`authoritySource`、`assurance:"self_declared"`）：CLI `--task-caller <caller.json>`，MCP `taskCaller`。Runtime 在同一 WI 锁内重新检查，包括验证子进程实际启动和缓存漂移回退；无上下文调用不得继承配置中的 actor。Task 模式尚不支持的旧收尾登记明确拒绝。资源目标目前要求与预授权仓库及 base 一致的 GitHub PR URL；归档后绑定新资源，不改写原授权 Contract。

恢复会话时使用单 WI 的 CLI `work-item status --json --authorization-request <request.json>` 或 MCP `work_item_status.authorizationRequest`。严格请求含 `schemaVersion:1`、`caller`、`action`、精确相对 `paths` 和可选 `publicTarget`，不能与查询全部 WI 混用。响应分别说明授权、证据新鲜度、当前操作准入及 `nextAction`：继续、重验、解决当前门禁、由专用入口核验输入与阶段（`check_operation_boundary`）、检查宿主边界或停止。查询不是可缓存的许可证。范围内普通提交保留授权，但可能使测试证据过期；扩范围、权限、目标或验收／命令变化仍走原有本人或受限机械审阅规则。

Contract `scope` 可使用精确路径、`目录/**` 前缀，或在固定目录下的文件名组件中使用 `*`。`*` 不跨越 `/`；授权请求中的 `paths` 仍须是精确相对路径。Runtime 将具体路径成员判断与 pattern 重叠判断分开处理。危险或不支持的成员关系保持 unknown，不能授予授权；任何 `outOfScope` 匹配或无法排除的规则都会拒绝该路径。这样，同一 WI 的不同 digest 收据可由受限文件名模式覆盖，无须逐个把精确路径加入 scope。

交付完成、撤回或截止时间最早发生时结束授权。通过 controls 记录 `taskAuthorizationTermination`，含 `schemaVersion:1`、当前 `grantId`、`decision:"withdrawn"` 或 `"completed"`、明确 `caller`、`reason`。不可变绑定记录幂等，只缩小权限，不恢复授权、不制造业务成功。每个边界检查期限；剩余时间不足以容纳不可变的声明预算时，不启动子进程。已运行的操作在安全边界观察处理，不盲目回滚。

### 追加式批量授权生命周期

对明确列出的同仓库 WI，使用 `work-item authorization-manifest plan --repo <repo> --input <request.json>` 生成确定性的只读清单。随后用 `work-item authorization-manifest review --repo <repo> --manifest <manifest.json> --review <review.json>` 审阅同一份清单；不可变回执绑定决定，并为每个列出的 WI 单独生成子授权。MCP 对应工具为 `work_item_authorization_manifest_plan` 和 `work_item_authorization_manifest_review`。

对单个成员依次使用 `work-item authorization-manifest start|check|outcome|inspect|terminate --repo <repo> --input <request.json>`。`start` 和 `check` 会先追加额度预留；`outcome` 记录该预留尝试的结果。结果不确定时，必须先检查进程、操作回执和持久状态，再预留新尝试。重试只适用于精确且未变的检查，并保留之前的失败。`terminate` 只撤销该成员的子授权。用 `work-item authorization-manifest ledger --repo <repo> --manifest-digest <digest> --work-item-id <id>` 读取该成员的追加式历史。MCP 对应 `work_item_authorization_batch_start`、`_check`、`_outcome`、`_inspect`、`_terminate` 和 `_ledger`。

每个请求采用对应的严格 `TaskAuthorizationBatch*` JSON schema。成员、预算、操作、caller、目标及期限都绑定到清单；一个决定不能增加成员或转移授权。成员结果独立记录，只有所有必需成员和检查都实际满足时聚合结果才成功。这些自声明 caller 字段不是真人或宿主身份认证。

归档后仅允许已声明的剩余交付／资源操作；真实原生真人 close 后，只保留预授权的原生收尾发布和辅助清理，不能重新修改业务源码。收尾交付结束应记录 completed，撤回或到期则停止。真人关闭单独决定。本能力显式选择，本 WI 不用它自批、不替换共享 Runtime、不启用外部 B 或生产权限。

### 显式用量来源导入

`ai-cockpit work-item usage import --repo <repository> --input <request.json>` 与 MCP `work_item_usage_import` 共用严格的 `UsageImportRequest`。提供 schemaVersion 1、repositoryId、workItemId、sourceFormat `openai-response-json-v1`、仓库内安全相对路径 sourceRef、精确 sourceDigest、role 和 phase；actor、configuredModel 可选。不得覆盖 token 计数、reportedModel、sourceEventId 或可信度。

有限来源为单个 completed Responses 对象，以响应 ID 标识调用而不是文件名。计数取自 usage；缓存和推理是子集，不重复加总。重放幂等，冲突或跨 WI 绑定拒绝。来源字节及标签仍是调用方声明，不是认证计量；缺失计数保持未知。累计 Codex JSONL、宿主未导出及缺失历史用量不做估算。不引入后台 API、凭据或会话目录读取。关闭后仍拒绝普通登记，原冻结报告保留；查询默认仅返回安全元数据和引用，不返回来源原文。
