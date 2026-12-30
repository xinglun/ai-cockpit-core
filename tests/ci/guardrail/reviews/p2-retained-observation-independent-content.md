---
author: OpenAI Codex
title: Independent content review for p2-retained-observation
description: Exact one-file test content and independent fixed-tree evidence.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent content review for p2-retained-observation

OpenAI Codex (independent AI content review), 2026-12-30T09:49:05+09:00 reviewed candidate `23dc6f2a870dbf316bc71368b9f425aff704503a`, tree `dc78d78926aa487b2cb223f2a5dce3efb6d8a11c`, against accepted plan `13846c4ddf973aed1fa063e918128254fd2fbddc`. The accepted object is `100644 e6f79396cc7529e1dd7f20308104c233f471a90b` at `crates/cockpit-repository/tests/ordinary_rule_readback_observation.rs`.

The unchanged readback and retention macros use typed synthetic operands and the public LocalOrdinaryGitSend enum. Exact match and five independent mismatches are checked after fresh decode. Only Confirmed consults the inert retention probe, exactly once. The test checks immutable inputs and preserves Refused and Unconfirmed. Live transport, journal reopening, persisted decision identity and production restart remain separate evidence obligations.

The independent isolated macOS batch completed 2/2 exact tests for this candidate with exit 0. The fixed checkout had identical clean SHA and tree before and after. Batch SHA-256 `ce0188c50dd44df0980862e154b7f08bee32790609f084fad875fe636d6a7870`. Structured result SHA-256 `10025e44af79cea29aa82cfa929b94224e2e6676f00aebf085ce4e14ab4188a2`. Original evidence directory `codex-independent-v7-p234-ordinary-23dc6f2-67c4f64-e8b84a9`.

- `fresh_rule_observation_requires_all_five_identities` passed, exit `0`. Raw log SHA-256 `a89c56085961f038416dc227d3fcfb11af9d69dc2362e7dc67f07159e6009450`.
- `only_confirmed_observations_consult_retention_once` passed, exit `0`. Raw log SHA-256 `f6414b0a8967b57ee1f4bb388b1304945ef0dee02307433e06d634df9b7df6cc`.

This content record covers the exact single test file. Formal hosted gates, production effects, and release validation remain unverified by this review.
