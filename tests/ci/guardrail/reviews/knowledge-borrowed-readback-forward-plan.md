---
author: OpenAI Codex
title: Knowledge 借用查询独立计划接受报告
description: 记录两文件普通借用查询及 owned 兼容性计划的独立受入。
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Knowledge 借用查询独立计划接受报告

**决定：接受确切的两文件普通库查询前向计划。** 评审者为与计划作者及实施者分离的 OpenAI Codex AI 工程评审会话。时间 2026-12-29T11:47:46+09:00。

- 评审对象是 `bd883c9d27b8e4ba1711020cbd516fb2eb9682f0` 的 `knowledge-borrowed-readback-forward` Decision，原文件 SHA-256 `92ff14f3381a059a2d83cce7431ce568c70c33399cdbad0a977a6a8024d34052`。原版工具复算 plan-digest `1b60a7c584fa2289346e3ee9c136fab081541dcfc3ac2a5a751cebfd5c291951`。
- 直接父 `f7308724b7ca9306d6b06f828c2f36f50b18ffca`、树 `a66e0cbdb1ad03d882416aa15f2edb40fe3ebbc4`。正式基准为 `2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd`。两目标在基准、父与计划中均相同：`crates/cockpit-knowledge/src/lib.rs` 为 `100644 2376dad06843704a5f34a57b68c09ec6559164f1`；`crates/cockpit-knowledge/tests/query.rs` 为 `100644 9b91a867b16c61d96aed56c4775c3e7c0b84f7f2`。原检查只有待独立受入及两路径尚未实施的诊断。
- 原 `query` 与 `query_with_metrics` 的签名、owned 结果、候选访问计数和全部既有断言须保留。并行增加只读借用入口，比较顺序、精确及缺失过滤、空结果、旧索引重复记录、序列化字节、候选访问计数和实际索引引用。候选访问计数按既有定义审查，包括无过滤分支的旧索引去重计数；它与输出记录数不一定相同。
- 两个 CLI 调用路径 `command_execution.rs` 和 `main.rs` 均排除。实际采用借用入口须另行计划与原来源责任方审阅。保持原归档测试、旧接受、授权、Permit、规则、登记、保护、证明和门禁。旧实现仅供参考，不挪用旧结果。将来固定候选须独立核对内容，运行完整普通 Knowledge query 和 CLI Knowledge 目标；本次未编译、未运行测试、未验证性能，也未签内容验收。
