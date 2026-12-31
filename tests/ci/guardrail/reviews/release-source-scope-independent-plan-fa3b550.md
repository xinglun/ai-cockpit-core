---
author: OpenAI Codex
title: Independent release source scope comparison plan review
description: Confirms the limited v4 data comparison and retention of existing release and Reader responsibilities.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent release source scope comparison plan review

OpenAI Codex (independent AI plan review), 2026-12-31T14:49:54+09:00 accepts fa3b5506d3b0da22d784c02c531ab4b599272fcc, tree 625de85cf93d1d0eaa720b5f182a490e59bf3ad4, on c79854cf29d70c3833f936920f363d16088a65bb, plan digest dc6993b77d538ef5466569a94b08899e57e9fae3bdc8268d157b4a47671f91ee. The formal baseline is ed0c96b and both planned targets retain their original baseline state.

The sole accepted change is the opt-in, pure v4 comparison and its tests. Preserve old v1 through v3 bytes and outcomes and have their existing entrypoints continue to reject v4. The new comparison preserves full v2 release validation and independently supplied expectations for commit, tree, archive, members and positive document and evidence roles. Matching data grants no authority, role classification or Reader exemption. Keep all existing provider, handoff, source archive and Reader checks. Mixed and unverified roles retain existing checks. Neither a producer nor a trusted Reader caller is accepted here. Do not omit any material under this plan.

Run the original compatibility and archive checks and planned normal pure and exact Git-tree tests on the resulting tree. Actual release and Reader wiring, native and hosted evidence, and final CI are still unrun. This is plan intake only.
