---
author: Ray
title: Public CLI flag formatting review
description: Record independent technical review of the proposed scope and remaining checks.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Public CLI flag formatting review

Independent AI reviewer OpenAI Codex session /root/p4_error_plan accepted
the plan at 2026-12-29T22:02:18+09:00. The reviewer did not implement it.
Plan digest f083b3c88bfdc31ba0808b292102ffa7d358365fbad1cd2501c3588e97d60e61.

Commit dda222f8deb9c8aa87c1e04d909ae5a5e1b941c3, tree
224ab46da3df790c12d0c2a3c7171be1f3549cdc. Decision SHA-256
84a651827265789f6fa44a15c574fafad49025980cb7ad8d5129bf073ae43712.

The review covers public_help.rs alone. Keep the inventory's visible
aliases and the JSON descriptor's additional long alias filter distinct.
Preserve positional fallbacks, sorting, built-in help and the existing
JSON fields. Include hidden and double-underscore aliases in the test.
Existing language and packaging checks remain pending.
