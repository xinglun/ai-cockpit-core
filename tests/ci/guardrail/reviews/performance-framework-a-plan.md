---
author: OpenAI Codex
title: 性能框架 A 阶段独立计划接受报告
description: 记录四个测试文件和三个合成自检的独立计划受入。
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# 性能框架 A 阶段独立计划接受报告

**决定：接受修订后 Decision 的 A 阶段计划。** 评审者为与 Claude 实施者分离的 OpenAI Codex AI 工程评审会话。评审时间 2026-12-29T11:19:54+09:00。

评审对象为 `c7deb6706d14183ff06d617767001d9933c06d2a` 的 `tests/ci/guardrail/decisions/performance-framework.json`。正式基准为 `2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd`，启用父为 `65413883bc599a67ccadcee2f6a09854445c4850`。加入受入记录之前的 Decision 文件 SHA-256 为 `bc0658c461cdcaec39284dc05e497ac049390fe5d44a633723cc5db14f907f70`。既有只读工具复算的项目 plan-digest 为 `7b384c27a7954850d17f494f05bcbf0490f3fd25c82672237167f233891a7b2d`。四个实施目标在基准和计划提交均不存在：

- `crates/cockpit-cli/tests/wi_performance.rs`
- `crates/cockpit-cli/tests/wi_performance/operations.rs`
- `crates/cockpit-cli/tests/wi_performance/probe.rs`
- `crates/cockpit-cli/tests/wi_performance/report.rs`

范围限普通采集、报告和静态操作清单。默认恰好三个自检：一个冒烟测试和两个纯数据测试。冒烟只串行读取预构建 CLI 的版本及操作帮助，子进程至多 12 个，设计每进程限时 10 秒，不执行操作清单中的业务命令，不启动 Git 或创建仓库。原统计和资源模块作为库复用，`benchmark_io` 不包含测试，原峰值内存模块不引入。CPU 与块 I/O 只按现有串行回收子进程口径报告。峰值内存、锁等待、系统冷缓存及没有采集能力的指标报不支持。

B/C 不在本记录范围。WI 夹具、生命周期数据集、中大规模测量、内存采集、生产代码、门禁、保护、清单、证明和其他决定均未受入。四条路径仍待实施。候选的三项自检、默认测试清单、资源边界、编译与门禁均未运行或验收。本报告只确认前向计划。
