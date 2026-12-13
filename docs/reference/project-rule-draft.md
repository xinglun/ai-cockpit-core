---
author: Ray
title: Project rule drafts
description: How repository maintainers prepare optional rules without granting authority.
audience: [maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Project rule drafts

**Design preview.** The publication and enforcement path is not yet verified.

Use this reference only if your repository needs an extra restriction. In the planned design, basic protection on supported managed paths would not depend on project rules. See [Capabilities](../capabilities.md) for what AI Cockpit Core can enforce and what it can only detect.

On first setup in the primary checkout, `attach` offers an empty optional starter at `.ai/rules.template.toml`. It is never read as the project’s rules and does not enable any checks. Leave it alone unless the project needs extra restrictions. If you use it, prepare the rule change at `.ai/governance/rules.toml` and add the required acceptance cases before submitting it.

## Preview: prepare a draft

This draft is separate from the regular [repository configuration](../protocol/v1/specification.md). The proposed repository path is `.ai/governance/rules.toml`. The Core parser accepts the following example. The identifiers are examples, not claims about real resources or recipients; do not put paths, URLs, commands, or secrets in their place.

```toml
schema_version = 1

[[rules]]
id = "export-1"
effect = "export"
target = "source-data"
destination = "partner"
restriction = "require_review"

[[rules]]
id = "write-1"
effect = "write"
target = "source-data"
restriction = "deny"
```

This draft asks for additional review before exporting the identified data to the identified destination, and denies writes to that data. It grants neither permission. Choose from `read_protected`, `write`, `export`, `publish`, and `delete`. Only `export` and `publish` require a `destination`; other effects must omit it. Use `deny` or `require_review`. IDs, targets, and destinations are 1 to 64 characters, use lowercase ASCII letters, digits, and hyphens, and start and end with a letter or digit. Do not duplicate a rule ID or an effect–target–destination combination. An empty draft uses `schema_version = 1` and `rules = []`.

For example, replacing `require_review` with `allow` is rejected by the parser; an optional rule cannot grant permission.

## Know when a rule applies

Saving a draft or parsing it successfully does not change runtime behavior. Under the intended Core publication route, an authorized maintainer submits the change for AI Cockpit review before committing and publishing it to the protected remote rule ref. The Gate checks scope and conflict with Core rules, and formal validation must pass. The rule takes effect at the successful protected remote update, not at local save or on a separate review branch.

Enforcement needs both a controlled execution point and a trusted source for the current project rules. A parsed local file, an old approval receipt, or an audit-only record cannot enable it. The draft parser alone does not provide that publication or enforcement path. Where the protected route has not been established, do not use a draft as enforcement evidence. Project rules can only add restrictions; they cannot override Core rules or authorize an effect.
