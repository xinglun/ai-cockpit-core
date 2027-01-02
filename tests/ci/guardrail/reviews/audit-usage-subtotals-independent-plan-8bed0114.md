---
author: OpenAI Codex
title: Independent prospective review of Audit usage subtotals
description: Records the exact test scope for ordinary usage readback.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

OpenAI Codex independently reviewed 8bed0114. The change reuses the existing isolated normal fixture and adds a stdout-only export readback with the same filters and cursor. It compares CLI, MCP and export subtotals and independently checks the expected group, count and token values for both pages. The existing setup, authority and production paths remain unchanged. The required named ordinary test and formatting remain pending, along with all held-directory and native duties.
