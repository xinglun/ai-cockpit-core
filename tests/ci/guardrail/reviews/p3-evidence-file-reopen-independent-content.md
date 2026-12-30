---
author: OpenAI Codex
title: Independent content review for p3-evidence-file-reopen
description: Fixed-tree tests for reopening ordinary synthetic files without writes.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent content review for p3-evidence-file-reopen

OpenAI Codex (independent AI content review), 2026-12-30T10:31:01+09:00 accepts the sole test object `100644 e144189ba6a88007814a21befc7eaeae0442d221` at `crates/cockpit-repository/tests/ordinary_verification_file_reopen.rs`. Candidate `a6cf654b9d0762096377029246118878672a26ef`, tree `8713348e89c74a407ce698c5982085938589b932`, follows the independent plan at `e3853cb588831f617da7ca43d84b826ac0a231a5`.

The existing read-only reader reopens fictional full and digest-only captures. It checks canonical references, exact original bytes, unchanged inventory, the full stored payload digest and the absence of payload in digest-only evidence. The fixture carries no real approval or authority.

In an independent clean checkout on macOS x86_64 with Rust 1.100.1, the exact test target passed 2 tests, exit 0, in 102.66 seconds including build. SHA, tree and clean status were confirmed before and after. Raw log `codex-independent-v7-readonly-reopen-4b56bea-a6cf654-pinned/P3--ordinary_verification_file_reopen.log` SHA-256 is `48da4b14dc481f09d45e8e830b114af6282a28d58624d72f5562345d1f2c55b2`. Batch SHA-256 is `ec84b6ef3d0ecbf5f3a05c5b4e07f942ab921958c9360fd4f03dec9b34de138e`. The earlier unexecuted queue was retained separately.

- `digest_only_reopens_with_original_reference_and_no_payload`
- `full_capture_reopens_with_exact_file_and_stored_payload_digest`

This acceptance covers only the test file and same-process, read-only reopening of test data. Cross-process restart, recovery, production settlement, hosted gates and release remain unverified.
