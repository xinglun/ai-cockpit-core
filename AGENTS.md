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

Before editing, use the Rust [Required Rules](CONTRIBUTING.md#required-rules),
[Defaults](CONTRIBUTING.md#defaults) and [architecture guide](docs/architecture.md#the-governed-runtime-path)
to identify domain terms, input types, the owning layer and dependency direction.
Trace the production caller to the shared use case and authoritative rule.
Parse into domain types such as enums and newtypes, reject invalid states,
preserve unknowns and validate domain invariants. Confirm what each caller
owns or borrows. Reuse existing capabilities within their granted scope (OCap). For managed file access with cap-std,
use relative paths under the verified [directory handle](docs/reference/native-safety-invariants.md#file-descriptors-and-os-buffers).

Identify protected sources, proof inputs and the sole writer for shared
digests and inventories. Reuse the authoritative manifest and execution plan for each check. Apply
[Gate admission and proof review](docs/reference/ci-release-evidence.md#change-and-proof-review-evidence)
before changes. Exclude duplicate coverage, preserve necessary physical and
trusted-code checks, and verify retirement obligations. For Verus, check the
specification, assumptions, obligations and correspondence to the production
rule. Obtain independent prior review for changes. Never weaken them to pass.
Run registered positives and match each negative to its exact assertion and location.

Use LF for project-authored text on every platform. Preserve fixed corpus and
raw evidence bytes. Keep prose out of Rust comments and doc attributes.
Move necessary explanations to existing authoritative pages. Preserve notices,
Rustdoc examples, their modes and test obligations. Start engineering
pages and current review reports with [role-appropriate frontmatter](docs/reference/documentation-authority-boundary.md).
Keep confirmed historical and structural evidence under its own checks.
Keep ordinary builds and business tests independent of explanatory pages
and historical reports.

Before fixing bytes or digests in a plan, check the proposal with the existing
formatter outside the worktree, then bind the formatted bytes.

Before committing, inspect the diff, run `git diff --cached --check` and follow
[Verification](CONTRIBUTING.md#verification). Confirm exact tests ran and run
the Reader for document edits. Match imports to uses under each applicable
`cfg` across all five hosts with strict warnings. Check source policy on the
fixed commit. Report cross-compilation, native runs, formal CI and Release separately.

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
