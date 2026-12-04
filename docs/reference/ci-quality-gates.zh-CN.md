---
author: AI Cockpit maintainers
title: CI Contract 感知质量门
description: 动态 CI 路由及其 Rust 原生 Contract 质量门。
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: pending-clean-source-verification
---

# CI Contract 感知质量门

AI Cockpit 使用资源感知的质量路由。路由是动态的，并不意味着每次变更
都无条件执行最昂贵的检查：

- `light`：文档-only 变更的聚焦检查；
- `standard`：增加源码、测试和 workspace 检查；
- `strict`：治理、workflow、release-owned、高风险和未知表面必须使用。

阶段下限和风险升级可以提高 profile。请求的 profile 只能升级自动结果，
不能降低它。规范 manifest 仍然定义命令清单；route receipt 绑定 manifest、
Git base/head、变更路径、Contract 路径/摘要和有序 gate ID。

首次对 Pull Request 启用此工作流前，受信的基准提交必须已包含 Rust
`__resolve-work-item` 命令。CI 从该固定基准构建并检查解析器。
Pull Request 不能提供用于检查自身的解析器。

## Rust 权威与 Python shadow

对于存在 active Contract 的 standard/strict Pull Request，CI 在执行仓库命令
前运行只读 Rust gate：

```text
Python 路由/manifest 计划
        ↓
Rust Contract gate（权威，不写入 .ai）
        ↓
Python gate runner 与 Cargo/static checks（shadow 对照）
```

Rust gate 校验 regular Contract 文件、repository identity、base revision、
当前 snapshot、typed Contract 不变量、按 policy 绑定的
intent/scenario/operation/stage 路由，以及当前 Agent-Risk/preflight 投影。
它输出带稳定 receipt digest 的 `repository_contract_quality_gate` JSON，包含
decision state、verification tier 和 evidence assurance。黄色或红色结果以
非零退出，不能授权执行仓库命令。

这是启动前 gate，不是生命周期完成 gate。`requiredEvidenceClasses` 仍然是
生命周期要求，但 evaluator 按阶段判断：preflight、checkpoint、验证刷新和
`finish` 只强制当前源码验证边界能够取得的 evidence。只能由后续发布、公开
adopter、关闭或清理阶段产生的 evidence，会在实际能够取得它们的
`archive`/`close` 阶段检查。这样 `finish` 不会依赖未来阶段才存在的事实。

如果启动前需要人工 preflight 审查，entry gate 会复用 Work Item Summary
记录的 canonical preflight decision digest。阶段特定的 quality 投影不会
创建第二个审查绑定；Contract 或源码 snapshot 变化仍会使审查失效并 fail closed。

在收敛阶段保留 Python 路由和 runner。只有 hosted shadow 对照证明语义一致后，
后续批次才可以删除重复 policy。此 gate 不实现参考源完整 workflow 矩阵、依赖
planner 或 release-preflight 顺序。

质量 workflow 运行于 Pull Request 和 `main` push；feature branch push 只由 Pull Request
workflow 覆盖，避免同一提交产生两套互相竞争的质量结论。当 push 事件包含一个 active
Contract 时，route 使用 Contract 记录的 base revision，
而不是 `github.event.before`；这样 push 检查与同一 Work Item/PR 的 base 保持一致，
不会产生重复的伪失败，而 Pull Request 事件仍然是 review authority。

## 运行收敛与过渡边界

Pull Request 运行共享 workflow/PR 并发组，并且只对 Pull Request 事件启用
`cancel-in-progress`。因此同一 PR 的新提交会取代旧运行；`main` push 和不可变的
release workflow 不会被这条策略取消。动态 route 先在一个轻量 job 中规划；文档-only
的 `light` route 会跳过 Windows workspace job，`standard` 和 `strict` route 仍运行该 job。这是成本选择，不会降低所选 profile 的必需检查。

选择 gate 之前，route 会在 active Work Item Summary 存在时检查它。`checkpointed` 或
`finish_ready` 必须恰好有一个 checkpoint，`finish_ready` 还必须有绿色 preflight。
失败、过期、格式错误或不可能的过渡标记会在 hosted repository gate 启动前停止。
失败使用稳定代码（例如 `lifecycle_transition_invalid` 或
`lifecycle_transition_stale`）和有界 remediation；route 绝不会把未知状态变成许可。

gate runner 会捕获命令输出，不再把每个 fixture 预期的负向诊断逐条重放。失败报告包含
按根因去重的 `failureRoots`（根因代码、受影响 gate ID 和 remediation）；原始命令输出
不会被计为第二个失败。通过的 repository-gate receipt 保持原有 schema，因此仍可作为
post-finalize evidence。

托管环境的普通验证命令每项上限 900 秒。工作区包验证按 Cargo 分组计时，
Linux CI 的整个门禁步骤另有 180 分钟兜底。门禁超时会记录门禁 ID 和诊断并判失败，
不会将缺少证据的依赖检查视为通过。

如果 workspace package tests 失败，package receipt 会记录失败包、退出码和有界诊断尾部，gate receipt
也会携带这些事实，供第一次恢复尝试直接定位。`reference_inventory_mismatch` 只保留给 canonical
reference-inventory gate；无关测试输出中偶然出现这些词，不会改变根因分类。

