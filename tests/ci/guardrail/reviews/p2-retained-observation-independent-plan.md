---
author: OpenAI Codex
title: Ordinary rule readback observation
description: Independent plan review for a synthetic in-memory observation test.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Ordinary rule readback observation

OpenAI Codex (independent AI plan review), 2026-12-30T08:44:32+09:00, accepts the plan at `f7855d650b3c4bb97c06a7b2dbf307a60345ff10`. The immediate approved base is `65413883bc599a67ccadcee2f6a09854445c4850`. The decision byte SHA-256 is `b9175870946324fe6d93db25f5f7eeb43e66a18990b2719a924adf77808556bc` and its plan digest is `7a8cdfeca46058f61b03c54c5f36439f3f58e24ef0841a4e5adb78cc5b8d0083`. The single test target is `crates/cockpit-repository/tests/ordinary_rule_readback_observation.rs`.

The production caller uses tip, rule digest, endpoint, repository and reference digest. Exercise the same readback macro and all five typed operands in memory, with each mismatch varied independently. The public LocalOrdinaryGitSend enum supplies the only outcome variants. An inert retention probe must show evaluation only for Confirmed. Retention success preserves Confirmed, unavailable retention yields Unconfirmed, and Refused and Unconfirmed are preserved. Fresh decoding and immutability assertions belong to the synthetic fixture. Production restart settlement, transport, journal reopening, durable receipts and prior approval remain separate evidence obligations.

Scope is a new isolated in-memory test only. Preserve all original checks, authority, refusals, source binding and Gate selections. Independently run the actual exact test names at a fixed candidate and record nonzero counts and logs before content acceptance. Tests, formal proof, native evidence and content acceptance remain not_run.
