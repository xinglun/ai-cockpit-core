---
author: Ray
title: "性能验收夹具"
description: "说明如何选择代表性负载，以及如何区分性能诊断与正式发布验收。"
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# 性能验收夹具

运行 `cargo test -p cockpit-cli --test performance -- --nocapture`，测量温热
`status` 启动和中型仓库观察。测试输出会记录样本数、中位启动时间、读取文件数和
观察耗时。

knowledge crate 还包含 10,000 条记录的无关依赖查询：断言
`historical records accessed = 0`。有界验证回执记录
`nodesPlanned`、`nodesExecuted`、`nodesReused`、`gitCalls`、`filesRead`、
`filesHashed`、`processesSpawned` 和 `elapsedMs`。

<50 ms 的 status 与 <100 ms 的增量观察是发布目标，不是无证据的声明。发布门禁必须
把目标平台的实际 benchmark 输出附加到证据包。

Runtime 提供带 identity 的 `PerformanceBaseline` 记录，必须包含
`runtimeVersion`、`runtimeDigest`、`repositoryId`、采集时间、样本和明确预算。
旧 schema 1 夹具使用 Rust `cockpit-performance-regression-gate` binary 和 baseline/candidate JSON；它会拒绝缺失样本、
零迭代、identity 不一致和预算回归。该 gate 只消费已采集 evidence，不会构建源码 fallback。
schema 2 是由 `cockpit-performance-regression-gate --p0` 单独检查的 P0 evidence 契约：baseline 和 candidate 的
Runtime 版本/摘要可以不同，但 repository identity、repository snapshot、证据完整性和可比较环境必须绑定。
预算必须明确指定 `warm.p50Ms`、`warm.p95Ms` 或 `warm.p99Ms`；不可靠分位数直接导致 gate 失败，不能回退到
`elapsedMs` 或其他分位数。

Schema 2 的发布级采集与比较对预算使用的每个分位数（`p50`、`p95`、`p99`）都要求至少 100 个有效 warm 样本。
更小样本仍可通过 `cockpit_verification::benchmark_stats::summarize` 用于诊断，但不能满足 P0 gate。
配对比较器 `cockpit-paired-performance-report` 按场景比较原始 warm 样本，输出 p50/p95/p99 差值和明确的噪声预算；身份或预算不可用时返回 `unknown`，不会把缺失测量当成零或收益。
运行 `cargo run --locked -p cockpit-verification --bin cockpit-paired-performance-report -- --baseline BASELINE.json --candidate CANDIDATE.json --output REPORT.json`。

运行 `cargo run --locked -p cockpit-verification --bin cockpit-runtime-benchmark -- --summarize status '[120,20,22,21]'` 查看摘要。可追加第二个 JSON 数组来指定有效 warm 样本。Rust 接口为 `cockpit_verification::benchmark_stats::summarize(name, raw, valid_warm, release_grade)`。诊断 p50、p95、p99 分别至少需要 5、20、100 个有效 warm 样本。采集器在 Linux 上使用 GNU stat，在 macOS 上使用 BSD stat 和 diskutil 识别文件系统。

运行 `cargo run --locked -p cockpit-verification --bin cockpit-coordination-cost -- --repo REPO --binary RUNTIME` 记录三次只读协调检查。未通过参数或 `AI_COCKPIT_BIN` 提供 Runtime 时，样本标为 `unavailable`。

`cargo run --locked -p cockpit-verification --bin cockpit-concurrent-verification-benchmark -- RUNTIME REPO OUTPUT [ROUNDS] [CONCURRENCY]`

并发基准用同一个 Rust 可执行文件模拟快速、不同命令、失败、取消和慢请求，并负责启动验证进程、处理超时和写入报告。只比较工作负载命令身份一致的运行。

Verification scheduler 还支持每个命令的 resource weight 和显式 resource budget。
weight 为零或超过预算时 fail-closed；依赖顺序、受保护节点和 receipt reuse 语义不变。
Repository context 和 Runtime session 都是 request-scoped，不创建进程级 current repository。

