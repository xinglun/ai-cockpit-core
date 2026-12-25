---
author: Ray
title: Repository guide template
description: Supply the starting guide used when a repository opts into a local AI Cockpit setup.
audience: [agent, contributor, maintainer]
status: current
authority: example
verificationGate: docs_acceptance
guideTemplate: source-without-metadata
---

# Repository agent guide

Discover the public CLI with `ai-cockpit help --format json`.

Run `ai-cockpit inspect --repo <path>`, `ai-cockpit status --repo <path>`, and
`ai-cockpit doctor --repo <path>` to establish current repository facts. For the
first session, follow [Agent first start](../docs/reference/agent-first-start.md).

Use the [ordinary Work Item guide](../agents/skills/ordinary-work-item.md) for
routine work and the [task guide index](../agents/skills/README.md) for other
tasks. Consult the [Agent workflow](../docs/reference/agent-workflow.md) for the
complete procedure.

Use the Runtime's current admission decision and the bound Work Item Contract
to determine what actions are authorized. This guide provides navigation and
does not grant authority. See the
[documentation authority boundary](../docs/reference/documentation-authority-boundary.md).
