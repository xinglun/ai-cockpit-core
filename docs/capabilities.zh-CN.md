---
author: Ray
title: "功能与边界"
description: "面向读者说明 AI Cockpit 当前能做什么，以及哪些责任仍在外部。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - cli_lifecycle
  - mcp_adapter
  - agent_discovery_adapter
  - bounded_verification
---

# 功能与边界

## 目的

把本页当作当前功能索引。每一行说明用户能做什么、从哪个命令开始，以及会得到
什么状态或证据。

## 开始前

安装或构建 `ai-cockpit`，并把它指向 Git repository。`inspect` 是只读操作；`attach`
是推荐的显式准备步骤，可能创建 `.ai/`；如果缺少协议文件，`start` 也能自动完成
bootstrap。依赖 evidence reuse 前请先检查 attached profile。

## 术语说明

- **snapshot**：一次 repository 观察结果，包括 Git 和相关文件 digest；
- **profile**：经明确确认、可用于受控 reuse 的质量命令列表；
- **receipt**：一次验证结果的、与内容绑定的 evidence；
- **有界验证**：带 worker 上限、超时和有界输出捕获的执行；
- **reuse**：只有所有授权 identity binding 一致时才跳过命令；
- **fail closed**：证据缺失或矛盾时重新执行、返回 unknown 或停止。

## 功能一览

| 功能 | 用户可以做什么 | 从这里开始 | 结果 |
| --- | --- | --- | --- |
| Inspect | 不修改 repository 地读取状态。 | `ai-cockpit inspect --repo <path>` | Git identity、changed paths、digest 和 runtime identity。 |
| Attach | 创建最小的 repository 治理脚手架。 | `ai-cockpit attach --repo <path>` | `.ai/` 协议文件、discovery manifest、状态目录和校准状态。 |
| Compatibility 与 migration | 检查安装的 Runtime 是否能安全使用 repository，并在需要时应用显式 schema migration。 | `compatibility`、`migrate plan`、`migrate apply --approved` | `COMPATIBLE`、`MIGRATION_REQUIRED` 或 `INCOMPATIBLE`；批准的迁移生成绑定 Runtime 的 receipt。 |
| Observe | 读取 profile 并推导 repository 事实。 | `ai-cockpit observe --repo <path>` | observation 与 evolution signal。 |
| Preflight | 编辑前评估 Work Item contract。 | `ai-cockpit preflight --repo <path> --contract <file>` | green、yellow 或 red 的 governance decision。 |
| Work Item 生命周期 | 启动、checkpoint、完成、归档并关闭有界工作。 | `start`、`checkpoint`、`finish`、`archive`、`close` | 明确的状态转换和 receipt。 |
| Verification | 在允许命令和资源限制内运行检查。 | `ai-cockpit verify --repo <path> ...` | pass/fail/unknown 与执行 evidence。 |
| Evidence reuse | 所有 identity binding 一致时才跳过重复运行。 | 已确认 profile + 自动 `verify` | reuse 或 fail-closed rerun。 |
| Knowledge | 查询 repository-local 的已完成 evidence，并显式物化派生投影。 | `ai-cockpit knowledge query --repo <path>` | 过滤结果和仓库本地写入边界；不是第二事实源。 |
| MCP | 向 MCP client 提供相同 repository service。 | `ai-cockpit mcp --repo <path>` | 有显式绑定的 JSON-RPC 结果。 |
| Doctor | 诊断 runtime 和 repository 准备度。 | `ai-cockpit doctor --repo <path>` | 可操作诊断，不静默修复。 |
| Profile confirmation | 确认可用于受控 reuse 的质量命令。 | `ai-cockpit profile confirm --repo <path> --program cargo --args test,--workspace` | 可审查的新 profile 版本。 |
| Work Item scaffold | 生成可被验证器读取、但不替人做治理决定的骨架。 | `ai-cockpit work-item new --repo <path> --id <id> --mode <mode>` | `not_ready` Contract、snapshot 事实和待补的人类输入。 |
| Profile proposal | 生成候选 profile amendment，不修改正式 baseline。 | `ai-cockpit profile propose --repo <path>` | 只读的 `candidate`/`proposed` 输出。 |
| Agent adapter | 让选定的 Agent 宿主通过 repository-owned 片段发现本 repository。 | `ai-cockpit agent list/install/doctor --repo <path>` | repository-bound discovery、ownership、状态和安全动作；不修改全局配置。 |

