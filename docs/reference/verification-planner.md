---
author: AI Cockpit maintainers
title: Policy-driven verification planner
description: Explain how policy and stage requirements become a traceable verification plan.
audience:
  - adopter
  - contributor
  - maintainer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Policy-driven verification planner

The planner consumes explicit Organization, Project, and Work Item policy
layers in that order. A policy rule may carry a `VerificationRequirement` with
independent `requiredTier` and `requiredAssurance` values. `T3` means stronger
verification is required; it does not mean ProviderVerified or
EnterpriseVerified evidence.

For every selected operation and stage, the planner requires:

- a matching rule in every supplied policy layer;
- a valid requirement with a reference to its source policy id;
- a stage reference matching the requested stage; and
- a protected-gate reference when a protected gate is requested.

Missing rules or references fail closed. Lower policy layers may add evidence
or strengthen tier/assurance, but cannot weaken a higher layer. Planner output
records source policy ids and escalation reasons so a required tier never
becomes hidden operation-name logic.

The planner only defines verification requirements. It does not create human
authority, provider assurance, dependency completeness, execution reuse, or
performance exemptions.

For an active Work Item with one checkpoint, a current non-red preflight, and
matching Contract and repository snapshot identities, the Runtime may execute
declared required checks once when their typed Summary entries are still
missing. This is the first-verification execution boundary, not passed
evidence: `finish`, `archive`, and `close` continue to require the formal
identity-bound receipt. Failed, duplicate, stale, foreign, or malformed
entries remain blocked before any project process is spawned.

Archived approach artifacts are bound to their archive manifests. Only active artifacts describe current Work Item state.

## Source code coverage

Source coverage measures executed code; it does not prove that a test asserts
the right result. The Core offers opt-in line and region reports via its Cargo
alias. Follow the [optional tool setup](../../CONTRIBUTING.md#optional-source-coverage).
Normal tests and releases do not install it or collect coverage.

```text
cargo coverage -p cockpit-core --show-missing-lines
cargo coverage -p cockpit-core --json --output-path target/source-coverage.json
```

Use `--workspace` instead of `-p cockpit-core` when an explicit workspace
baseline is needed. Compare measurements only for the same target, features,
scope and test selection. A scoped report is not a workspace or five-platform
result. Stable collection does not include branch coverage or doctests.
Use only a report from a successful run for the current source; a failed run
can leave an older file in place. Keep generated reports under `target/` and out of source packages.

Coverage collection and Outcome projection are implemented for Core only.
Core does not discover tools, ingest reports or enforce additional coverage
requirements for target repositories. Their existing CI and required checks
continue unchanged.

Record the concrete changed scenarios and expected results in the Contract.
Investigate uncovered critical branches and add behavioral assertions; a coverage
percentage does not replace Gate, Verus, or existing release checks. Daily tests
remain impact-based and release verification remains full.

Core maintainers can enable automatic local advice once for a trusted checkout
by setting `AI_COCKPIT_CORE_COVERAGE_ROOT` to its absolute directory in the
local verification environment. Hosted runs and release are excluded. After a
fresh, admitted whole-package Rust verification, the local CLI measures only the
impacted packages already exercised by that verification. The advisory uses a
separate temporary instrumented build, has a 90-second limit, and does not gate
verification. Outcome summarizes relevant file gaps and declared Contract
scenarios without a linked required check; neither is proof that a scenario
failed. Unavailable or stale measurements are not used as fresh results.
The existing archive Outcome delivery carries the frozen advisory.
