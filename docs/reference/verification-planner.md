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
