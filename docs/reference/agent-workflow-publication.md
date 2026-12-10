---
author: AI Cockpit maintainers
title: "Agent source publication"
description: "Agent source publication"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Agent source publication

[Workflow and routes](agent-workflow.md) · [日本語](agent-workflow-publication.ja.md) · [简体中文](agent-workflow-publication.zh-CN.md)

## Source-only publication

For a clean public checkout, use the source-only release mode rather than committing private Work Items or their receipts. After standard PR CI and merge, run the read-only source provider preflight with the exact source commit, merged PR number, standard CI run ID and planned tag. Supply the previous published tag unless GitHub verifies this is the first publication. This local read-only preflight reports the source, version, official targets, any tag conflict and the typed release plan. It does not build packages, create a tag or grant release authority. In the [hosted workflow](../../.github/workflows/release.yml), select `source_only_preview=true` instead of `publish_candidate` to verify the source and build packages with SBOMs for all five targets. Those packages are uploaded as workflow-run artifacts, not public Release assets. The workflow skips release aggregation and publication in this mode.

After a successful preview, an authorized repository maintainer or administrator creates the immutable annotated tag and dispatches the official release workflow on the default branch with `publish_candidate=true`, `source_only_pull_request`, and `source_only_ci_run`. The resolver rechecks the actual tag, requester's provider role, CI, and checked-out source. Existing strict quality, five-platform build, SBOM, hash, installation and public acceptance still apply. This route does not close a private Work Item.

## Managed release-tag transition ordering

The release tag is created only after the PR has merged and a valid pre-merge
finalization receipt is committed. Source quality treats that immutable tag as
an `awaiting_merge_close` boundary only when the receipt is identity-bound and
its recorded PR head is proven to be an ancestor of the tagged commit. This
does not close the Work Item or waive cleanup. The published binary must then
be used to run `finalize`/`finalize-verify` and the structured human `close`;
ordinary branches, unproven tags, and malformed receipts remain fail-closed.

- `finalize-plan` records the exact Work Item branch and worktree, provider PR,
  merged head, remote, bound target branch, and intended cleanup. It never deletes a
  branch or worktree.
- `finalize` may act only on the exact merged branch/worktree after the PR,
  head, dirty-state, and protection checks pass. Silent branch deletion is
  forbidden.
- `finalize-verify` validates the identity-bound finalization receipt and
  repository-local postconditions. Provider-side state comes from delegated
  evidence; the Runtime does not directly query the provider. Synchronized
  bound-target and clean-worktree readiness are checked separately. A
  provider error, identity mismatch, or incomplete observation is `unknown`
  and keeps the Work Item open for recovery; it is not permission to continue.
- `retain` is an explicit human decision, with owner, reason, scope, and an
  expiry/review condition. Retained resources never silently become cleanup
  success and cannot authorize a new `close`; an older closed record may only
  receive the bounded deleted reconciliation described above.
- `close` must not occur before `finalize-verify` succeeds with `Deleted`.
  Every failure preserves the retry identity and a visible yellow/red Outcome.
