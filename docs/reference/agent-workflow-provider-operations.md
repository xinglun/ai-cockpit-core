---
author: Ray
title: "Provider handoff and closeout recovery"
description: "Choose the provider handoff, recover closeout across checkouts, or resolve a superseded review safely."
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Provider handoff and closeout recovery

[Workflow and routes](agent-workflow.md) · [日本語](agent-workflow-provider-operations.ja.md) · [简体中文](agent-workflow-provider-operations.zh-CN.md)

## Agent provider surfaces

The adapter is a thin repository-local projection of these rules; it is not a
second policy engine. `agent install` is explicit and owned. New Cursor
installations use the provider-native `.cursor/rules/ai-cockpit.mdc` surface.
Repositories that already have a managed `.cursor/rules/ai-cockpit.md` keep that
legacy target so an upgrade does not rename or overwrite user files. The
Runtime never auto-installs `AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, Cursor rules,
or global provider/MCP configuration.

The generated managed section carries the same Contract-first, pause,
Summary, visible Outcome, and closure semantics documented above. It is
advisory discovery guidance: current governance state must always come from
the explicit Runtime query, and a provider's prompt cannot grant authority.

Valid historical verification evidence certifies the work result only; it must
never suppress the Runtime-owned ordinary cleanup binding. Result assurance and
the exact branch/worktree cleanup identity are independent facts, and both must
remain auditable.

## Cross-checkout closeout recovery

A closed Work Item may have trustworthy archive, verification, provider, and
close evidence in one checkout while another checkout of the same logical
repository lacks the local projection. Use
`work-item closeout-recovery-plan --repo <destination> --source-repo <source>
--id <work-item>` first. It is read-only and must validate the distinct
checkout identities, archived Contract, verification evidence, close
decision, finalization chain, and provider facts. A matching remote URL is not
repository identity. For historical provider-bound items, validate the
effective archived resource context even if the archived Contract has
`resourceContext: null`.

Only a separate `work-item closeout-recover` write may import the exact
validated evidence. A plan reporting `allowed: true` is not permission: current
Runtime admission and authorization for that exact destination are still
required. The write locks the destination Work Item, revalidates the source
and destination snapshots, atomically installs each immutable file without
overwriting different bytes, records its recovery receipt, validates the
resulting projection, and installs the close decision last as the lifecycle
commit marker. Every published canonical path is preserved after a detected
failure; publication never rolls it back by unlinking. Before the close marker,
exact files can remain pending and the Work Item stays unclosed. After publication,
a confirmation failure can leave a committed or uncertain outcome: read status
again and retry the same immutable bytes. Temporary files are not proof. This is
a recoverable multi-file operation, not a single filesystem transaction.

Use `work_item_closeout_recovery_plan` for the read-only MCP operation and
`work_item_closeout_recover` only for the explicit write. Both require
`workItemId` and an absolute `sourceRepo`; the MCP-bound repository is the
destination. Confirm the tool schemas with `tools/list`. Linked worktrees and
independent clones are supported only when Runtime verifies matching logical
repository identity. On completion, compare the destination's lifecycle
projection to the source and verify that the source bytes stayed unchanged.

## Review cleanup after replacement

The target repository is not tied to GitHub or a branch called main. The replacement record and both Work Item Contracts establish the repository, old and new review, and configured development base. GitHub pull requests and GitLab merge requests use their own provider. When the host or binding cannot be verified, the plan explains what to resolve and performs no remote mutation.

Use `ai-cockpit work-item superseded-review-plan --repo . --id <predecessor>` to inspect the exact plan before acting. The replacement Work Item’s start and preflight checklists surface the same closeout plan, including when the provider or configured Git fetch remote is not yet bound. The predecessor’s individual status exposes it through CLI and MCP. Add `--observe` to get the current provider state without changing the review. `--close` still checks the replacement Work Item's owner-bound `close_superseded_review` task grant and its explicit repository and base. The built-in GitHub and GitLab adapters cannot make closing conditional on the exact approved head, so they send no close request. Review the old PR or MR on its hosted page if closure is needed, then refresh with `--observe`. This flow does not merge, reopen, delete branches, or modify historical records.

There is no atomic commit check for this provider operation. The grant covers the specific review; the Runtime checks its head before sending and reads it back afterwards. If the result is uncertain, run `--observe` again on the same review; the attempt record prevents resending the close. A missing adapter or lost connection is not evidence of closure.

At Work Item start, the shared CLI/MCP `usageTracking` hint describes optional, host-neutral recording. Hosts can provide counters for identified Work Item events through the existing usage record command or tool. Never import a whole shared conversation total as one Work Item. If the host cannot supply counters, an Agent may optionally report an `agent-estimate` with the observed range in its evidence; leave unavailable fields null. The Outcome displays estimates separately and never adds them to reported totals. No private host logs are scanned and missing usage does not block finish.

For a review abandoned without a replacement, use `work-item withdrawn-review` to identify the archived review and its current head. GitHub and GitLab do not enforce an exact head when closing, so Cockpit does not send a strict withdrawal request. If you choose to withdraw, review and close it on the provider page, then refresh the plan. Cockpit does not remove the branch or archived evidence.
