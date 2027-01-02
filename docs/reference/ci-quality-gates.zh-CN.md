---
author: Ray
title: CI Contract 感知质量门
description: 动态 CI 路由及其 Rust 原生 Contract 质量门。
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# CI Contract 感知质量门

开发 CI 根据实际 Git 差异和门禁清单登记的依赖选择检查。路由回执绑定清单、Git 基线和候选提交、变更路径、Contract 路径和摘要，以及按序排列的门禁 ID。无法确认影响范围时保守扩大，不当作跳过。Release 独立全量重跑，不复用开发结果。详见 [CI 与 Release 证据](ci-release-evidence.zh-CN.md)。

首次对 Pull Request 启用此工作流前，受信的基准提交必须已包含 Rust
`__resolve-work-item` 命令。CI 从该固定基准构建并检查解析器。
Pull Request 不能提供用于检查自身的解析器。

## Rust 原生路由与门禁

对于存在 active Contract 的 Pull Request，CI 在执行仓库命令
前运行只读 Rust gate：

```text
Rust 原生路由与门禁计划
        ↓
Rust Contract 门禁（只读）
        ↓
Rust 原生门禁运行器与选定的检查
```

Rust gate 校验 regular Contract 文件、repository identity、base revision、
当前 snapshot、typed Contract 不变量、按 policy 绑定的
intent/scenario/operation/stage 路由，以及当前 Agent-Risk/preflight 投影。
它输出带稳定 receipt digest 的 `repository_contract_quality_gate` JSON，包含
decision state、verification tier 和 evidence assurance。黄色或红色结果以
非零退出，不能授权执行仓库命令。

这是启动前门禁，不判定生命周期已完成。它检查进入阶段所需的证据，不证明后续
发布、公开导入或清理结果。只有[命令参考](commands.zh-CN.md)中 Work Item controls
所述的类型化阶段策略明确允许时，自定义证据才可以推迟到完工阶段。

如果启动前需要人工 preflight 审查，entry gate 会复用 Work Item Summary
记录的 canonical preflight decision digest。阶段特定的 quality 投影不会
创建第二个审查绑定；Contract 或源码 snapshot 变化仍会使审查失效并 fail closed。

实际路由、门禁选择和运行器以[质量工作流](../../.github/workflows/ci.yml)为准。
Contract 门禁不替代发布预检工作流。

质量 workflow 运行于 Pull Request 和 `main` push；feature branch push 只由 Pull Request
workflow 覆盖，避免同一提交产生两套互相竞争的质量结论。当 push 事件包含一个 active
Contract 时，route 使用 Contract 记录的 base revision，
而不是 `github.event.before`；这样 push 检查与同一 Work Item/PR 的 base 保持一致，
不会产生重复的伪失败，而 Pull Request 事件仍然是 review authority。

只改检查的显示名称时，保留清单的 `id`。在独立受入的决定中记录原 ID 与替代项的对应关系。确认替代项承接原职责、适用输入、执行条件及平台覆盖。护栏拒绝复用已退役的 ID。

## 运行收敛与过渡边界

Pull Request 运行共享 workflow/PR 并发组，并且只对 Pull Request 事件启用
`cancel-in-progress`。因此同一 PR 的新提交会取代旧运行；`main` push 和不可变的
release workflow 不会被这条策略取消。首个任务负责计算路由。只有已验证的平台选测确认无影响，才跳过 Windows 和 V1 oracle；选测失败时保留保守回退，不能记为通过。

选择 gate 之前，route 会在 active Work Item Summary 存在时检查它。`checkpointed` 或
`finish_ready` 必须恰好有一个 checkpoint，`finish_ready` 还必须有绿色 preflight。
失败、过期、格式错误或不可能的过渡标记会在 hosted repository gate 启动前停止。
失败使用稳定代码（例如 `lifecycle_transition_invalid` 或
`lifecycle_transition_stale`）和有界 remediation；route 绝不会把未知状态变成许可。

gate runner 会捕获命令输出，不再把每个 fixture 预期的负向诊断逐条重放。失败报告包含
按根因去重的 `failureRoots`（根因代码、受影响 gate ID 和 remediation）；原始命令输出
不会被计为第二个失败。通过的 repository-gate receipt 保持原有 schema，因此仍可作为
post-finalize evidence。

普通门禁命令与 Cargo 包分组都有各自的时间限制。Linux 门禁步骤与整个作业的期限
分别由[质量工作流](../../.github/workflows/ci.yml)定义。门禁超时会记录门禁 ID 和诊断
并判失败，不会将缺少证据的依赖检查视为通过。

普通 PR 中，如果无法从实际被测的改动确认包的归属，必须检查整个工作区，
Linux 仓库门禁与工作区测试在同一台 Ubuntu runner 上的 `quality` 作业内执行。
作业使用已配置的本地 worker 调度方式，在执行仓库门禁后验证工作区包覆盖回执。
完整证据仍要求检查通过，并绑定同一源码、验证路由、工作流运行和尝试编号。
只验受影响包的路径和 Work Item 路径保持原样；Release 仍独立运行全量检查。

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

`windows-runtime-suites` 只申请一台 Windows runner。入选的 `boundaries`、`repository-library-lifecycle` 和 `repository-library-remaining` 由本机隔离分片执行；只有确认 CPU 和内存够用才开第二个槽位。只有一个槽位时，仍会跑完所有入选角色。无法确认影响范围就跑全三项，`windows-runtime` 核对每个角色本次尝试的成功凭证；缺失、失败、取消或其他运行的结果都不计入。

只用等价真实 CI 比较收益：相同路由、全部命令、runner／toolchain 和源码／原生材料通道，记录 route、quality、两分组和汇总耗时，以及端到端与 runner 累计时间。隔离分组可能重复编译。结构并行已实现，实际提速与成本在可比、已授权 hosted 证据出现前仍未测量；不能拿实现任务与纯文档收尾互相充当基线。

## 查看普通托管 CI 的诊断

普通 Linux 质量作业、Mac 工作区分组和 Windows 套件汇总在原生摘要工具可用时，会列出
已观察的阶段。失败时指出跟踪范围内第一个**已确认失败**的阶段。跳过、取消或未观察
都不算通过；未确认的测试提交也不能用工作流候选提交代替。摘要用于定位问题，不能
代替作业回执，也不是发布通过的证明。

已提交源码的门禁会检查 Rust 安装参数和 workflow、job、step 三层 YAML 中解码后的
`RUSTUP_TOOLCHAIN`。若显式覆盖，必须与已提交的 `rust-toolchain.toml` channel 完全
一致；也可以不覆盖。Mac 原生工具核验后选择成对的 Cargo 和 Rustc，不受这一 YAML
规则限制。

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
