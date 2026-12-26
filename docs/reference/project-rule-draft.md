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

**Current source boundary.** Rule submission and guarded execution are separate. These instructions describe the checked-in implementation, not a claim about your installed release or connected tools.

Use this reference only if your repository needs an extra restriction. Basic protection on supported managed paths does not depend on optional project rules. See [Capabilities](../capabilities.md) for what AI Cockpit Core can enforce and what it can only detect.

On first setup in the primary checkout, `attach` offers an empty optional starter at `.ai/rules.template.toml`. It is never read as the project’s rules and does not enable any checks. Leave it alone unless the project needs extra restrictions. If you use it, prepare the rule change at `.ai/governance/rules.toml` and add the required acceptance cases before submitting it.

## Prepare a draft

This draft is separate from the regular [repository configuration](../protocol/v1/specification.md). The repository path is `.ai/governance/rules.toml`. The identifiers are examples, not claims about real resources or recipients; do not put paths, URLs, commands, or secrets in their place. The schema 1 example below illustrates the rule syntax only; it is not a publishable candidate.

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

For the supported submission route, use schema 2 and include explicit acceptance cases for each rule. See the [native fixture](../../crates/cockpit-cli/tests/rule_review_execution.rs) for an exact schema 2 example, including matching operation, different operation, and missing authority. This fixture is not a rule to install.

Stage only the exact rule file in the linked Work Item checkout. Run `ai-cockpit submit-project-rule --repo <checkout> --work-item <id>` on the ordinary route, without `--task-caller`. A delegated task is a separate route; do not use this command to inherit its grant. The rule file must be in the Work Item’s Contract scope. AI Cockpit checks the exact staged bytes, current authorization, review and acceptance cases, and the configured local or canonical SSH Git destination. Follow the returned result; an unconfirmed write is not permission to repeat it.

Saving, staging, or committing locally does not activate a rule. This submission route can write and read back the exact reviewed candidate at the configured Git destination, but it cannot establish exclusive provider-controlled publication, project-rule enrollment or activation. The result reports `hostAccessControl:false` and `projectRuleActivation:false`; a published candidate is a factual Git result, not legal activation. A missing remote file is not evidence that the repository was never enrolled. Protected scope and execution require independently trusted current enrollment and live rule authority bound to the repository, endpoint, reference and exact synchronized content. An absent, previously enrolled missing, changed or unavailable authority is not permission. A verified never-enrolled project can use the product rules alone; ordinary unregistered work continues without new approval. See [guarded host integration](hosted-object-effect.md). Rules add restrictions; they cannot authorize an effect or override Core rules. Once a rule is effective at the configured destination, this submission route may add rules or change `require_review` to `deny`; it refuses to remove a rule, change what it applies to, or weaken it, because no separate authority exists yet to approve that.

Adding a rule or tightening one is published without a decision. Removing a rule, changing what it applies to, weakening it, or removing or changing a publication budget first waits for one. If the rules file was deleted outside this route, the candidate is compared with its last recorded version, so re-adding a weaker rule set also waits. The submission records the current and proposed rules in `.ai/decisions/<work-item>.rule-change.json`, reports `awaiting_approval`, publishes nothing, and Work Item status shows that a human decision is required. The Agent stops there. The person responsible for the project rules records their instruction with `ai-cockpit work-item rule-change-decision --repo <path> --id <work-item> --request <request> --human-decision approve_rule_change --actor <name> --authority-source <source> --reason <reason>`, or `reject_rule_change`; after approval the unchanged rule is submitted again. A decision covers one exact change to one branch tip, and a rejected request is not revived.

The guarantee has two separate scopes. Inside AI Cockpit's own submission entries, no rule commit is created or sent without a recorded approval of that exact change. Outside them there is no guarantee: the decision is self-declared (`independentApprovalVerified:false`), and anyone holding the Git credentials, an Agent included, can record it or push to the remote directly. An Agent must never record the decision on its own judgement.

To push the Work Item branch itself, see [Publishing a Work Item branch](branch-publication.md).
