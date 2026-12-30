---
author: OpenAI Codex
title: Ordinary capture readback
description: Independent plan review for a synthetic in-memory observation test.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Ordinary capture readback

OpenAI Codex (independent AI plan review), 2026-12-30T08:44:33+09:00, accepts the plan at `bef550db3c55c3aa20a1dc21eedf0630f559558d`. The immediate approved base is `65413883bc599a67ccadcee2f6a09854445c4850`. The decision byte SHA-256 is `88044dd7189c1cf3f1546e131eb8f3cbfd3453ada622377de53d47b620b85204` and its plan digest is `6a568c780830b4ca5cacc644f12d6910f1086ef431c31bf6f9813802d5c09df9`. The single test target is `crates/cockpit-repository/tests/ordinary_capture_readback.rs`.

Use the exported VerificationEvidenceV2 and VerificationCaptureMode, with the real optional VerificationReceipt. Preserve the envelope's passed bit and optional fields on fresh decode. Represent absent observations with absence, failed observations with the existing passed field, and unknown planning state with the existing PlannedState::Unknown in a synthetic receipt result. Do not add a field to the serialized envelope or conflate planning state with publication success. Exercise the existing durable_full_capture macro for all four capture modes and both boolean inputs, exactly 16 combinations. Only current ordinary FullCapture satisfies that predicate. Committed generation, restart, publication rollback and exact attempt and receipt identity still require their original evidence.

Scope is a new isolated in-memory test only. Preserve all original checks, authority, refusals, source binding and Gate selections. Independently run the actual exact test names at a fixed candidate and record nonzero counts and logs before content acceptance. Tests, formal proof, native evidence and content acceptance remain not_run.
