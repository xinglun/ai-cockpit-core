---
author: AI Cockpit maintainers
title: Work Item 生命周期关闭
description: 在归档、合并和精确清理后安全关闭经过评审的 Work Item。
audience: [adopter, maintainer, reviewer]
status: implemented
authority: translation
canonical: docs/reference/work-item-lifecycle-closure.md
lastVerifiedBy: documentation-acceptance
---

# Work Item 生命周期关闭

[English](work-item-lifecycle-closure.md) · [简体中文](work-item-lifecycle-closure.zh-CN.md) · [日本語](work-item-lifecycle-closure.ja.md)

关闭是 `start → preflight → checkpoint → verify → finish → archive` 之后的最终交接，
不是删除分支的捷径。对于绑定了外部资源的 Work Item，经过评审的 PR、精确 Work Item head、归档 Contract/Summary/evidence、
provider 侧清理和已同步 base 都必须有绑定 identity 的证据。Runtime 校验 receipt 与本地后置条件，
但不会执行 provider 删除，也不会直接查询 provider 状态。`ready_on_base` 还要求同步基线和干净
worktree 的 readiness 检查。

Runtime 执行 checkpoint 或 finish 时会检查活动 Summary 的当前状态。
状态本身不授予权限：每个操作都先验证所需的授权与证据，再写入下一状态。

## 普通本地流程

未绑定外部资源的 Work Item 使用同一套 `attach`、`start`、`preflight`、
`checkpoint`、`verify`、`finish`、`archive`、`close` 命令。仓库没有远端时，
以主 worktree 当前检出的、已有提交的分支作为本地基线。linked worktree 必须从该提交
的另一条分支开始；符合条件的单一主 worktree 可就地工作。位于本地基线提交的干净 linked
分支显示为 `ready_for_work_item`，不是 `ready_on_base`。先在 Git 中提交归档，再记录
明确的人工关闭决定。普通流程不需要 PR、托管平台或 provider finalization receipt。
如果明确要求托管证据，本地验证不能替代它；证据缺失或未知时，要求该证据的步骤仍会被阻止。

### 已有远端时选择开发分支

首次执行 `ai-cockpit attach --repo <clone>` 时，如果本地观察到多个跟踪分支，
终端里可以选择，也可以直接按回车明确保留原有的默认分支。首次非交互接入遇到多个候选时，
只展示候选并退出，不等待输入，不写入，直到明确指定分支。
`attach --repo <clone> --list-development-bases` 可只读列出 JSON 候选。
在主 worktree 运行 `attach --repo <clone> --development-base origin:develop`
可首次设置或以后修改；目标是 `main` 时，例如写 `origin:main`。精确的远端和分支写入
项目配置；普通的重新接入会保留设置。主 worktree 有正在进行的 Work Item 时，先完成再改；
设置变更不会重新绑定运行中或已归档的 Work Item。

同步所选的远端跟踪 ref 后，从该精确提交创建专用任务分支和 worktree。启动记录保存远端、
目标 ref、跟踪 ref 和提交。未配置时沿用原有行为；若无法解析显式配置，不回退到其他分支。

普通交付合并前，先提交归档及明确记录的人工关闭决定。推送任务分支，通过团队现有的
人工评审 MR/PR 合并到所选开发分支。清理前确认精确的任务分支 head 已经合并到正确的
目标，且关闭记录已进入目标分支。同步跟踪 ref 后，Git 的祖先关系可证明保留任务提交的
普通合并或快进。squash 或 rebase 可能改写提交：无祖先关系不等于没合并，内容相同也不
证明 MR/PR 获得批准。在这些情况下以团队确认的合并记录为准。按现有 Git 流程只清理
目标远端任务分支、本地任务分支和 worktree。Runtime 不执行推送、合并或删除；
本地跟踪 ref 缺失也不能证明远端分支已删除。`work-item ordinary-cleanup` 可记录已绑定的本地
任务分支和 worktree 是否已移除，回执仅覆盖这两项本地观测。GitLab MR 的评审、合并和远端
分支删除以团队的 GitLab 记录为准。

准备式启动成功后，AI Cockpit 也可以记录普通本地清理中两个已不存在的资源。原已关闭的 WI 仍须允许记账，精确关闭记录须到达所选开发基线，Git 须确认绑定的分支和工作树都不存在。忙碌、未知或只缺一项时，不写成功回执，也不阻塞新 WI。这条观测不会删除资源。
自动回执将来源标记为 `observed_already_absent`，不修改旧回执。

## 外部资源绑定流程

```text
resource-bound:
verify → finish → push → reviewed PR 与 hosted checks → merge
→ declared acceptance evidence → archive → synchronize the bound target
→ perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close → clean closure/control context
```

准备式启动结果中的 `cleanupRecheck.items[].localObservationReason` 为
`awaiting_retained_receipt` 时，表示原 Work Item 还缺少首份与其准确绑定的 `Retained` 回执；
为 `local_binding_blocked` 时，表示无法确认本地绑定。这两种情况都未查询该 Work Item 的远端，
也不会自动关闭或删除。先查看原 Work Item 的状态，只使用当前提示的原生操作，且仍须满足该操作的授权条件。

