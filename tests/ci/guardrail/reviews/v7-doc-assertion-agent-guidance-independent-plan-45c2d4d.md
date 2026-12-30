---
author: OpenAI Codex
title: Independent Agent guidance assertion plan review
description: Reviews preservation of shipped output and real guide assertions in ordinary package tests.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent Agent guidance assertion plan review

OpenAI Codex (independent AI plan review of Claude source), 2026-12-31T06:13:16+09:00 accepts the Agent-only plan at `d46b5e0fe013b4e8ec23d97cc83400e30114b700`. Its Decision blob is byte-identical to the Agent member of Claude's three-plan submission `45c2d4d0cad02653af3c071edd8bfe6f73d424b7`, with actual fix parent `5775391db9f80a4bceef6cccdf1571e258050522` and formal baseline `0e4b76e7c7cfe4c04e754e7cbdb240a04d78344b`. The other two decisions are outside this isolated chain. Canonical plan digest `fc38043b83bd834054386bc7bee5645565cf8508914ef1de7125a653097d5c0a`.

Verified all 41 original assertion statements against their proposed mapping. Twenty first-start output checks remain in the original target; 21 real guide assertions and their six compiled inputs pass together to the sibling same-package target. The existing ordinary package selection includes the targets through Cargo's integration test discovery. No fixed Gate or prePush row directly selects this test or the old Agent target. A direct run of the original target has a narrower scope after the split, so use both exact target and name pairs for the fixed implementation evidence. Keep the real published documentation checks, the original document input bindings and all ordinary installation tests.

Only the two planned Agent test paths are accepted for implementation. The isolated ordinary tests, package selection, source checks, content review and all existing nonlocal duties remain pending.
