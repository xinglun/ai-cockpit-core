---
author: OpenAI Codex
title: Read-only MCP evidence retrieval across fresh local processes
description: Independent plan review for one isolated MCP evidence test.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Read-only MCP evidence retrieval across fresh local processes

OpenAI Codex (independent AI plan review), 2026-12-30T10:18:34+09:00 accepts the plan at `bd110fa4a624818055687700f1d58f76e8c6a7dc`, tree `3a3801b53b4bd23bff1988874005a949640868f7`, following `79b56be6f428f7a11f2a00d1a21caeeccd81cd1d`. Original Decision byte SHA-256 is `117e95ac4c5d7c57b617319b907be0d16e4c887026bd328898b85bed36a70d7a`. Plan digest is `1752ef44bf7b34f54bfbf14b30a2029fc805965e5b596893f46791b479fe98c0`. The only implementation path is `crates/cockpit-cli/tests/mcp_evidence_restart.rs`.

The existing CLI stdio route retains its compatibility check. The MCP dispatch calls the existing bounded read-only evidence reader, which accepts a normal relative path or basename. The response carries the normalized relative path, SHA-256 of the file bytes, and decoded content. The file digest and JSON contents establish retrieval identity only and confer no trust in a receipt or authority.

Limit the test to two sequential instances of the same pinned binary, using only standard initialization and one evidence read per process from a disposable evidence-only directory outside any checkout. Require each process to exit cleanly and compare each response against independently prepared fixture expectations. Compare original bytes and inventory before and after each process. Retain all existing checks and requests' normal contracts. The plan requires separate approval of the bounded process fixture before execution. If the standard route fails its existing requirements, retain the result and stop.

This review covers only the test plan. Implementation and execution remain not_run. Fresh-process retrieval alone establishes no approval, committed recording, settlement, restart admission or recovery.
