---
author: Ray
title: Work Item 生命周期关闭
description: 在归档、合并和精确清理后安全关闭经过评审的 Work Item。
audience: [adopter, maintainer, reviewer]
status: current
authority: translation
canonical: docs/reference/work-item-lifecycle-closure.md
verificationGate: docs_acceptance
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

checkpoint 成功后，后台 Runtime 也可以记录普通本地清理中两个已不存在的资源。原已关闭的 WI 仍须允许记账，精确关闭记录须到达所选开发基线，Git 须确认绑定的分支和工作树都不存在。忙碌、未知或只缺一项时，不写成功回执，也不阻塞新 WI。这条观测不会删除资源。
自动回执将来源标记为 `observed_already_absent`，不修改旧回执。

## 外部资源绑定流程

Rule ID: `work-item.resource-finalization`

```text
resource-bound:
verify → finish → push → reviewed PR 与 hosted checks → merge
→ declared acceptance evidence → archive → synchronize the bound target
→ perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close → clean closure/control context
```

checkpoint 成功后，Runtime 可以安排后台复查旧 WI。草稿或被拒绝的启动不调度，
新 WI 不等待旧任务清理。共享仓库的工作树使用非阻塞扫描锁；遇到锁占用、中断或无法确认，
旧任务保持待确认，不视为清理完成，也不授予删除权限。

准备式启动的后台任务可以只读观察已准确绑定的托管目标或远端 ref；CLI 显式 checkpoint
只安排本地发现和观测。每次仍以原 WI 的当前权限、身份和目的地绑定为准，新 WI 不授予
旧任务额外权限。凭据不足、远端未公布 ref 或无法确认都不是删除证据。结果看原 WI 的
状态；读取状态不会访问远端，也不会重试清理。

`work-item finalize-verify` 默认不发起网络查询，只重新校验已保存的证据。指定 `--observe-remote` 时，还可读取独立绑定的远端分支的 Git advertisement。这种观测既不授权删除，也不能证明删除。服务器可能隐藏实际存在的分支，因此 `not_advertised` 不代表 cleanup 完成。只绑定一个分支的旧 receipt 无法提供独立的远端目标。

合并和必要验收后，由有权操作的人按已接受的计划执行精确 provider cleanup。Runtime 不删除
branch/worktree：`finalize` 只记录观察到的绑定 identity receipt，`finalize-verify` 在 close 前校验结果。
缺失 receipt 不能授权 resource-bound close；只有验证成功后才能运行
repository-bound close。`close` 校验并记录终态人工决定，不删除 Work Item branch/worktree。不能让
provider 自动删除分支以绕过证明。资源收尾前先同步 Contract 绑定的开发基线；若绑定了其他基线，不用 provider 默认分支替代。close 后的 cleanup 仅限
closure/control context 和 readiness 检查。

`ready_on_base` 表示调用 checkout 在 Runtime 选定的同步基线上通过了就绪检查；
`closed_but_current_worktree_detached` 表示已关闭但 base 由另一个已验证 worktree 持有，
应转到命令打印的 base worktree，不能把 detached checkout 当作 ready。


### 清理权限

有权操作的人先核对已合并的 PR、head、未保存的工作区改动和保护条件，再依已接受的计划处理确切资源。禁止静默删除分支。`finalize-plan` 只绑定分支、worktree、托管评审、合并 head、远端、目标和计划；`finalize` 记录清理证据，`finalize-verify` 复验绑定与本地后置条件。托管事实来自委托证据，目标基线同步和工作树干净度另验。缺失、错绑或观察不完整均为 `unknown`，不能放行。

### 仅余清理时请求真人决定

`retained` 不是清理成功。若复验确立受支持的精确保留路径（评审已合并、分支仍在、head digest 已验证），可请求真人给出独立的 `approved` 或 `confirmed` 决定，记录理由并以 `decisionPath@headDigest` 引用准确回执。明确的保留决定记录负责人、理由、范围和复核或到期条件。既有受支持的历史保留路径另算。验证、合并与授权仍是必要条件。必须由真人决定，资源与证据继续保留。通过验证的未合并 `abandoned` 是失败终态，不是合并成功。

### 收尾回执链

资源收尾 evidence 使用 append-only 链。canonical `<id>.finalize.json` 是不可变链根；后续 provider 观察写入 `<id>.finalize.<digest>.json`，并绑定 predecessor digest 与 sequence。归档 Contract 会冻结其 `baseRevision`；provider PR receipt 保留 `pullRequest.baseRevision` 作为实际比较基线，没有 `contractBaseRevision` 的旧 receipt 仍必须等于 Contract base，新的 receipt 可以携带 `contractBaseRevision` 并将其绑定到该不可变值。归档前 rebase 必须刷新 active Contract 绑定并重新评审；归档后禁止 rebase，只能 fail closed 并走 recovery，不得改写任一记录。`finalize-verify` 和 `close` 要求唯一线性 head；stale predecessor、fork、malformed record、symlink、缺失或错误的 Contract-base binding 和 identity drift 都会 fail closed。pre-merge blocked 链根通过连续的 merge observation（`retained`）与 cleanup（`deleted`）transition 推进。如果提交 canonical 治理 receipt 导致 PR head 前移，只有第一次 unmerged-to-merged observation 可以声明 `governanceAppendRevision`：PR、branch 与 worktree 的 head 必须同步变化，Git 必须证明旧 head 是新 head 的祖先。该追加区间可以新增同一 Work Item 的普通 finalization receipt，也可以附带旧路由留下的整对 post-finalize evidence；旧证据只允许精确路径 `.ai/evidence/<id>/quality-route-post-finalize.json` 与 `.ai/evidence/<id>/repository-gates-post-finalize.json`。每个被接受的路径都必须是 Git `A`-only 变更，tree entry 必须是 `100644` regular blob。两个 evidence 文件必须符合固定 schema，并绑定归档 Contract、PR base、有界 head、route receipt digest、manifest digest、旧格式的 profile 字段和全部通过的必需门禁。现行路由不写这一对文件，现行回执保留在 [CI 证据路径](ci-release-evidence.zh-CN.md)。旧证据只是观察结果，不授予权限；该区间仍必须新增 finalization receipt。这对文件不完整、其他 Work Item 或文件名、malformed/duplicate-key JSON、绑定不一致、删除、修改、重命名、symlink、无关变更、非 merge 或后续 head 漂移都会被拒绝。归档 bytes 绝不重写；cleanup 必须保持已接受的 head。

