# 命令操作流程

[命令参考](commands.zh-CN.md)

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

要为多个已准备的 WI 记录一次本地决定，先用 `work-item authorization-manifest initial-plan --repo <repo> --input <request.json>`。请求为 `{"schemaVersion":1,"members":[{"checkout":"<工作树>","workItemId":"<ID>"}]}`。请逐项审核目标、包含和排除的范围、许可操作、目标位置及到期时间。本人确认这份清单后，用 `work-item authorization-manifest initial-review --repo <repo> --input <review.json>` 原样提交清单：`{"schemaVersion":1,"plan":<清单>,"review":{"planDigest":"<摘要>","decision":"confirm_review","recordedBy":"<本地记录者>","reason":"<理由>"}}`。

这是可追溯的本地决定，不是独立身份认证。输出分别显示决定回执和各成员落账状态。未落账且绑定未变的成员使用原决定继续；工作树或范围已经变化就不能沿用旧同意。已落账成员在正常 CLI 或 MCP 操作中继续带入原 caller，不用再次询问。另需本人决定、平台审批或多方批准的操作不受影响。MCP 不负责记录这份初始决定。Windows 原生断电持久性未验证。

对明确列出的同仓库 WI，使用 `work-item authorization-manifest plan --repo <repo> --input <request.json>` 生成确定性的只读清单。随后用 `work-item authorization-manifest review --repo <repo> --manifest <manifest.json> --review <review.json>` 审阅同一份清单；不可变回执绑定决定，并为每个列出的 WI 单独生成子授权。MCP 对应工具为 `work_item_authorization_manifest_plan` 和 `work_item_authorization_manifest_review`。

对单个成员依次使用 `work-item authorization-manifest start|check|outcome|inspect|terminate --repo <repo> --input <request.json>`。`start` 和 `check` 会先追加额度预留；`outcome` 记录该预留尝试的结果。结果不确定时，必须先检查进程、操作回执和持久状态，再预留新尝试。重试只适用于精确且未变的检查，并保留之前的失败。`terminate` 只撤销该成员的子授权。用 `work-item authorization-manifest ledger --repo <repo> --manifest-digest <digest> --work-item-id <id>` 读取该成员的追加式历史。MCP 对应 `work_item_authorization_batch_start`、`_check`、`_outcome`、`_inspect`、`_terminate` 和 `_ledger`。

每个请求采用对应的严格 `TaskAuthorizationBatch*` JSON schema。成员、预算、操作、caller、目标及期限都绑定到清单；一个决定不能增加成员或转移授权。成员结果独立记录，只有所有必需成员和检查都实际满足时聚合结果才成功。这些自声明 caller 字段不是真人或宿主身份认证。

归档后仅允许已声明的剩余交付／资源操作；真实原生真人 close 后，只保留预授权的原生收尾发布和辅助清理，不能重新修改业务源码。收尾交付结束应记录 completed，撤回或到期则停止。真人关闭单独决定。本能力显式选择，本 WI 不用它自批、不替换共享 Runtime、不启用外部 B 或生产权限。

### 显式用量来源导入

`ai-cockpit work-item usage import --repo <repository> --input <request.json>` 与 MCP `work_item_usage_import` 共用严格的 `UsageImportRequest`。提供 schemaVersion 1、repositoryId、workItemId、sourceFormat `openai-response-json-v1`、仓库内安全相对路径 sourceRef、精确 sourceDigest、role 和 phase；actor、configuredModel 可选。不得覆盖 token 计数、reportedModel、sourceEventId 或可信度。

有限来源为单个 completed Responses 对象，以响应 ID 标识调用而不是文件名。计数取自 usage；缓存和推理是子集，不重复加总。重放幂等，冲突或跨 WI 绑定拒绝。来源字节及标签仍是调用方声明，不是认证计量；缺失计数保持未知。累计 Codex JSONL、宿主未导出及缺失历史用量不做估算。不引入后台 API、凭据或会话目录读取。关闭后仍拒绝普通登记，原冻结报告保留；查询默认仅返回安全元数据和引用，不返回来源原文。
