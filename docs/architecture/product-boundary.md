---
author: AI Cockpit maintainers
title: "Product Boundary"
description: "What AI Cockpit owns and what remains the responsibility of an adopter or provider."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - product_boundary
---

# Product Boundary

## Identity

AI Cockpit is a Repository Governance Layer for AI-assisted engineering. Its
sole current North Star is human-computer interaction (HCI): make the system
understandable, controllable, explainable, and recoverable for the person using
it, without promising zero errors. Calibrated human-agent trust is an outcome
of that interaction. Its core rule is evidence over self-declaration.

The governed chain is:

```text
Evidence → Governance Decision → Human Control
```

## HCI acceptance

For every blocked, exceptional, or recovery path, Core gathers available evidence, distinguishes
known facts from unknowns, and performs recovery that is both authorized and safe. When a human
must make a business or safety decision, give one sentence stating the situation and its impact,
then offer a small number of executable choices that let the person continue or exit safely.
Acceptance must show that the person can act without searching logs, guessing commands, or
re-entering known inputs. Preserve evidence and existing human decision points, and never treat
an unknown result as a known result to resume a workflow.

## In scope

- deterministic repository observation;
- bounded Work Item contracts;
- scope, authority, evidence, and lifecycle decisions;
- fail-closed verification planning and evidence reuse;
- repository-local facts, decisions, evidence, and knowledge projections;
- CLI and read/verify MCP adapters.

## Explicitly out of scope

AI Cockpit is not an Agent Runtime, Workflow Engine, Security Sandbox, general
prompt-injection detector, identity provider, compliance certificate, or
replacement for human review. Provider identity, branch protection, production
isolation, signing, SBOM generation, provenance, and enterprise policy remain
external evidence or adopter responsibility.

## Architecture constraints

- Runtime root is never inferred from the binary path.
- Runtime code is never copied into an adopter repository.
- Repository Protocol version is independent from Runtime version.
- MCP and CLI call the same application services; neither owns governance rules.
- A human decision can resolve a workflow question, but cannot turn an unverified
  check into a pass.
