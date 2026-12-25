---
author: Ray
title: "限定授权与受管验证"
description: "确认任务授权允许什么，并在该范围内验证，不沿用过期批准。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 限定授权与受管验证

[原始流程与入口](agent-workflow.zh-CN.md) · [English](agent-workflow-authorized-verification.md) · [日本語](agent-workflow-authorized-verification.ja.md)

## 决定与场景证据

- 人可以且只能通过 repository-local 的 `decisionEvidence` projection 记录这个有界 review。
  严格 receipt 必须绑定 `decisionId`、Work Item、repository、Contract digest、preflight 决定 digest、
  snapshot digest、actor、时间戳和理由。有效 receipt 只允许跨过 checkpoint；它不能证明测试、scenario、
  verification 或 release 已完成。缺失、过期、foreign、格式错误或符号链接 receipt 都必须保持停止。

- 只能在实现后才能执行的高风险必需 scenario，可以在 Contract `scenarioCoverage` 中保持 `unverified`，
  但必须同时提供非空 `expected`（或 `expectedResult`）和具体 `verificationPlan`。这只是实现计划证据，
  不是完成证据；Summary scenario guard 与 `finish` 仍然要求真实执行 evidence。

## 限定任务授权

Rule ID: `authorization.bounded-task`

通过完整的原生 `governanceProfile.taskAuthorization` 显式选择；旧模式和严格模式不变。CLI `start --deliverable repository_work --task-authorization <policy.json>` 或 MCP `work_item_start.taskAuthorization` 保存类型化声明。新任务需要本人审阅时，先分阶段起项（MCP `prepare:false`；CLI 不传 `--prepare`），完整保存场景、命令与来源，再 preflight、真实审阅、checkpoint。MCP 原有默认 `prepare:true` 保持兼容。

策略包括 `schemaVersion:1`、明确的 `agentActor`、`authoritySource`、有限 `allowedActions`、其子集 `closeoutActions`、可选 RFC3339 `expiresAt`；包含公开操作时必须给出 `publicTarget` 的 `provider`、`repository`、`baseBranch`。原生审阅绑定仓库、WI、目标、文件、操作和验证标准。调用者文件、actor 字符串或自声明来源不等于真人或外部身份认证，也不授予宿主／provider 权限。

支持的操作传入真实类型化调用者（`schemaVersion`、`actor`、`authoritySource`、`assurance:"self_declared"`）：CLI `--task-caller <caller.json>`，MCP `taskCaller`。Runtime 在同一 WI 锁内重新检查，包括验证子进程实际启动和缓存漂移回退；无上下文调用不得继承配置中的 actor。Task 模式尚不支持的旧收尾登记明确拒绝。资源目标目前要求与预授权仓库及 base 一致的 GitHub PR URL；归档后绑定新资源，不改写原授权 Contract。

恢复会话时使用单 WI 的 CLI `work-item status --json --authorization-request <request.json>` 或 MCP `work_item_status.authorizationRequest`。严格请求含 `schemaVersion:1`、`caller`、`action`、精确相对 `paths` 和可选 `publicTarget`，不能与查询全部 WI 混用。响应分别说明授权、证据新鲜度、当前操作准入及 `nextAction`：继续、重验、解决当前门禁、由专用入口核验输入与阶段（`check_operation_boundary`）、检查宿主边界或停止。查询不是可缓存的许可证。范围内普通提交保留授权，但可能使测试证据过期；扩范围、权限、目标或验收／命令变化仍走原有本人或受限机械审阅规则。

交付完成、撤回或截止时间最早发生时结束授权。通过 controls 记录 `taskAuthorizationTermination`，含 `schemaVersion:1`、当前 `grantId`、`decision:"withdrawn"` 或 `"completed"`、明确 `caller`、`reason`。不可变绑定记录幂等，只缩小权限，不恢复授权、不制造业务成功。每个边界检查期限；剩余时间不足以容纳不可变的声明预算时，不启动子进程。已运行的操作在安全边界观察处理，不盲目回滚。

归档后仅允许已声明的剩余交付／资源操作；真实原生真人 close 后，只保留预授权的原生收尾发布和辅助清理，不能重新修改业务源码。收尾交付结束应记录 completed，撤回或到期则停止。真人关闭单独决定。本能力须显式选择，不能自批、替换共享 Runtime 或授予外部及生产访问权限。

