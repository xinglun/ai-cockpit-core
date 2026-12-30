---
author: OpenAI Codex
title: Knowledge 借用查询独立内容接受报告
description: 记录两文件普通借用查询的内容核对、兼容性断言与独立实测结果。
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Knowledge 借用查询独立内容接受报告

**决定：接受固定候选的两文件普通库查询内容。** 评审者为与实施者分离的 OpenAI Codex AI 工程评审会话。时间 2026-12-29T12:16:31+09:00。

- 候选 `d54bde19d5c58f17e0b619543f170787cdf5d72c`，树 `ccfd5c9a6a0d4e846414b64e8bfe1cda3c9188c7`，直接先行 `planRevision` 为 `91b93d5a501ac45e4cd52f88d63e2a9054acd49e`。原先行报告 SHA-256 `e9f6072f1a8db5e94028a43b9893ec98bda6b5e372ffac5ace6c452d1d8f52b9`，计划摘要 `1b60a7c584fa2289346e3ee9c136fab081541dcfc3ac2a5a751cebfd5c291951`。
- 实施范围为 `crates/cockpit-knowledge/src/lib.rs`，模式及 blob `100644 78c272561bafe7f99cfa20978bf2f12b3d410b55`，及 `crates/cockpit-knowledge/tests/query.rs`，模式及 blob `100644 77a990bd9fa9ed3d37a08b6ea132c54f54612ea5`。两条 owned API 的签名和返回类型保持。共享选择过程仅改变从同一索引记录产生 owned 或 borrowed 返回值的方式；候选访问计数保留原逻辑。测试保留原独立断言，并核对空匹配、缺失过滤、选择性查询、旧索引、重复与偏斜数据的有序序列化字节、计数及引用确实来自索引。两个 CLI 源路径和已受入归档测试未改。
- 在独立固定副本及独立 target/build，以 Cargo/Rust 1.100.1 离线执行 `cargo test --locked --offline -p cockpit-knowledge --test query -- --test-threads=1`，14 通过、0 失败、0 忽略，退出 0，耗时 38.854 秒。执行 `cargo test --locked --offline -p cockpit-cli --test knowledge -- --test-threads=1`，2 通过、0 失败、1 个原子进程夹具默认忽略，退出 0，耗时 242.063 秒。HEAD/tree 前后一致且工作区干净。编译槽 12:10:54 JST 取得，12:15:36 JST 释放。
- 原始日志 `evidence/codex-independent-knowledge-archive-d54bde1-20261229-121054.log`，SHA-256 `2b149a2c5a3d488ae8fb39c6c5732b41dcfbf53d4cc10c4df3ec526f652da963`。内容记录摘要为 `3410eeea53c2e178af5627e38f0f5d0da209f7951d9b6a2b8b17772e808bdb77`。

此接受仅涵盖实测固定候选的普通库内容，未采用借用入口改变 CLI，也未运行或声称 CLI 性能提升、全仓测试、门禁变更、正式证明或 Release 通过。原分支与证据各归原对象。verificationGate 仅标识文档门禁。