### 会话重启后继续托管收尾

Rule ID: `work-item.hosted-handoff`

如果工作项已验证、已完成，并明确绑定了托管资源，在走团队正常的 PR/MR 合入流程前，从原工作树登记已评审的提交：

```text
ai-cockpit work-item hosted-handoff-register --repo <original-worktree> --id <work-item>
```

MCP 使用 `work_item_hosted_handoff_register`，传入同一工作项。Runtime 核对仍打开的评审是否匹配已验证的源码和配置的目标。登记只保存本地私有线索，不是合入回执，也不授予合入权限。下次按正常准备流程启动工作项时，即使原工作项还未归档，也可补查它。只有平台确认该评审已合入、Git 也确认落点已到达跟踪的目标分支，才提示继续走原有归档门禁。最新一次平台探测不可用时，保留同一绑定下已确认的落点，并重新核对准确的 Git 跟踪引用。探测结果由 `latestProbe` 单独表示。目标未同步或被改写时仍待确认，遭拒绝的平台响应不能证明已合入。补查不执行合入、关闭或删除；公开源码交付也不会关闭私有工作项。

### 显式生命周期布局证据

Rule ID: `work-item.lifecycle-layout`

Schema-v3 资源收尾使用 `postMergeSync.lifecycleLayout`（`separate` 或 `combined`）和 `postMergeSync.documentation`（`projected` 或 `absent`）；schema-v1/v2 保持原规则。`combined` 绑定真实 parent→commit 的 finish/archive 组合，不补造中间提交。Runtime 联合校验规范 Summary、Outcome、report、events、archive manifest 和 verification 绑定。冻结 report 可保留历史 active 路径。原 verification 和失败 attempt 保留原字节及 Runtime 身份；新增 attempt 必须绑定实际执行。

原始 PR 身份不可变；sync PR 绑定实际 base、head、merge，base 必须包含 source merge。Runtime 证明无冲突的 Git 合并结果，拒绝冲突和私加合并内容，不假定 merge tree 等于 sync head tree。同步分支仅允许本 WI 的生命周期记录及所需文档变化。

`absent` 是显式证据而非文档豁免：source head、生命周期 parent、archive、sync base/head 和 merge 均不得存在该 WI 页面、parity 行或文档 active 引用，且 Contract 必须允许缺席。历史 evidence/report 引用仍合法。provider 身份、新鲜度、消歧、同一 Git common directory 中保留的 control checkout、声称清理成功仍须 Retained → Deleted；保留时的人审属于上面的独立路径。

### Work Item 受管发布的标签顺序

Rule ID: `work-item.managed-release-tag`

受管标签只能在 PR 合并并提交已绑定身份的合并前回执后创建。Git 必须证明回执中的 PR head 是标签提交的祖先，源码质量检查才认可 `awaiting_merge_close`。普通分支、证据不足的标签、无效回执均拒绝。标签不会关闭 WI，也不免除清理。公开后用已发布的 Runtime 继续上面的外部资源流程。

### GitLab 源 MR 合并后记录的验证

验证宿主可为已认证的原调用者和获准的确切验证尝试签发回执。回执绑定仓库、Work Item、Contract、
验证计划、源码快照及不可变执行记录。结案写入、只读复核、Work Item 关闭和托管归档审核共用验真器。
信任公钥、最低撤销版本和当前签名撤销清单的预期摘要来自检出目录之外的受信宿主，不能由提交的归档提供。

缺少证明或当前撤销资料时，可取得受信宿主的新检查点，或在已有授权范围内安全重验。原验证准入
证明不授予结案或关闭权限。

### 记录资源证据和真实关闭决定

绑定外部资源的工作项，在完成要求的合并、归档和同步后，从仍存在的工作树记录已获准的提供商观察结果。核对回执后才考虑关闭。这一步不会替你清理外部资源。

```bash
ai-cockpit work-item finalize --repo "$repo" --id "$id" --input "$provider_receipt"
ai-cockpit work-item finalize-verify --repo "$repo" --id "$id"
```

<a id="record-authorized-close"></a>

两条流程都只在 Runtime 准许关闭、且有权人实际作出决定后才使用下列命令。变量取自本次真人回复、当前证据和适用策略，不能取自示例或旧工作项。

```bash
ai-cockpit close --repo "$repo" --id "$id" --human-decision "$actual_decision" \
  --actor "$actual_human_actor" --authority-source "$authority_source" \
  --reason "$actual_reason" --evidence-ref "$current_evidence" --policy-ref "$policy" \
  --decided-at "$actual_decision_time" --resume-condition "$resume_condition"
```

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