合并和必要验收后，由有权操作的人按已接受的计划执行精确 provider cleanup。Runtime 不删除
branch/worktree：`finalize` 只记录观察到的绑定 identity receipt，`finalize-verify` 在 close 前校验结果。
保留中的 resource 或缺失 receipt 不能授权新的 resource-bound close；只有验证成功后才能运行
repository-bound close。`close` 校验并记录终态人工决定，不删除 Work Item branch/worktree。不能让
provider 自动删除分支以绕过证明。资源收尾前先同步 Contract 绑定的开发基线；若绑定了其他基线，不用 provider 默认分支替代。close 后的 cleanup 仅限
closure/control context 和 readiness 检查。

`ready_on_base` 表示调用 checkout 在 Runtime 选定的同步基线上通过了就绪检查；
`closed_but_current_worktree_detached` 表示已关闭但 base 由另一个已验证 worktree 持有，
应转到命令打印的 base worktree，不能把 detached checkout 当作 ready。


### GitLab 源 MR 合并后记录的验证

验证宿主可为已认证的原调用者和获准的确切验证尝试签发回执。回执绑定仓库、Work Item、Contract、
验证计划、源码快照及不可变执行记录。结案写入、只读复核、Work Item 关闭和托管归档审核共用验真器。
信任公钥、最低撤销版本和当前签名撤销清单的预期摘要来自检出目录之外的受信宿主，不能由提交的归档提供。

缺少证明或当前撤销资料时，可取得受信宿主的新检查点，或在已有授权范围内安全重验。原验证准入
证明不授予结案或关闭权限。

## 恢复与历史边界

任何缺失、过期、外部或矛盾事实都会 fail closed，并保留重试身份。provider 异常或 stacked-
PR 恢复使用独立显式 receipt，不改写不可变 archive，也不把 open PR 变成 merged。参考源的
`make` 命令和 Python 编排不是 Rust Runtime 命令；Rust 通过显式 `--repo` 和 repository-
local evidence 保留同一审查、归档、精确清理意图。

### 历史归档隔离

经过明确授权的 `supersede` 恢复可以关闭不可变的历史归档 predecessor，前提是旧版
Task Outcome Markdown 等可选产物与归档 manifest 摘要不一致。恢复 receipt 必须通过
`predecessorArchiveManifestDigest` 绑定归档 manifest 的精确字节。Runtime 不会改写产物或
manifest；close receipt 会记录 `historical_low` 的 `historicalArchiveIntegrity`，并将该
历史 Work Item 投影为黄色，而不是当前绿色验证。Contract/Summary/Outcome 必需字节、身份、
events 以及其他所有产物完整性检查仍然 fail closed。manifest 缺失、外部、格式错误、符号
链接或摘要不一致时，不能使用此隔离路径。

## Successor 与历史恢复

被阻塞的 predecessor 不会因为存在 corrective successor 就变成成功。其失败 evidence 保持不可变，并按历史记录投影。`work-item recover` 只接受绑定 identity 的 retry、successor 或 supersede receipt；receipt 必须写明 predecessor、适用时的 successor、repository、归档 Contract/Summary/Outcome digest、authority 和 reason。缺失、过期、外部或无关 receipt 都会 fail closed，不能掩盖无关的 Contract 或 Summary 错误。

旧版 resource-finalization 记录使用独立的只读路径：

```sh
ai-cockpit work-item finalize-recovery-plan --repo <path> --id <id>
ai-cockpit work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>
```

对于没有 provider PR 的历史 direct merge，plan 可以包含真实 merge commit 和 parents。生成的 recovery 会明确标记为 historical/low-assurance，不会编造 PR 号，也不会重写旧 receipt。同样，历史共享 worktree 的 `retained` 收尾记录真实 resource disposition，不会仅为满足新 Runtime 而改成 `deleted`。

如果旧版共享主 worktree receipt 没有显式 `historical` 字段，`finalize-verify` 只有在确认
`provider=local`、Contract/receipt identity、主 checkout 拓扑和仍然保留的干净资源后，才会
执行同样窄化的只读投影；随后 `close` 可以使用这个 `historical_low` 结果。任何事实缺失或
矛盾都必须走显式 recovery plan/receipt；不会复制或改写 archive 或 predecessor bytes。

Provider-only 的 post-archive 或 stacked-PR 异常不是普通关闭捷径。它们需要 provider 提供独立、经人工授权的 append-only evidence 边界；Runtime 仍要求精确的 Work Item、repository、branch/head、archive 和 clean-base 绑定。开放或无法验证的 PR 永远不会被当成 merged，参考工程的 provider 专属 Make/Python recovery 命令也不是 Rust 命令。

最终状态同时是生命周期事实和交接：`ready_on_base` 表示调用 checkout 在 Runtime 选定的同步基线上已就绪；`closed_but_current_worktree_detached` 表示关闭在其他 worktree 完成，下一项 Work Item 必须使用命令打印的 base worktree。
