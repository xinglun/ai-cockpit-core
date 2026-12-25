---
author: Ray
title: "Bounded authorization and managed verification"
description: "Determine what a task grant permits and verify within that scope without reusing stale approval."
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Bounded authorization and managed verification

[Workflow and routes](agent-workflow.md) · [日本語](agent-workflow-authorized-verification.ja.md) · [简体中文](agent-workflow-authorized-verification.zh-CN.md)

## Decision and scenario evidence

- A human may record the bounded review only through the repository-local
  `decisionEvidence` projection. The strict receipt binds `decisionId`, Work
  Item, repository, Contract digest, preflight decision digest, snapshot
  digest, actor, timestamp, and reason. A valid receipt may unlock the
  checkpoint transition; it never proves a test, scenario, verification, or
  release result. Missing, stale, foreign, malformed, or symlinked receipts
  remain stopped.

- A required high-risk scenario that can only run after implementation may be
  marked `unverified` in Contract `scenarioCoverage` only when both a non-empty
  `expected` (or `expectedResult`) and a concrete `verificationPlan` are
  present. This is implementation planning evidence, not completion evidence;
  Summary scenario guards and `finish` still require executed evidence.

## Bounded task authorization

Rule ID: `authorization.bounded-task`

Opt in with a complete native `governanceProfile.taskAuthorization` policy; legacy and strict mode remain unchanged. Initial CLI `start --deliverable repository_work --task-authorization <policy.json>` and MCP `work_item_start` with `taskAuthorization` save this typed policy. For a new owner decision, use staged start (`prepare:false` in MCP; omit CLI `--prepare`) so all declarations and source references are present before preflight, actual owner review and checkpoint. MCP's existing prepared default remains `true`.

The policy contains `schemaVersion:1`, an explicit `agentActor`, `authoritySource`, finite `allowedActions`, a subset `closeoutActions`, optional RFC3339 `expiresAt`, and an explicit `publicTarget` (`provider`, `repository`, `baseBranch`) when public actions are included. The native owner decision binds repository, Work Item, goal, paths, actions and verification standard. A caller file, actor string, or self-declared source is not human or external identity authentication. No host/provider approval is granted by this local mechanism.

For supported operations pass the actual typed caller (`schemaVersion`, `actor`, `authoritySource`, `assurance:"self_declared"`) using CLI `--task-caller <caller.json>` or MCP `taskCaller`. The Runtime repeats the current boundary checks under the Work Item lock, including at actual verification process spawn and cache-drift fallback. Calls without context do not inherit the configured actor. Unsupported Task-mode legacy closeout registration is refused explicitly. Resource targets currently require an exact GitHub PR URL matching the owner-bound repository and base; bind a new resource after archive without rewriting the owner Contract.

Resume with per-WI CLI `work-item status --json --authorization-request <request.json>` or MCP `work_item_status.authorizationRequest`. The strict request contains `schemaVersion:1`, `caller`, `action`, exact relative `paths`, and optional `publicTarget`. It is incompatible with all-WI queries. The response separates authority, evidence freshness, current action admission and `nextAction`: continue, reverify, resolve the current gate, check the native operation boundary (`check_operation_boundary`), check the host boundary, or stop. A query result is not a cached permit. Normal in-scope source commits preserve the grant; they can invalidate test evidence and require actual revalidation. New scope, permission, goal or acceptance/command changes still use the existing owner/mechanical-review rules.

Authority ends on delivery completion, withdrawal or the declared deadline, whichever happens first. To narrow the exact current grant, record `taskAuthorizationTermination` through controls with `schemaVersion:1`, current `grantId`, `decision:"withdrawn"` or `"completed"`, explicit `caller` and `reason`. The immutable bound record is idempotent and cannot restore authority or manufacture business success. Expiry is checked again at each boundary; a child is not started when the remaining time cannot fit its immutable declared budget. An already running effect is observed at its safe boundary, not blindly rolled back.

Archived work permits only declared remaining delivery/resource actions. After a separately valid native human close, only explicitly preauthorized native closeout publication and auxiliary cleanup remain eligible; source work cannot reopen. Mark delivery completed when these duties finish, or stop at withdrawal/deadline. Human close remains separate. It is opt-in and does not authorize its own Work Item, replace a shared Runtime, or grant external or production access.

