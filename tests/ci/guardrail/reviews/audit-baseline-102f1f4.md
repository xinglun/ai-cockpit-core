---
author: OpenAI Codex
title: Independent baseline review of the accepted 102f1f4 integration
description: Exact-tree process review and predecessor verification for the approved Audit baseline successor.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent baseline review of the accepted 102f1f4 integration

OpenAI Codex performed this baseline review independently of the underlying integration implementation at 2026-12-30T17:44:22+0900. Ray authorized this exact isolated successor on 2026-12-30 at 17:41:53 JST.

- Accepted snapshot revision: 102f1f494f7fee773c7002349f5b15950ac0c681
- Accepted snapshot tree: ff3ba759396467a59d74ab3db58cc5b94c618fd7
- Previous accepted baseline revision: 2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd

The original checker evaluated this committed snapshot against its previous baseline and returned exit 0, zero violations and 328 frozen Gates. It classifies 25 changes as guarded source paths. The independent inventory below covers all 82 Git paths, including the three Outcome reference documents. Each of the 27 content paths matches one planned-first acceptance by mode and blob. The 18 decision records and 36 plan/content reports match their actual accepted ancestors. The remaining path is the existing baseline record, whose predecessor and accepted tree were verified by the original chain check. This is a process-only baseline transition using the existing checker and receipts. It does not certify release, native or hosted verification.

The appendix lists the source paths, plan and receipt revisions. Each referenced decision identifies the actual plan and content report in the committed tree.

