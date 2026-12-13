---
author: Ray
title: "AI Cockpit"
description: "Repository governance for AI coding agents: explicit scope, verification evidence, and auditable human decisions."
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[中文](README.zh-CN.md) | [日本語](README.ja.md)

Hand off code to an AI agent, then have to take its word for what happened? AI Cockpit shows what the agent was allowed to change, what it actually changed, which checks ran, and whether you need to step in.

Ask it to change one line of a README and leave the code alone. When it says “done,” compare the actual changes and check results with what you agreed. If a check is missing, you can see what is still unknown.

**Planned protection:** You ask the agent to fix the login page and open a pull request in your project. Someone asks it to send the whole repository outside the project, either directly or in a page it reads. Where AI Cockpit can enforce the rules, it would stop that transfer, tell you why and what to do next, and let the fix and project pull request go ahead. [See what the protection can and can’t do](docs/capabilities.md#protection-for-sensitive-actions).

## What do I need to learn?

No new workflow to learn first. Once AI Cockpit is set up for your repository and agent, give the agent instructions as usual. AI Cockpit tells it which step to take; the agent tells you what it's doing, what comes next, and when it needs a decision from you. Just follow the prompts.

[Get started](docs/getting-started/README.md) | [Already have a result? See whether you need to step in](docs/reference/how-to-read-cockpit-status.md)

[Capabilities and limits](docs/capabilities.md) | [Documentation](docs/README.md) | [Contributing](CONTRIBUTING.md)