runner 报告还绑定 `executionOrder`、`launchedGateIds` 和 `reusedGateIds`。任何
preflight 错误都会在启动 gate 命令前写入；每个 gate 后都会原子写入执行 checkpoint。
依赖失败只阻断依赖它的 gate。解决中断或失败后，重新运行选中的 gate。
报告保留检查点和超时诊断。

开发影响检查通过 Rust `local-gates` 执行受影响的门禁，并保留绑定的 impact plan、门禁结果和中断检查点。
本地默认单门禁时限为 300 秒。托管开发在现有作业时限内显式设置单门禁 900 秒。

对象工程通过自己的 `.ai/` 与 Contract 继承相同的 route 和过渡边界。共享 Runtime 与
policy manifest 位于工程外部；Work Item 状态、Evidence 和失败回执保持仓库本地隔离，
不会与本项目共享。

## 以源代码为中心的快照身份

仓库快照身份以源代码为中心并绑定 Repository Context：绑定已跟踪的源代码树和非 `.ai` 的工作树事实，
排除 Git `HEAD`、绝对工作树路径以及仅治理用的 `.ai/` 提交。这样，验证成功后
正常提交 Contract、Summary 和 Outcome 记录不会使证据失效，同时源代码变更仍
不能复用过期证据。

## Evidence 与发布边界

CI gate 是针对 reviewed change 的源码构建检查。它记录 Runtime identity 供诊断，
但不是公开 Release artifact。Release 和 adopter 验收仍必须使用不可变下载 tag、
archive/binary 校验、SBOM/provenance 及发布验收 harness。
CI gate 永远不写入 `.ai/` 的 Contract、Summary、checkpoint、verification 或
decision；这些可变记录仍只由 lifecycle 命令产生。

对象工程也遵循同一边界：共享 Runtime 在工程外部，每次请求显式携带 `--repo`，
仓库 Evidence 保持隔离。


## 廉价前置门与有界 Windows 分组

CI `route` 在共享 Rust 编译前执行 `tests/ci/repository-prechecks/Cargo.toml` 的 Rust 启动器。release 输入计划先检查工作流源码，release preflight 在构建路由工具前检查精确不可变的 release-source；复用来源本身的现有检查，旧源码不要求包含新包装脚本。hosted 声明命令前使用同一前置门。规范 manifest 保留全部既有门禁并增加廉价前置门及其回归；每个所选门禁传递依赖此前置门。失败会阻止依赖命令，不能算覆盖通过；源码、manifest、route 和命令绑定不变，旧或外来的成功报表不是隐式复用授权。

`windows-runtime-suites` 将全部十三条原 Rust 命令分到隔离的 `boundaries` 与 `repository-library` 两组，`max-parallel: 2`、`fail-fast: false`，每条恰好执行一次，包括完整 repository lib 和严格 workspace Clippy，不用子集代替完整覆盖。仅成功后写入的标记绑定分组、仓库、本次 run／attempt 及原 source／tested receipt；失败时仍上传诊断 revision。稳定的 `windows-runtime` 检查必须确认整个矩阵成功且两个同轮原生材料／成功标记一致。缺失、失败、取消或外来材料均拒绝报绿；light 路由跳过 Windows。不增加测试结果缓存、action 或凭据。

只用等价真实 CI 比较收益：相同路由、全部命令、runner／toolchain 和源码／原生材料通道，记录 route、quality、两分组和汇总耗时，以及端到端与 runner 累计时间。隔离分组可能重复编译。结构并行已实现，实际提速与成本在可比、已授权 hosted 证据出现前仍未测量；不能拿实现任务与纯文档收尾互相充当基线。

## 托管工作项的准入配置

此源码分发包不包含可信的托管 caller provider。活动工作项路径要求 Contract
提供 `governanceProfile.taskAuthorization` 策略及 Runtime 能力
`bounded-task-authorization`，随后因本分发包尚未集成经过认证的 caller provider
而以 `task_authorization_bootstrap_blocked` 停止，不会启动受保护的验证器。维护者必须为新仓库配置策略并接入独立可信的 caller 来源，之后才能启用该执行路径。CI
显示名、对话文本和生成的 caller 文件都不是授权证据。

对于以默认分支为目标、绑定活动 Contract 的 PR，作业获准并生成同作业的新鲜验证回执后，
Rust 仓库门禁使用匹配的 Contract 门禁报告和实际测试的合并检出来检查文档治理。
活动 Contract 和 Summary 必须与 PR 源提交一致；治理检查所观察的路径只允许多出
该作业已核验的回执。

## 可选的认知收益语料

源码分发包不内嵌历史 Work Item 选择器。可选历史评估读取显式文件
`.ai/evaluation/cognitive-benefit-cases.json`，其 schema 版本为 `1`，并且以下每种任务必须
恰好有一个 `workItemId`：`normal-completion`、
`verified-pending-human-decision`、`scope-exceeded`、
`evidence-expired-or-identity-mismatch`、`test-weakening-signal`、
`unverified-scope` 和 `historical-closed-task`。所选 ID 必须唯一，并符合 `WI-` 标识格式。
没有选择器文件时，可选语料状态为 unavailable，且不声明覆盖率。有效且完整的选择器文件
若所选归档全部缺失，也得到相同的 unavailable／无覆盖率结果。部分、格式错误、不安全或
无法读取的选择，以及只存在部分必需归档的语料，都会使 gate 失败。直接运行 Rust
cognitive-benefit 评估时必须提供有效选择器文件；它不会从旧源码常量推断语料。
