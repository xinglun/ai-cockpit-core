---
author: Ray
title: "Historical Work Item recovery"
description: "Validate older Work Item evidence and choose a recovery route without rewriting the original records."
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Historical Work Item recovery

[Workflow and routes](agent-workflow.md) · [日本語](agent-workflow-historical-recovery.ja.md) · [简体中文](agent-workflow-historical-recovery.zh-CN.md)

- When an active Work Item has complete typed schema-v2 verification evidence
  from an older Runtime, use the explicit `ai-cockpit archive-historical
  --repo <repository> --id <work-item>` compatibility command. It validates
  the old receipt and its repository, Contract, and source bindings without
  rerunning source verification or rewriting evidence. The normal `archive`
  command remains current-Runtime-bound, and finalization/close are still
  required.

- Review receipts are append-only. When a Contract or repository snapshot
  changes, a fresh receipt is written under a digest-suffixed decision path;
  the previous receipt remains historical evidence and is never overwritten.
  `work-item recover` records a separate, strict `retry`, `successor`, or
  `supersede` decision bound to the predecessor Contract/Summary/Outcome/event
  digests and current Runtime. `supersede` requires an already-bound successor,
  archives the predecessor as an explicit historical terminal state, and keeps
  its original bytes unchanged. It does not make verification green or rewrite
  the predecessor; the superseded item is neither a current pass nor a current
  failure, and follow-up belongs to the successor.

- When a reviewed governance change legitimately repairs an archived Contract,
  use `work-item revalidate-archived` rather than editing historical evidence or
  reusing `work-item recover` with a stale Contract digest. The command records
  an append-only `contract_amendment_revalidation` successor decision bound to
  the current archive manifest/Contract and intact historical verification
  evidence, then creates a `not_ready` successor while the predecessor remains
  pending close. The successor owns fresh intent, scope, verification,
  finalization, and human close; only its repository-bound terminal evidence
  permits the predecessor's historical close. Missing or contradictory history
  remains fail-closed and no predecessor bytes are rewritten.

- If an already selected recovery has multiple successor hops, use
  `work-item recover-selected-successor-lineage` once the complete lineage is
  available. It is an append-only aggregate receipt: every adjacent edge and
  every archived node must bind exact Contract, Summary, Outcome, Events,
  verification, archive, close, finalization, provider PR, and human-decision
  evidence. A valid aggregate only projects the covered nodes past pending
  close; it does not create another successor, promote incomplete history, or
  replace any historical bytes. Any missing, stale, foreign, malformed,
  forked, or ambiguous member remains fail-closed.