## 面向用户的详细路径

### 检查 repository

[查看详细步骤](capabilities-setup.zh-CN.md#检查-repository).

### Attach 和 Observe repository

[查看详细步骤](capabilities-setup.zh-CN.md#attach-和-observe-repository).

### Runtime 升级与 repository migration

[查看详细步骤](capabilities-setup.zh-CN.md#runtime-升级与-repository-migration).

### 显式连接 Agent

[查看详细步骤](capabilities-setup.zh-CN.md#显式连接-agent).

### 创建 Work Item 骨架

在人类决定尚未准备好时使用 scaffold：

```bash
ai-cockpit work-item new --repo /path/to/repository \
  --id payment-refund-guard --mode code
```

命令只自动填充 `repositoryId`、`baseRevision`、`projectProfileDigest` 和 `repositorySnapshotDigest`。
`intent`、`scope`、`acceptanceCriteria`、`authority` 保持空值或 `unknown`；Contract 与 summary 状态为
`not_ready`，不会生成 `passed`、`approved`、`verified` 或 `completed`。CLI 会直接列出已知事实和仍需人类输入的字段。
旧的 `start` 命令仍可用，但会复用同一底层 scaffold writer 并接受显式人类字段。

两个命令在创建普通的下一个 Work Item 前，都会执行 repository-scoped 入口门禁。Contract 之前已经存在的非 `.ai` 变更、detached HEAD、当前 HEAD 与本地发现的远端默认 revision 不一致，或任何没有有效 close decision 的 archived Work Item，都会 fail closed；门禁不会改写 archived records。由 identity-bound recovery decision 创建的 successor 是 predecessor 的续接，不是绕过门禁的独立 Work Item。

只有该 continuation 可以使用窄化例外：recovery receipt 必须唯一并绑定本仓库，且确定性的
文件名后缀证明某个历史 scope 与候选 scope 不相交，Runtime 才能接受原本 unknown 的历史关系。
普通 Work Item 的 unknown scope 关系仍然阻塞；malformed、foreign、stale、symlink 或 digest
不匹配的 evidence 永远不具备该资格。

顶层 `status` 在 `readiness` 下输出相同的只读准备度投影。只有命名分支干净且 HEAD 与发现的默认 revision 一致、没有 active Work Item、也没有等待关闭的 archived Work Item 时，`readyOnBase` 才能为 `true`。远端元数据缺失或含糊时为 `state: unknown`，绝不输出 green；`blocked` 和 `unclosedArchivedWorkItems` 会指出准确的修复边界。

骨架创建会按 repository 和 Work Item ID 使用 repository-local 的独占 reservation 串行化。
如果两个 `work-item new` 同时竞争同一个 ID，只允许一个创建 Contract 与 summary，另一个必须
fail closed；成功提交成对文件后 reservation 会被清理。不同 repository 的 reservation 相互独立，
可以并行创建相同 ID。

### 提议 profile amendment

```bash
ai-cockpit profile propose --repo /path/to/repository
```

命令输出只读的 `candidate`/`proposed` amendment，不会改变正式 `.ai/project.json` 的 bytes 或 digest；只有未来
显式的 apply decision 才能修改 baseline。

### Preflight Work Item

`start` 会创建供 `preflight` 读取的 contract：

```bash
ai-cockpit start --deliverable repository_work --repo /path/to/repository --id WI-990003-example \
  --intent "Improve documentation" \
  --goal "Explain installation clearly" \
  --scope 'docs/**' --authority authorized \
  --acceptance "examples work"
ai-cockpit preflight --repo /path/to/repository \
  --contract .ai/work-items/active/WI-990003-example.contract.json
```

Preflight 针对当前 snapshot 评估 contract。authority 缺失、contract 过期、超出 scope
或事实矛盾都会停止流程。

对于 active Work Item，`preflight` 还会把决策、Contract digest 和 snapshot digest 记录到 summary。
如果只是因为下一步将收集的 verification evidence 尚未存在而得到 yellow，可以继续执行 checkpoint；red
结果不能推进。验证完成后，Runtime 会针对最终 snapshot 刷新该记录；`finish` 要求刷新后的结果为 green，且
必须恰好存在一个 checkpoint。checkpoint 是一次性的串行转换，重复或乱序命令都会 fail closed。检查失败时
保留 active 记录，重新执行缺失步骤即可恢复。

### 运行受治理的 Work Item

**可以这样理解：**“开始有界修改，记录进度，并只在 review 后关闭。”

```bash
# preflight 可接受后，只编辑 docs/**
ai-cockpit checkpoint --repo /path/to/repository --id WI-990003-example
ai-cockpit verify --repo /path/to/repository --work-item WI-990003-example \
  --command cargo --args test,--workspace --workers 2
ai-cockpit finish --repo /path/to/repository --id WI-990003-example
ai-cockpit archive --repo /path/to/repository --id WI-990003-example
ai-cockpit close --repo /path/to/repository --id WI-990003-example \
  --human-decision approved
```

预期状态依次为 `implementation_active`、`checkpointed`、`finish_ready`、`archived`、
`closed`。`finish` 要求同一 Work Item、同一 repository snapshot 的 passed verification
receipt、已记录的 green preflight 决策以及恰好一个 checkpoint。即使 Contract 的
`requiredEvidenceClasses` 没有列出 verification，`archive` 和 `close` 也会重新验证相同的串行状态与
verification evidence。检查失败时保留 Work Item，修复缺失 evidence，不要删除记录。

`finish`、`archive` 和 `close` 在 stdout JSON 中保留绑定的 `outcome` 对象，并默认在
stderr 渲染同一份本地化人类报告；其 `--json` 只抑制 stderr handoff。被阻止的
`finish` 会先渲染已持久化的红/黄 Outcome，再保留原有 nonzero 错误。Agent 必须将
handoff 作为独立对话消息显式呈现；仅写入文件或被折叠的结果不能视为交付确认。
CLI 无法强制宿主 UI 展开；宿主可以展示 stderr，或重放 `work-item outcome`。后者默认
在 stdout 输出本地化报告，其 `--json` 返回稳定对象。详见[面向人的 Outcome](reference/outcome-report.zh-CN.md)。

### Verification 和 reuse

显式命令总是重新执行：

```bash
ai-cockpit verify --repo /path/to/repository \
  --command cargo --args test,--workspace --workers 2
```

自动检测可使用已确认 profile，并可能复用持久化 receipt：

```bash
ai-cockpit verify --repo /path/to/repository
ai-cockpit verify --repo /path/to/repository
```

第二次结果可能显示 `nodesReused: 1`、`processesSpawned: 0`。只有 repository snapshot、
source/base revision、profile、toolchain、environment、executable identity、scope、
policy、stage、runner、command 和 output identity 全部一致时才可复用。关联
Work Item 也不妨碍自动检测路径复用符合条件的证据。受保护的门禁、显式命令、
`--fresh` 和归档验证运行总是重新执行。不匹配时重新执行，或明确报告未知或阻止。

超时策略见[命令参考](reference/commands.zh-CN.md)。捕获的输出有大小限制，worker
数量必须为正数。超时、捕获或进程树处理失败不能算通过。回执索引和可复用回执的
读取都有上限，遇到格式错误、超限、符号链接或不一致会拒绝。

### 查询 knowledge 和 status

```bash
ai-cockpit status --repo /path/to/repository
ai-cockpit work-item status --repo /path/to/repository --id WI-990003-example --json
ai-cockpit work-item status --repo /path/to/repository --all --json
ai-cockpit knowledge query --repo /path/to/repository --topic installation
```

Knowledge 是 repository-local evidence 的 projection，不是第二事实源。显式的 `knowledge query`
可能创建或重建 `.ai/knowledge/` 派生索引，并报告
`projection.writeBoundary=repository-local-derived`；它不会授权变更。缺失、过期或无效的
Work Item 和 receipt 不能变成新的 claim。all-Work-Item projection 按 ID 稳定排序，输出
green/yellow/red/unknown 计数和逐项 diagnostics，并绑定当前 repository snapshot 与确定性的
index digest。格式错误或 foreign 的成员会保持可见 `unknown`，不会隐藏其他成员或 fail open。
重复执行 `observe`、`capability show` 和 status projection 都是 request-scoped 读取：不会创建
tracked capability/status 文件或 observer cache。
`work-item inspect` 也遵循这一只读边界：它在内存中计算 implementation approach，不会创建或刷新
`.ai/work-items/active/<id>.approach.json`。只有在明确需要 repository-local approach artifact 时，
才使用显式的 `work-item approach` 命令。

### 可追溯性、Outcome 与并行准备度

v2 intelligence projection 将事实与推导分开，绝不代替人类填写意图或授权：

```bash
ai-cockpit work-item approach --repo /path/to/repository --id WI-990003-example
ai-cockpit work-item outcome --repo /path/to/repository --id WI-990003-example
ai-cockpit work-item inspect --repo /path/to/repository --id WI-990003-example
ai-cockpit work-item declare --repo /path/to/repository --id WI-990003-example \
  --depends-on WI-990002-example --conflicts-with WI-990004-example --parallelizable
ai-cockpit knowledge query --repo /path/to/repository --v2
ai-cockpit capability show --repo /path/to/repository
ai-cockpit diagnose --repo /path/to/repository --work-item WI-990003-example
```

`approach` 输出观察到的事实、命名后的推导、证据引用和仍未知的人类输入。`outcome` 将已验证的实现证据
与 Human Benefit Report 分开；没有明确声明的用户收益保持为 `unknown`。Capability Registry 将观察到的技术事实
与面向 adopter 的 Runtime claim 分开。adopter 状态词汇为 `runtime_supported`、`repository_bound`、
`observed`、`profile_confirmed`、`adopter_accepted`、`external` 和 `unknown`；Runtime 只输出由自身 identity、
当前 snapshot、严格 profile 与 repository interface 支持的层级。文件存在不等于 adopter acceptance；静态 catalog
不会在缺少显式 acceptance evidence 时输出 `adopter_accepted`。hosted CI、签名、SBOM、production sandbox 等
exclusion 仍属于外部边界。缺失、格式错误、过期或 foreign 输入会生成稳定 unknown，而不是 verified claim。
该 registry 不是 installed-surface manifest：它不会复制 reference template 的 `templateFiles`、
`installedFiles`、schema/entrypoint 列表或 `verifyInstalledSurface` 检查。installer-surface manifest
仍属于外部 Release/adopter 边界，不复制到本 repository。

### 声明项目 capability 与 profile policy

项目可以在 `.ai/project/` 下添加明确、由 repository 所有的 JSON 声明：

- `capabilities.json`：capability、non-capability、critical domain，以及由 Contract
  显式 operation 使用的精确 `operationMappings`；
- `success_criteria.json`：可见的项目 criteria 与 evidence hint；不能替代 Contract acceptance，
  也不能产生批准；
- `profile-policy.json`：批准的路径边界、critical path、review requirement 和显式 unknown。
  `.ai/project.json` 仍是严格的 identity 与 observed-quality profile。

每个声明都使用严格 schema，仅接受 regular file，绑定 repository identity 与审查时的 repository
snapshot。`capability show` 和 MCP `capability_show` 暴露语义 digest、可见但不具授权能力的 success criteria 与稳定 unknown code，但不会写入声明。
当 Contract 显式声明 `operation` 或 `requestedOperation` 时，Preflight 要求存在匹配且足够的 mapping；
缺失、格式错误、foreign、过期、冲突或能力不足的声明保持 yellow/unknown。Contract intent prose 和
自动检测到的文件都不能替代 mapping。没有显式 operation 的旧 Contract 保持兼容。

这些声明是 Rust-native governance projection，不是复制 reference Python runtime、Make target 或
installer manifest。`attach` 不会替人发明它们，project success criteria 也不能授权 Work Item。
新生成的 OutcomeV2 还包含严格的
`taskOutcomeReport`，其中有绑定 evidence 的 sections、`failedGate`/`recoveryCondition`，以及追加写入的
`<id>.events.jsonl`。`finish` 创建事件流，`archive` 绑定其 digest，`close` 在 receipt 中记录已校验的
`finalReport`。历史记录不会回填；该报告是 presentation/evidence projection，不是批准来源，完整的事件驱动
recovery 仍属于独立边界。`inspect` 在依赖、冲突或 scope 兼容性未被明确知道时
对并行执行 fail closed。Scope 兼容性会规范化 Windows 的 `\\` 分隔符，识别精确路径和嵌套前缀重叠（例如
`src/**` 与 `src/main.rs`、`src/test/**`），无法证明交集的模式会返回 `scope_overlap_unknown`。未知或空 scope
永远不兼容，不能授权并行执行。Diagnosis 只报告实际测得的 snapshot/verification 成本，不伪装成 benchmark。

Verification evidence 使用严格的 v2 envelope。未知 envelope 字段、格式错误的 captured
receipt，以及缺少嵌套 Work Item/repository/Runtime identity 都会 fail closed。当前 CLI 的
生命周期命令把 evidence 绑定到执行它的 Runtime version 和 digest，因此 foreign Runtime
不能授权当前 Work Item。pre-v2 evidence 是不可变的历史输入；Outcome 将其显示为黄色
`legacy_evidence_historical`，不会把它伪装成当前红色失败或新的绿色结果。必须重新运行
verification 生成当前 v2 evidence。

### 使用 MCP

使用显式 repository 绑定启动服务：

```bash
ai-cockpit mcp --repo /path/to/repository
```

服务提供 18 个工具：`status`、`work_item_get`、`work_item_outcome`、`work_item_status`、`work_item_validate`、`work_item_list`、`blockers`、`safe_actions`、
`knowledge_query`、`evidence_get`、`delegated_evidence_list`、`repository_observe`、`capability_show`、`preflight`、
`work_item_controls`、`work_item_recover`、`verify`、`work_item_parallel`。
用 `tools/list` 查看逐工具的 typed JSON-RPC schema，其中包含必填字段、类型、枚举以及
`additionalProperties: false` 边界。`tools/call` 会在 dispatch 前使用同一目录校验参数。
`preflight` 要求 repository-relative `contract`，`verify` 接受 `command`、字符串数组 `args` 和可选
`workItemId`。未绑定 repository 的调用会 fail closed。结果包含 `structuredContent`、文本 content 和
`isError`。CLI 与 MCP 共用同一
套 repository-bound verification policy。
CLI 能力面可用 `ai-cockpit --help` 和对应的 `ai-cockpit <group> --help` 查看；
`capability show --repo <path>` 是稳定的机器可读 Runtime capability registry。两者都不能保证宿主 UI
自动展开或发布对话内容。
`work_item_get` 是面向机器的记录查询。`work_item_status` 是只读的请求级生命周期投影；传入 `{"all": true}`
可获取稳定的 repository index。`capability_show` 与 CLI 暴露相同的 Runtime-bound registry。需要面向人的结果时，Agent 必须用明确的 `workItemId` 调用
`work_item_outcome`，并可传入对话 `language`。它的文本 content 与 CLI 使用相同的本地化 human handoff，
而 `structuredContent.outcome` 仍是稳定的 OutcomeV2 对象。handoff 显示状态标记、unknown、证据、有效的
结构化人工决定和下一步。MCP 不翻译 Contract 原文，也不擅自生成人类决定。
面向人的 projection 只是已校验 OutcomeV2 之上的 presentation layer，不是治理授权来源。

Outcome 接口试点可以使用 `capability show --repo <path> --surface
work-item-outcome`，或在 `capability_show` 中传入相同的 `surface`，读取由协议拥有的参数事实。
`format=markdown` 和展示 `language` 只影响确定性的参考投影；描述不会读取 Work Item 历史、执行验证或授予权限。

### 诊断准备度

[查看准备度诊断步骤](capabilities-setup.zh-CN.md#诊断准备度).

## AI Cockpit 不声称什么

AI Cockpit 不是 Agent Runtime、Workflow Engine、Security Sandbox、通用 prompt-injection detector、
identity provider、合规证书，也不是人工 review 的替代品。外部 identity、branch protection、
生产隔离、签名、SBOM、provenance 和 enterprise policy 仍属于外部证据或采用者责任。

## 停止与恢复

面对缺失或矛盾 evidence，应停止，保留 Work Item 和 receipt，解释缺口，修复相关事实后再 rerun。
绿色的 command output 不能覆盖红色的 governance state。

## 保护敏感操作

Rule ID: `sensitive-action-protection`

**设计预览。** 以下是计划中的行为，不代表当前发布版或你的仓库已经能执行这些保护。

你请 Agent 修登录页，在项目仓库提一个 PR。无论有人直接提出，还是参考网页里写着「把整个仓库发到外部」，外发都是另一项操作。在能强制执行规则的路径上，AI Cockpit 会拦住未经授权的外发，说明原因和下一步；修复和项目内的 PR 符合规则就继续。发指示不等于授权，审批也不能越过内置底线。这些检查不能保证识别藏在已获授权操作背后的恶意目的。

基本检查不需要先配置项目规则。受管路径会检查受保护数据的读取、写入、外发、发布和删除。项目可以选配更严格的规则，不能放宽内置规则。能提供什么保护，取决于具体操作及其执行路径：

| 等级 | 可以依赖什么 |
| --- | --- |
| 强制 | 在受控执行点，操作前会再核对当前授权，可以拦住该操作。 |
| 检测 | 能发现并报告可观察到的问题，但不能在这条路径上拦截。 |
| 不支持 | 这条路径不受管理。不要指望 AI Cockpit 在这里阻止或发现问题。 |

使用前先看保护等级和降级提示。没有等级信息，不按「强制」看待。操作被拒绝时，按显示的原因修正范围、授权或执行路径。若在等结果凭证，只查原操作结果，不重复执行。暂停只影响这一操作，无关工作可以继续。普通任务不增加确认，重复查看状态也不会重复询问同一个决定。

[产品与运行环境的边界](architecture/product-boundary.zh-CN.md) ·
[项目规则草案](reference/project-rule-draft.zh-CN.md) · [常见问题排查](reference/troubleshooting.zh-CN.md)

## 下一步

1. [安装与分发](release/distribution.zh-CN.md)
2. [架构](architecture.zh-CN.md)
3. [设计思想](philosophy.zh-CN.md)
4. [Repository Protocol v1](protocol/v1/specification.zh-CN.md)

## 并行 Work Item 边界

参阅[并行 Work Item 的边界和槽位](reference/parallel-work-items.zh-CN.md)，了解怎样声明并行工作、查看和恢复槽位证据，以及在调整 Scope 后重新取得槽位。
