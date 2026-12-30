---
author: OpenAI Codex
title: Ordinary verification evidence file reopen
description: Independent plan review for one isolated read-only local file test.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Ordinary verification evidence file reopen

OpenAI Codex (independent AI plan review), 2026-12-30T09:55:09+09:00 accepts only the plan at `2d83c83e2c5082539a2d3a2ea922f4b90ffc7039`, tree `debff4a39f85700d106138df8ac9242ce6ff7f6f`, after `79b56be6f428f7a11f2a00d1a21caeeccd81cd1d`. Decision byte SHA-256 is `4d96d7a9d86807a2bf314972c82706a70d4bac4ef0e93695faf4f8ceae88093d`. Plan digest is `23bbc9c6edeeb7d608edf29a3d640d57280b2842024b2302bdd3d902b7319bb0`. The sole implementation path is `crates/cockpit-repository/tests/ordinary_verification_file_reopen.rs`.

The public evidence reader returns the normalized evidence reference and bounded original bytes. Its existing namespace test uses empty JSON, while the previous typed test decodes in memory. Cover the new combination with separately owned native VerificationEvidenceV2 files, ordinary basename and relative-path reads, and unchanged bytes and inventory after each observation. Decode the returned bytes and compare identity, state and capture fields to independent fixture expectations. Compare the FullCapture digest to the stored receipt JSON. Preserve the DigestOnly reference with its payload absent and unverified. The reader does not validate trusted provenance, committed generation or recovery.

Prepare synthetic data before observation in test-owned temporary directories outside any checkout. Close writer handles and drop fixture objects before the fresh reads. Preserve the actual production checks and existing evidence duties. The planned tests exercise no commands, runtime actions, authority issuance or application writer. Same-process reopening supplies no cross-process recovery or durable identity proof. Exact same-tree test hits and platform, logs and unchanged-source evidence are required before content acceptance. Implementation and all tests remain not_run.
