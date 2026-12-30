---
author: OpenAI Codex
title: Ordinary current rule record reopen
description: Independent plan review for one isolated read-only local file test.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Ordinary current rule record reopen

OpenAI Codex (independent AI plan review), 2026-12-30T09:55:04+09:00 accepts only the plan at `ea6a3db71f64ea3f101931f8bb0fc15cc6fb4ffe`, tree `292f2b486dec662444562bcfad75691bf5f2aaac`, after `dfa69605fde372220c01b4447f29f4ded21a35df`. Decision byte SHA-256 is `f9d92a5ddc62066b9278afca43b62a3318423183d7d423dda9bbb2ca1556acac`. Plan digest is `5def40165195bb75700009619695bbb1c2535932881dbf63e345aaf0967cfb46`. The sole implementation path is `crates/cockpit-repository/tests/ordinary_rule_record_reopen.rs`.

The public rule_change_record reader validates repository, Work Item and the SHA-256 identity of the serialized RuleChangeRequest before returning the current record. The fixture can obtain local repository identity without initializing Git. Use isolated missing, awaiting and synthetic rejected-only states, with separate disposable directories and unchanged bytes and inventory after each fresh read. Preserve self-declared provenance, record the synthetic rejection as unverified and leave independent approval false. The existing in-memory test covers confirmation and retention mapping. This new test covers file reopening through the public reader only.

Prepare synthetic data before observation in test-owned temporary directories outside any checkout. Close writer handles and drop fixture objects before the fresh reads. Preserve the actual production checks and existing evidence duties. The planned tests exercise no commands, runtime actions, authority issuance or application writer. Same-process reopening supplies no cross-process recovery or durable identity proof. Exact same-tree test hits and platform, logs and unchanged-source evidence are required before content acceptance. Implementation and all tests remain not_run.
