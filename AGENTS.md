---
author: Ray
title: "AI Cockpit Core contributor guide"
description: "Tell contributors and coding agents where to find the repository rules and how to hand work back."
audience: [agent, contributor]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# AI Cockpit Core contributor guide

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the Rust engineering rules and
verification commands. Keep scheduling, authorization, execution, and state
management separate; rules belong in the Core and its gates, not in agent
prompts. Use the project's current documentation and tests, not historical
work-item records, to determine expected behavior.

## Using AI Cockpit

Before using AI Cockpit in this repository, read [.ai/README.md](.ai/README.md).
Use the repository-bound Runtime with an explicit repository path for
repository commands. A guide is not permission. Runtime output is authoritative for action admission;
unknowns alone do not override a current Runtime decision. When the Runtime
requires a human decision, explain the current state and requested scope
before proceeding. A single instruction may authorize one Work Item or
several; reuse the authorization only within that scope.

Keep each Work Item bound to its own source and evidence. Fix an in-scope
defect in the current Work Item and record the change. If an older archived
Work Item needs correction, link a new one rather than editing its history.
Do not hand-edit Runtime-generated state, receipts, or authorization records.

## Task guide routing

Load the guide that matches the task:

- Ordinary implementation or verification: [ordinary-work-item](agents/skills/ordinary-work-item.md).
- Failed, interrupted, or stale verification: [verification-failure-recovery](agents/skills/verification-failure-recovery.md).
- A Work Item with a bound external resource: [provider-resource-finalization](agents/skills/provider-resource-finalization.md); follow [work-item-lifecycle-closure](docs/reference/work-item-lifecycle-closure.md) for the canonical close order. Use `provider-resource-finalization` only in that case.
- Explicitly authorized release or upgrade acceptance: [release-upgrade-acceptance](agents/skills/release-upgrade-acceptance.md); use `release-upgrade-acceptance` only in that case.

## Outcome delivery

At handoff, report the current result, supporting evidence, any blocker or
unknown, and the next action. Distinguish tested behavior from checks not run;
do not infer completion from a file, a log line, or an agent assertion.
