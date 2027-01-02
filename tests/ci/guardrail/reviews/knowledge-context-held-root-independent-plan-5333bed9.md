---
author: OpenAI Codex
title: Independent prior review of the held Knowledge context root
description: Binds the query-local holder and preserves the existing read boundaries.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

OpenAI Codex reviewed 5333bed9292b1884633f182b152c91adca16ab2e before the Knowledge source first changes. The exact reviewed postimage retains a private root only within the existing read-only query after the original committed-read admission. The root is absent when there is no context. Repeated context reads confirm its identity and keep the existing partial result route if confirmation fails. The shared byte budget, per-read bounds, validation and final comparison retain their original order and responsibility. Archive scanning and cache publication are outside the change. Run the existing context, no-context and exact lookup checks on the fixed implementation. Native and actual attached object effects remain unobserved.