```text
DECISION ci-observation-outcomes 11158d2f278a58e0fea7b6407030068ddd9b988b e6c2d883971a91a693f7c1255a20eb2cec2f049f
DECISION g11-mcp-start-schema-defaults-forward 54819a7e3c25fc4f7bcef6e6e3f599fc5d5e88a8 8db17e1ee15d5b7d39af0791814cb513978d6bec
DECISION g11-public-flags-forward 0f9a301e0a0afede0d5c7d1d0b258867669a3105 6307a3982a8ddd719865ea8fe6e517f4192f32fb
DECISION g11-start-text-arrays 0f17a76b326c03bbaf120bfe66186bc9a8fce606 4b9ae7198cc2e09644d8acd4d4767a830377b28b
DECISION knowledge-archive-regression-forward c81a615c3138c10dcc74d7aa19f06ede00ee9d2d f7308724b7ca9306d6b06f828c2f36f50b18ffca
DECISION knowledge-borrowed-readback-forward 91b93d5a501ac45e4cd52f88d63e2a9054acd49e 2bc3ba1ae5506a61d61a5fd478598c90f0eb4c93
DECISION m1-capture-fixtures-forward 907dd82c81a58b99271dd0d4343096d2d05d63e2 3ae1dac433ff58e2a427f986d9d3bf5e82bf790a
DECISION ordinary-audit-subtotal-aggregation be645789f356f9feac292117f44bd1961b84b434 f59399d462d088a59d86133eb93b06f3c848b2e0
DECISION ordinary-cleanup-observations c30407a3715c003f3360b5c2a16ab00bac756405 26bc3edaecd58d9851ef9bbdc48a3f1f219302eb
DECISION ordinary-outcome-header-example e5e3929bc82d558e6785f890f526e3e7d19e37db bc4972cf29ecdaaca02989a79ca2904116553fd5
DECISION p2-current-record-reopen 41feb4bcc1623f3634590ebfe980a8f755a7dea2 3c7d831383f066865e561d96d7250bb831d3d68d
DECISION p2-retained-observation 13846c4ddf973aed1fa063e918128254fd2fbddc dfa69605fde372220c01b4447f29f4ded21a35df
DECISION p3-capture-observation 36ff05a1e77d4dbfe716f66502a087a221fd3355 79b56be6f428f7a11f2a00d1a21caeeccd81cd1d
DECISION p3-evidence-file-reopen e3853cb588831f617da7ca43d84b826ac0a231a5 81c3c5ef8946d59292def7cc3a4c1c07bd0805dd
DECISION p3-mcp-evidence-restart 8b8f34f475dafeb1a034551f6170b95db8d18ba9 e9796387c2f41cb32f89cca2bb31995ef6e1338d
DECISION p3-plan-receipt-forward 53d06253f2831a0e376214e9d0d34837ec3c1db3 04ba55449814d411d54cdc0025f54a1d9247e0ee
DECISION performance-framework 6bdf0375ec75d9976c580eca4dd01d8dbb6bca93 cf26f690559511b4d0e0555428970fd21b13b8a2
DECISION receipt-readback 0c79d7c179e72d26ade61758378dc4762a1b37df df8fa6d38d1ede22cb2a1511aa7d8827df2d17e1
PATH 100644 14a401f567a1a76b7e5142ded3454e7b5dfd2cf8 g11-public-flags-forward crates/cockpit-cli/src/public_help.rs
PATH 100644 bf87e04c335c176e7092df34f7dfd8688c8fbb92 p3-plan-receipt-forward crates/cockpit-cli/tests/declared_node_plan.rs
PATH 100644 f6c9b2812acb9fa2a7d15474d66c14468cebfc4a knowledge-archive-regression-forward crates/cockpit-cli/tests/knowledge.rs
PATH 100644 a2731298d64003ef37102a084298e6d5634bca83 p3-mcp-evidence-restart crates/cockpit-cli/tests/mcp_evidence_restart.rs
PATH 100644 e15cb04570309dff21c18d4f7b3b7b50b1423936 performance-framework crates/cockpit-cli/tests/wi_performance.rs
PATH 100644 3e7662a48cccf761bae2d51251fc5c18b7419912 performance-framework crates/cockpit-cli/tests/wi_performance/operations.rs
PATH 100644 1d20bdca0ce3f0b6819f70db591ae80208fa0086 performance-framework crates/cockpit-cli/tests/wi_performance/probe.rs
PATH 100644 9ad684599f80370baee09ef197e67a03b9a07d62 performance-framework crates/cockpit-cli/tests/wi_performance/report.rs
PATH 100644 e0eb7232733853d9390a75930dc22a957739da15 g11-mcp-start-schema-defaults-forward crates/cockpit-interface/src/mcp_input/work_item_start.rs
PATH 100644 1be90f0309d126cec7f2254d8e2337db57743a51 g11-start-text-arrays crates/cockpit-interface/tests/start_text_arrays.rs
PATH 100644 78c272561bafe7f99cfa20978bf2f12b3d410b55 knowledge-borrowed-readback-forward crates/cockpit-knowledge/src/lib.rs
PATH 100644 77a990bd9fa9ed3d37a08b6ea132c54f54612ea5 knowledge-borrowed-readback-forward crates/cockpit-knowledge/tests/query.rs
PATH 100644 5fe4dee4db164fbfc820837df708edd57da78cce p3-plan-receipt-forward crates/cockpit-mcp/tests/rpc/verification_execution.rs
PATH 100644 7db3b52ce193e5589a8af3288c93ff518b4420f9 ordinary-audit-subtotal-aggregation crates/cockpit-repository/src/audit_query.rs
PATH 100644 0760a05b1b6012f4a27d945d1676b9e71666b904 ordinary-cleanup-observations crates/cockpit-repository/src/lifecycle/verification_attempt.rs
PATH 100644 28fa14f725db74663983d9561a50c1b9c712aec1 ordinary-cleanup-observations crates/cockpit-repository/src/outcome_render/render_tests.rs
PATH 100644 5cdc49fd7527a2f4f37623d8c64ec27edcc94a82 ordinary-audit-subtotal-aggregation crates/cockpit-repository/tests/audit_query.rs
PATH 100644 6744751456b6bf6b4da0b9ab6f31bb0e3c69a36b p3-capture-observation crates/cockpit-repository/tests/ordinary_capture_readback.rs
PATH 100644 98eab5362ce0f36855c3828bc3621a4023fb97f5 receipt-readback crates/cockpit-repository/tests/ordinary_receipt_readback.rs
PATH 100644 e6f79396cc7529e1dd7f20308104c233f471a90b p2-retained-observation crates/cockpit-repository/tests/ordinary_rule_readback_observation.rs
PATH 100644 8dcc8ee87d068fa8d45d12af02d5dbb721fd75d8 p2-current-record-reopen crates/cockpit-repository/tests/ordinary_rule_record_reopen.rs
PATH 100644 e144189ba6a88007814a21befc7eaeae0442d221 p3-evidence-file-reopen crates/cockpit-repository/tests/ordinary_verification_file_reopen.rs
PATH 100644 94f2fa74fb53dc6eade0d0115582ef14a2c67c8f m1-capture-fixtures-forward crates/cockpit-verification/src/execution/tests.rs
PATH 100644 a08b546cfe9561d47d25fe1ab3ba68acfe65dba8 ordinary-outcome-header-example docs/reference/outcome-report.ja.md
PATH 100644 83ad65042f6d359489aa728e7e0a301c4ae293d2 ordinary-outcome-header-example docs/reference/outcome-report.md
PATH 100644 c654ce6af7fde9f09afc68e3d726bf814d2d76e6 ordinary-outcome-header-example docs/reference/outcome-report.zh-CN.md
PATH 100644 99b13e7d043e6eb3b3eeaec5e9dfca895e3d75c0 ci-observation-outcomes tests/ci/gate-plan-artifact/src/workflow_observation.rs
AUDITED 82 PATHS; 27 CONTENT, 54 REVIEW RECORDS, ONE BASELINE RECORD
```
