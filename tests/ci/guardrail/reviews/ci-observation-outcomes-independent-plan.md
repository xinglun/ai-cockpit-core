---
author: OpenAI Codex
title: CI 观测计数重提前向计划独立接受报告
description: 记录合规起点上单文件普通 CI 与 Release 观测统计的独立计划受入。
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# CI 观测计数重提前向计划独立接受报告

**决定：接受此单文件普通观测重提计划。** 评审者为与 Claude 实施者分离的 OpenAI Codex AI 工程评审会话。评审时间 2026-12-29T12:01:05+09:00。

- 计划对象 `8be383640c7f493b040b4ca7fbbd67ad13c8cb8d`，直接父为 `65413883bc599a67ccadcee2f6a09854445c4850`，正式基准为 `2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd`。唯一目标 `tests/ci/gate-plan-artifact/src/workflow_observation.rs` 在基准、父和计划均为 `100644 917b65009ad996724ce843de2e513c41bc2250d4`。原 Decision 文件 SHA-256 `42e667f708aea022b11a374dc13b85e5689cfd9fdaf140eba6879fe43d1c4977`，原版工具复算 plan-digest 为 `01ea7cd977035cc768b1a74dcac3d4c9e428adaf461bdfb57cd0d8d463ce216c`。
- `jobTally` 和 `stepTally` 统计既有按尝试查询的返回范围。缺失或 null 的 `run_attempt` 按原口径纳入，显式其他尝试排除；计数不宣称逐作业另有尝试归属证据。各状态之和应等于分母，仅 red 且结论 timed_out 进入 redTimedOut。缺失或 null 的 steps、空列表和已列步骤分开，三个计数之和等于作业数。
- 兼容性限新增三个报告字段。保留原 12 个字段及其值的计算方式、schemaVersion、coverageClaimed false、观察工作流、最终判定和全部既有门禁。未验证外部消费者能否接受附加字段或真实提供方数据。
- 原型 `cf162166d2215a233f1ada4dcc984475f68bed17`、树 `cf74082403aae6dc79d556e6d8c290709f171479`，仅供评审。其新增纯数据用例覆盖 run_attempt 缺失、null、明确不匹配以及原顶层字段集合。Claude 自测 3/3 及 Clippy 退出 0，各归该原型。本次没有重跑原型或将其后代关系当成合规先行。真正实施候选须从本次受入提交显式继承，在正常流程下重验字段与统计口径，再另行独立内容审核。旧 `313601e` 的父链结论保持。

本次未运行工作流、访问提供方、编译、测试或实施源代码。没有改变规则、门禁、权限、固定来源、原型或旧记录。verificationGate 仅标识本报告相关的文档门禁。