Contract `scope` 可使用精确路径、`目录/**` 前缀，或在固定目录下的文件名组件中使用 `*`。`*` 不跨越 `/`；授权请求中的 `paths` 仍须是精确相对路径。Runtime 将具体路径成员判断与 pattern 重叠判断分开处理。危险或不支持的成员关系保持 unknown，不能授予授权；任何 `outOfScope` 匹配或无法排除的规则都会拒绝该路径。这样，同一 WI 的不同 digest 收据可由受限文件名模式覆盖，无须逐个把精确路径加入 scope。

## 受管的廉价前检入口

checkpoint 前先保存完整 typed 计划。验收编号使用 `S01` 等规范格式，描述放在场景正文；初始映射写成 `plan` / `unverified`。规范 `work-item validate` 与 controls 拒绝非法编号，计划映射不代表测试通过或真人批准。

本仓库声明验证使用：

```sh
"<已批准固定Runtime>" verify-managed --runtime "<已批准固定Runtime>" \
  --repo <源码根目录> --work-item <ID> --workers 1 --timeout-seconds <已批准有限上限>
```

入口读取规范校验和当前 `safeActions`，只在允许且必要时刷新 preflight，再执行源码检出中的全部三项规范预检：复用现有文档／读取预算、工作流与测试消费者一致性、action 固定版本检查。任一失败都在昂贵验证前停止；前检成功不是授权或可复用通行证。用量未知或计划场景未验证本身不覆盖 Runtime 准入。Task 模式显式传 `--task-caller`，不推断身份。`--plan-only` 直接交给 Runtime，不启动前检或项目验证。入口不接受任意命令覆盖；裸 CLI／MCP 没有隐式仓库脚本钩子，hosted CI 显式组合相同源码侧前检。

### 显式用量来源与覆盖

`work-item usage import`／`work_item_usage_import` 只导入显式提供的 `openai-response-json-v1` 单个已完成 response JSON，在既有写锁内一次读取并校验摘要。计数来自来源记录，来源真实性仍为 `caller_claim`，不是受信适配器或完整任务总量；重放绑定原 response 身份与原字节。不把累计会话总数当单次调用，不读宿主会话目录、不调用 provider、不估算缺失计数。实际用量无法取得时显示 `unknown`、原因、覆盖及截止时间；Markdown、简短与完整 Outcome 一致。冻结原生报告不改字节或截止时间，历史缺字段显示 `historical_usage_not_recorded`，不从当前记录补零或补值。

`start` 的 `startAdvisory.executionChecklist`（使用 `--prepare` 时位于 `start` 内）和 `preflight` 的 `executionChecklist` 会列出当前 Contract 所需的准备工作。按需使用文档路径、frontmatter 和干净 parity 模板，在推进候选前处理提示。范围变更后重跑 preflight。`outside_declared_scope` 不是编辑许可，没有准备问题也不等于验证通过；后续回执必须在对应阶段实际取得。 范围涉及公开 CLI 帮助时，`publicHelpPreparation` 提前列出三语命令目录和已注册的 `ci_public_help` 命令。修改公开命令后先更新目录并在本机运行这项检查，再交给 CI。CI 门禁仍独立执行。

如果范围影响已登记的推送前回归，开工清单的 `prePushChecks` 会提前列出原因和 Cargo 命令。正常准入后，`verify-managed` 按实际变更选择并限时运行这些测试；有失败或源码在运行中改变，就不启动项目验证。无关变更和 `--plan-only` 不额外执行，托管 CI 与正式发布门禁也不省略。

如果清单显示 `gatePreparationAdvisory`，先看原因和下一步。门禁信息缺失、不可读或不一致，不代表通过。无关工作可以继续；恢复可信清单或改用匹配的运行时后，复查原 WI。不要执行未审查清单里的命令。

文档范围授予编辑权限，不自动要求登记工作项。宽泛的文档通配符不触发登记；精确指定台账文件、显式策略或已有登记仍按原规则校验。只交付源码时，推送前对同一候选提交的干净检出执行检查，不要复制本机工作项或回执来让检查通过。

```text
ai-cockpit __governance-integrity-source-only --repo . --report target/governance-integrity-report.json
```

验证回执的 `status` 只作准备提示。`pending_generation` 表示还没有可用回执，不代表某个任务正在运行。只有原有验证器接受与当前 Contract、源码快照及 Runtime 绑定的回执，才显示 `ready`；`stale`、`contradictory`、`unknown` 都不算就绪。实际验证后，如果下一步已是 `finish`，直接看 `work-item status --json` 的 `verification` 和 `evidenceFreshness`，不用重跑 preflight。最终门禁仍独立检查。
