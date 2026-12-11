---
author: Ray
title: "Getting started"
description: "Install the shared Runtime and attach the first repository safely."
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - adopter_onboarding
---

# Getting started

Already set up? Give your agent an instruction as usual, such as “fix this typo in the README and leave everything else alone.” Let the agent follow AI Cockpit’s workflow and tell you what it is doing, what comes next, and when your decision is needed. You do not have to run the workflow commands yourself.

## First-time setup

1. [Install AI Cockpit](installation.md) from a verified public package for your platform. If none is available, stop here.
2. Run `ai-cockpit inspect --repo /path/to/repository`, then `ai-cockpit attach --repo /path/to/repository`.
3. Run `ai-cockpit status --repo /path/to/repository` and `ai-cockpit doctor --repo /path/to/repository`.
4. Install an Agent adapter only when needed; `attach` does not edit Agent or global MCP configuration.
5. Ask the project owner to confirm one project-owned check in [First calibration](first-calibration.md).
6. [Run a first small Work Item](first-work-item.md) in that repository. Continue the same item if you already prepared it; otherwise start directly.

Before enabling external review, hosted CI or use in your organization, follow [Adopter configuration](adopter-configuration.md). Those decisions are separate from a small local trial.

Installation is a shared Runtime operation. Repository attachment is explicit and
creates repository-local `.ai/` state; one Runtime can serve many repositories without
sharing their Work Items, evidence, or active context.

## Keep the four first-use stages separate

The first-use route has four different decisions. Do not treat a successful earlier
stage as approval for a later one:

1. **Installation:** choose the matching public package and verify it before [installation](installation.md).
2. **Repository attach:** inspect the target and create its repository-local `.ai/`
   state; attach does not approve work or install global Agent settings.
3. **Calibration:** review the read-only profile candidate and confirm the
   project-owned quality command; see [Repository profile calibration](calibration.md).
4. **First governance Work Item:** declare scope and authority, pass preflight and
   checkpoint, collect evidence, deliver the visible Outcome, and obtain the human
   decision; see [First Work Item](first-work-item.md).

Use [Work Item lifecycle closure](../reference/work-item-lifecycle-closure.md)
to choose the ordinary or explicitly resource-bound delivery route. Each route
keeps verification evidence and the human decision separate.

## Reader routes

- [30-second start](30-second-start.md) — inspect, attach, status, and doctor.
- [Installation](installation.md) — immutable public Runtime and repository separation.
- [Repository profile calibration](calibration.md) — confirm one project-owned quality command.
- [Standard adoption guide](standard-adoption-guide.md) — the complete adoption sequence.
- [Security and release verification](security-release-verification.md) — supply-chain and external evidence boundaries.
- Examples: [Android](examples/android.md), [iOS](examples/ios.md), and [Java](examples/java.md).

After the first Work Item, continue with [Features](../features/README.md) and
[Operations](../operations/README.md).

[Documentation home](../README.md) | [中文](README.zh-CN.md) | [日本語](README.ja.md)
