---
author: OpenAI Codex
title: Independent content review for p2-current-record-reopen
description: Fixed-tree tests for reopening ordinary synthetic files without writes.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent content review for p2-current-record-reopen

OpenAI Codex (independent AI content review), 2026-12-30T10:30:58+09:00 accepts the sole test object `100644 8dcc8ee87d068fa8d45d12af02d5dbb721fd75d8` at `crates/cockpit-repository/tests/ordinary_rule_record_reopen.rs`. Candidate `4b56beabd0f96ee959f774d6a56eab6b05c184b3`, tree `c3175876aab31b820f6e894840ff5e079ffb9fa3`, follows the independent plan at `41feb4bcc1623f3634590ebfe980a8f755a7dea2`.

The existing read-only reader reopens missing, awaiting, and fictional rejected records in independently owned temporary directories. It checks request and displayed decision fields, unverified provenance, original bytes and the unchanged directory inventory. The synthetic records carry no verified approval.

In an independent clean checkout on macOS x86_64 with Rust 1.100.1, the exact test target passed 3 tests, exit 0, in 104.91 seconds including build. SHA, tree and clean status were confirmed before and after. Raw log `codex-independent-v7-readonly-reopen-4b56bea-a6cf654-pinned/P2--ordinary_rule_record_reopen.log` SHA-256 is `26de7e2f92f62be8a300b607135304bda129d270329ec941f38d33152544a179`. Batch SHA-256 is `ec84b6ef3d0ecbf5f3a05c5b4e07f942ab921958c9360fd4f03dec9b34de138e`. The earlier unexecuted queue was retained separately.

- `missing_rule_record_stays_absent_after_reopen`
- `waiting_rule_record_reopens_without_a_decision`
- `rejected_rule_record_reopens_with_unverified_provenance`

This acceptance covers only the test file and same-process, read-only reopening of test data. Cross-process restart, recovery, production settlement, hosted gates and release remain unverified.
