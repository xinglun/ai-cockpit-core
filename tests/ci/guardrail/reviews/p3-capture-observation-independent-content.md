---
author: OpenAI Codex
title: Independent content review for p3-capture-observation
description: Exact one-file test content and independent fixed-tree evidence.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent content review for p3-capture-observation

OpenAI Codex (independent AI content review), 2026-12-30T09:49:08+09:00 reviewed candidate `67c4f6412f9fc4a7eea89896705530156dc78b85`, tree `846f62ee67973840636acdd49015cb11c64a5387`, against accepted plan `36ff05a1e77d4dbfe716f66502a087a221fd3355`. The accepted object is `100644 6744751456b6bf6b4da0b9ab6f31bb0e3c69a36b` at `crates/cockpit-repository/tests/ordinary_capture_readback.rs`.

The test decodes the real VerificationEvidenceV2 and optional VerificationReceipt from immutable synthetic bytes. Digest-only evidence retains absent fields. Failed capture retains the typed unknown planning state and receipt identity. The existing capture predicate is tested on all 16 combinations, accepting only current ordinary FullCapture. Production publication, recovery, rollback and restarted execution remain separate evidence obligations.

The independent isolated macOS batch completed 3/3 exact tests for this candidate with exit 0. The fixed checkout had identical clean SHA and tree before and after. Batch SHA-256 `ce0188c50dd44df0980862e154b7f08bee32790609f084fad875fe636d6a7870`. Structured result SHA-256 `10025e44af79cea29aa82cfa929b94224e2e6676f00aebf085ce4e14ab4188a2`. Original evidence directory `codex-independent-v7-p234-ordinary-23dc6f2-67c4f64-e8b84a9`.

- `digest_only_readback_preserves_reported_state_without_inventing_a_receipt` passed, exit `0`. Raw log SHA-256 `c2e37f49a14b18c494b7b049c8caf27698625578cba97d288ff4921e3c10f858`.
- `failed_capture_preserves_unknown_planning_state_and_receipt_identity` passed, exit `0`. Raw log SHA-256 `5b9aa779142b23ebd19d1b995350ad0214f75daccd5bcade5b1f4ce9fa7b2be2`.
- `only_current_ordinary_full_capture_matches_the_retention_predicate` passed, exit `0`. Raw log SHA-256 `4078663d54c58bd0f2cb966666fbc4e09d94434491405c9b32498953bba9ed9c`.

This content record covers the exact single test file. Formal hosted gates, production effects, and release validation remain unverified by this review.
