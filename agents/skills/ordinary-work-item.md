---
author: Ray
title: "Ordinary Work Item"
description: "Guide agents through an authorized routine change and a visible handoff."
audience: [agent]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Ordinary Work Item

## Applicability

Implement/verify/archive/clean up; failed/stale/timed-out/invalid checks: [recovery](verification-failure-recovery.md).

## Authoritative inputs

Read Contract; query `inspect`, `status`, `doctor`, `agent doctor --json` with `--repo`. Runtime admits actions. Never edit generated records; re-query after Contract/snapshot changes.

## Before verification

Before launching a declared check, inspect `work-item status` and `work-item validate`, inventory its formal receipt, and reuse only fresh, complete evidence. Follow Runtime's admitted next action via the managed entry. See [reuse](../../docs/reference/agent-workflow.md#verification-evidence-reuse).

## Operations

Use admitted `work-item controls` or MCP `work_item_controls`; both recheck. Required controls gate finish. Material review: [commands](../../docs/reference/commands.md); Stage 1 has no opt-in.

One Work Item is serial by default; keep lifecycle, snapshot-changing, and receipt producer-consumer actions serial. Verification defaults to --workers 1. Parallelism requires Runtime-verified dependency readiness and output isolation. Independent CI jobs may fan out only with ready dependencies, isolated outputs, and bounded resources.

Cross-Work-Item work requires supported CLI/MCP, compatible declarations, linked worktrees, registration, a current slot lease, and fresh admission; otherwise use admitted serial work or stop. Discover with `capability show`, CLI help, and MCP `tools/list`; declarations, fields, and older Runtime do not prove support. See [workflow](../../docs/reference/agent-workflow.md).

Inspection is read-only. Registration, reports, coordination, leases and drift recovery write; recovery appends events. Before dependent actions, check environment drift read-only; record changes before refreshing admission.

Amend via `work-item amend --request`, reason and current `expectedContractDigest`; `work-item amendments` reads history. Sensitive changes rerun policy and invalidate checks. Preserve identity, lifecycle, observations, failed/stale evidence and bindings. `preflight` is not verification.

## Source coverage

[Source coverage](../../docs/reference/verification-planner.md#source-code-coverage) is a Core-only advisory. Do not discover or collect coverage from target repositories; their existing required verification stays unchanged.

## Optional formal verification

Use the same review for every Work Item. Identify the invariant the change could affect, the practical consequence of violating it, and the important combinations ordinary tests miss that formal verification could usefully cover. Clarify missing facts before recommending. For unrelated changes or where a proof adds no useful coverage, continue ordinary checks.

Record the reason for a recommendation through a normal Contract amendment to `/formalVerification`. Record an explicit `decision` of `enabled` or `disabled` separately in the same object. `work-item inspect` shows the review prompt, recorded plan, or decision guidance in `implementationApproach`. When enabled, follow the project's existing tools and process and record the outcome through the ordinary Work Item evidence workflow.

## Bounded task mode

With `taskAuthorization`, query one WI with `--authorization-request` (MCP `authorizationRequest`); pass explicit `--task-caller` / `taskCaller`. Separate authority, evidence freshness and admission. Follow `nextAction`; queries are not permits. Same-scope commits require necessary revalidation, not repeated owner approval. Never infer an actor or claim human identity. After close, only preauthorized native closeout/auxiliary cleanup remains. Record completed at delivery end. [Commands](../../docs/reference/commands.md#bounded-task-authorization).

## Handoff

Deliver Outcome per `AGENTS.md`; unknowns alone do not stop an operation admitted by the current Runtime. Stop for missing authority, contradictory evidence, withdrawal/expiry/completion, or a required human decision; show Runtime reason.

## Success conditions

Success needs fresh Runtime evidence bound to this repo, Contract, and checks; a local pass does not prove hosted acceptance.

## Failure evidence

Preserve command/output, exit status, revision, and evidence identity. Diagnose first; use Runtime recovery, never blind retry.

## Continue or stop

Run only the Runtime-admitted next action. Stop for stale evidence, failed prerequisites, or `needs_human_confirmation`; yellow is not approval.