状态和观察优化限定在当前请求和身份范围内，不创建全局仓库缓存，也不复制参考源的安装流程。

Rust 基准工具 `cockpit-runtime-benchmark <binary> <repo> <output.json> [iterations]
[work-item-id] [budgets.json]` 输出 schema 2 的端到端进程墙钟证据。它保留采样顺序，区分首次测量的
独立 CLI 进程、一次有界 OS 缓存预热后的独立 CLI 进程，并明确标记常驻 MCP 未测量。每条记录保留原始
样本、预热次数、样本数、分位数方法、Runtime/仓库身份、仓库状态、数据规模、场景矩阵状态、阶段边界、
缓存失效原因和资源指标。同时记录解析出的 `rustc`、`cargo` 和 active rustup toolchain 身份；基线与候选的配对比较在 toolchain 不一致时拒绝。
Runtime 或平台无法可靠提供的实际读取字节、哈希字节、Git 调用数、子进程数和
峰值内存会标记为不可用，绝不填零。该工具要求外部可执行普通文件，记录 Runtime 报告的身份和文件 SHA-256，
原子写出结果，绝不构建或回退到源码。单次迭代 sanity run 不得用于 p95/p99 声明；发布 gate 必须再用
经过明确审查的 budget 文件调用 `cockpit-performance-regression-gate --p0`；旧 schema 1 夹具使用 Rust `cockpit-performance-regression-gate`。

P0 场景矩阵包含小型/大量文件的干净仓库、单文件/多文件/大文件修改、大量历史 Work Item、多个并发验证
请求、常驻 MCP 重复查询以及无效/过期证据。一次调用绑定所提供的仓库，未选择的场景报告为 `not_measured`，不会
伪造结果。只有仓库事实证明场景形状时才会标记为已测量：`small-clean` 要求干净且最多 100 个 tracked
文件，`many-files-clean` 要求干净且至少 1,000 个 tracked 文件，`single-file-change`/`multi-file-change`
要求恰好一个/至少两个变更路径，`large-file-change` 要求存在至少 1 MiB 的变更文件，
`many-historical-wi` 要求至少 100 个归档 Work Item。该工具不执行并发请求或常驻 MCP 传输，因此这两个
场景继续明确记录为 `not_measured`；`invalid-evidence` 只有在 evidence 路径发生变更时才测量，freshness 决策会保留在采集结果中。
提供 Work Item id 时，同一批 100 个 warm 样本还会单独测量机器可读的 Work Item status、
Outcome 和验证规划；这些是独立操作样本，不能替代实际执行或复用测量。
Contract→可评审、验证→finish 和合并后清理的周期成本仍单独报告，provider 步骤不可用时明确写出原因。
设置 `AI_COCKPIT_BENCHMARK_DIAGNOSTICS=on` 与 `AI_COCKPIT_BENCHMARK_CAPTURE_DIAGNOSIS=1`，可将只读 Runtime diagnosis 绑定到每个测量样本。该 diagnosis 是顺序执行的独立 CLI 边界，耗时会保留；用其他条件相同的 on/off 采集测量开销。Runtime 未提供的计数会带明确 unavailable 原因。
每个夹具/场景应单独采集 schema 2 文件，再交给配对报告；一次调用不会静默代替未选择的场景。
使用 Rust 命令 `cargo run --locked -p cockpit-verification --bin cockpit-development-cycle-cost -- INPUT.json OUTPUT.json` 读取独立的生命周期采集，分别报告 Contract→可评审、验证→finish 和合并后清理的原始样本、p50/p95、agent 操作次数与前置拒绝次数；provider 阶段缺失时返回 unavailable，不写零。

在 Linux 和 macOS 的串行 CLI 采样中，可记录内核为本次回收的确切子进程报告的常驻内存峰值（字节）。这个值可能含已回收后代的最大值，不是整棵进程树的同时峰值。其他平台或缺少绑定证据时记为不可用。它是诊断数据，不是已批准的内存阈值。
