---
author: AI Cockpit maintainers
title: Policy 驱动的 Verification Planner
description: 说明 Policy 与 Stage 如何生成可追溯的 Verification plan。
audience:
  - adopter
  - contributor
  - maintainer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Policy 驱动的 Verification Planner

Planner 按 Organization、Project、Work Item 的顺序消费显式 Policy layer。
Policy rule 可以携带 `VerificationRequirement`，其中
`requiredTier` 与 `requiredAssurance` 相互独立。`T3` 只表示需要更强的
Verification，不表示 ProviderVerified 或 EnterpriseVerified evidence。

对于选定的 operation 与 stage，Planner 要求：

- 每个输入 Policy layer 都有匹配 rule；
- requirement 有效，并引用来源 policy id；
- stage reference 与请求 stage 匹配；
- 请求 protected gate 时，必须存在对应 gate reference。

缺少 rule 或 reference 时 fail-closed。下层 Policy 可以增加 evidence 或
提高 tier/assurance，但不能削弱上层要求。Planner 输出记录来源 policy id
与 escalation reason，因此 required tier 不会隐藏在 operation 名称规则中。

Planner 只定义 Verification requirement，不创建人类授权、provider
assurance、依赖完整性、执行复用或性能豁免。

对于已经 checkpoint、当前 preflight 非 red，且 Contract 与 repository
snapshot 身份匹配的 active Work Item，如果 Summary 尚没有 typed required
check 条目，Runtime 可以先执行一次 Contract 声明的检查。这只是首次验证的
执行边界，不是 passed evidence；`finish`、`archive` 和 `close` 仍必须使用
正式的 identity-bound receipt。失败、重复、过期、外部来源或格式错误的条目，
仍会在启动任何项目进程前阻断。

归档的 approach artifact 绑定到各自的 archive manifest。当前工作项状态由 active artifact 表示。

## 源码覆盖率

覆盖率记录哪些代码实际执行过，不证明测试断言了正确的结果。Core 通过可选的 Cargo
别名报告行和区域覆盖率。参见[可选工具安装](../../CONTRIBUTING.md#optional-source-coverage)。
普通测试和发布不安装工具、不采集覆盖率。

```text
cargo coverage -p cockpit-core --show-missing-lines
cargo coverage -p cockpit-core --json --output-path target/source-coverage.json
```

需要整仓基线时，用 `--workspace` 替换 `-p cockpit-core`。只比较目标平台、功能开关、
范围和选测条件一致的结果。局部报告不代表整仓或五个平台。稳定模式不采集分支覆盖率或 doctest。
只用当前源码成功生成的报告；失败后磁盘上的旧报告不能复用。报告放在 `target/`，不进源码包。

覆盖率采集与 Outcome 摘要仅对 Core 自身启用。不扫描对象仓库的工具，不读取其覆盖率
报告，也不新增门槛。对象仓库已有 CI 和必需检查不变。

在 Contract 记录本次受影响的具体场景和预期结果。关键分支没有执行就补行为断言；覆盖率
数字不替代 Gate、Verus 或已有发布检查。日常仍按影响范围选测，发布仍全量验证。

Core 维护者可在本机验证环境中，把 `AI_COCKPIT_CORE_COVERAGE_ROOT` 一次设置为受信
检出目录的绝对路径。托管 CI 和 Release 不触发。本机 CLI 仅在必需的整包验证实际运行
通过后，额外采集本次已通过且受影响的 crate；没有命中采集范围就不启动程序。
采集使用独立临时构建目录，上限 90 秒，结果不影响灯号和原有验收。
Outcome 汇总变更文件的覆盖盲区，以及 Contract 中未关联必需检查的场景。
这两种提示都不是场景失败的证据。旧报告不当成当前结果；
归档后由已有 Outcome 投递携带当时冻结的摘要。