Contract `scope` may contain exact paths, supported directory-prefix forms such as `src/**`, or `*` in a filename component beneath literal directories. `*` does not cross `/`; authorization requests still name exact relative paths. Runtime checks path membership separately from pattern overlap. Unsafe or unsupported membership is unknown and cannot authorize, while any matching or unknown `outOfScope` rule denies the path. A bounded filename pattern can cover digest-named receipts for one Work Item without adding one exact scope path per receipt.

## Managed cheap-first verification entry

Complete the typed plan before checkpointing. Use canonical acceptance IDs
such as `S01`, keeping the descriptive name in the scenario text. Record initial
mapping as `plan` / `unverified`; `work-item validate` and real controls reject
malformed IDs. A planned mapping is never test evidence or owner approval.

For declared checks in this repository, the managed entry is:

```sh
"<approved-fixed-runtime>" verify-managed --runtime "<approved-fixed-runtime>" \
  --repo <source-root> --work-item <id> --workers 1 --timeout-seconds <finite-approved-ceiling>
```

It reads canonical validation and current `safeActions`, refreshes preflight
only when admitted and needed, then runs all three canonical prechecks from the source checkout before
invoking the unchanged Runtime verification. The three cheap consumers are the
existing documentation/read-budget rules, workflow/test-consumer convergence,
and pinned action policy. A failure stops before expensive checks; it is not
an authorization exception or a cached pass. Unknown usage or planned scenarios
alone do not override Runtime admission. Pass an explicit `--task-caller` when
Task mode requires it; never infer a caller. `--plan-only` goes directly to the
Runtime without launching source prechecks or project verification commands.
The wrapper accepts no arbitrary command overrides. Bare CLI/MCP verification
has no implicit repository-script hook; do not claim this entry changed Runtime
semantics. Hosted CI explicitly composes the same source-local cheap consumers.

### Explicit usage source coverage

`work-item usage import` / `work_item_usage_import` accept an explicitly supplied
`openai-response-json-v1` completed single-response JSON source, read and hashed
once inside the existing locked writer. Provider counters are source-reported,
while source provenance remains `caller_claim`; an import is not a verified
adapter or a complete task total. Replays bind the original response identity
and exact source bytes. Do not treat cumulative session totals as one invocation,
read host session directories, call a provider, or estimate missing counters.
Unavailable actual task usage remains `unknown`, with its reason, coverage and
cutoff shown consistently in Markdown, summary and full Outcome. Frozen native
reports retain their original bytes and cutoff; a historical missing field is
shown as `historical_usage_not_recorded`, not zero-filled from current usage.

`startAdvisory.executionChecklist` on `start` (under `start` with `--prepare`) and `executionChecklist` on `preflight` describe the current Contract's preparation. Use the listed document paths, frontmatter, and clean parity template when applicable, and resolve findings before forwarding a candidate. Re-run preflight after changing scope. `outside_declared_scope` is not permission to edit, and an item with no preparation issue found is not evidence of verification. Later receipts must be produced at their indicated stage. If the scope affects public CLI help, `publicHelpPreparation` lists the three generated command references and the registered `ci_public_help` command. Update those references when changing public commands and run that check locally before sending the candidate to CI. The CI gate still runs independently.

For source changes with a registered pre-push regression, the checklist shows `prePushChecks`, with the reason and Cargo command. After normal admission, `verify-managed` selects these checks against the actual changes, runs each with a bounded timeout, and stops before project verification if a check fails or the source changes. Unrelated scope does not add these runs, and `--plan-only` never runs them. The hosted CI and release checks are still required.

If the checklist shows `gatePreparationAdvisory`, check its reason and next step. Missing, unreadable, or inconsistent gate information is not a pass. Continue independent work, restore the trusted manifest or use the matching runtime, then recheck the same Work Item. Do not run commands from an unreviewed manifest.

Document scope grants permission to edit; it does not by itself require a Work Item ledger entry. Broad document patterns do not trigger one. An exact ledger artifact, an explicit policy requirement or an existing registration still does. For source-only delivery, check the clean checkout of the exact candidate before pushing; do not copy the local Work Item or its evidence to make the check pass.

```text
ai-cockpit __governance-integrity-source-only --repo . --report target/governance-integrity-report.json
```

The verification receipt's `status` is preparation guidance. `pending_generation` means no usable verification receipt was found; it does not mean a job is running. `ready` requires the existing receipt check to accept the current Contract, source snapshot, and Runtime. `stale`, `contradictory`, and `unknown` are not ready. When verification moves the item to `finish` as its next safe action, read `verification` and `evidenceFreshness` from `work-item status --json` rather than rerunning preflight. Final gates still validate independently.
