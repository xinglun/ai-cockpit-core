---
author: Ray
title: "Verification failure recovery"
description: "Help agents recover the same work item after a failed, interrupted, or stale verification."
audience: [agent]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Verification failure recovery

## Applicability

Use only for failed, timed-out, stale or invalidated verification.

## Authoritative inputs

Read Runtime `status`, `inspect` and `doctor` for the blocker, category,
freshness, safe action and human decision. Match the Contract, snapshot,
repository and original Runtime identities.

## Operations

Preserve evidence first. Use the Runtime classification. Keep missing,
unknown, malformed, unsupported, stale and contradictory results distinct.
An incompatible historical format is unsupported. Distinguish compatibility
problems from fabricated failure. Never infer a cause or silently switch
executors. Run only the smallest admitted declared check
that distinguishes the cause. Re-query before proceeding.

## Success conditions

Keep failure and recovery evidence bound to the same authorized identity.
Return to ordinary work only when Runtime accepts the resulting evidence as
current and a fresh successful verification projection admits continuation.
Report failure, recovery,
unknowns and next action even if blocked. Starting a retry proves no recovery.

## Failure evidence

Keep the exact command, output, logs, timestamps, exit status, original and
retry receipts, timeout or launch evidence, invalidation reason and any
changed admission digest and rejection reason.

## Continue or stop

Require current Contract coverage and Runtime admission. Stop on scope
change, missing authority, contradictions, required human decisions or
risk of overwriting original evidence.

## Reference

See [affected verification](../../docs/reference/affected-verification.md),
and the [agent workflow](../../docs/reference/agent-workflow.md).
