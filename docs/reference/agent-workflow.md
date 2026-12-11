---
author: AI Cockpit maintainers
title: "Agent workflow and review boundaries"
description: "Repository-local operating rules inherited by future AI Cockpit Work Items."
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - agent_workflow_boundaries
---

# Agent workflow and review boundaries

This page is the repository-specific projection of the applicable operating
rules from the reference source. It keeps the governance intent while using
the installed Rust Runtime and this repository's Protocol vocabulary.

## Rules inherited

- Start from the development base admitted by the Runtime. The [lifecycle
  closure guide](work-item-lifecycle-closure.md) defines configured tracking
  refs and the local-only case; start checks local Git facts without fetching.
- Follow the Contract route in [repository workflow](repository-workflow.md).
  Preflight and checkpoint precede edits; local merge cannot replace required hosted review.
  Preserve worktree identity if delivery or cleanup is unconfirmed. Historical
  resource-bound PRs still require the exact archived Contract and verified manifest.
  For resource-bound close, the stage order is:
  archive → synchronize the bound target → perform exact provider cleanup under the accepted plan
  → record finalize receipt → finalize-verify → close
  The Runtime commands run `finalize-plan` before verification. Silent branch deletion is forbidden. `close` must not occur before `finalize-verify` succeeds with `Deleted`; retention requires an explicit human decision.
- For compatibility archive, append-only recovery, and archived successor lineage, see [Historical Work Item recovery](agent-workflow-historical-recovery.md).
- Use one Contract per Work Item, a dedicated branch/worktree when required,
  and one reviewed PR or MR when delivering through hosted review.
  Compatible independent Work Items may run concurrently when scope, evidence
  ownership, repository context, and serialized projections are isolated.
- Before `start` or `work-item new`, read `status.readiness`. An unclosed
  archive, existing source edits, detached HEAD, or a mismatch with the admitted
  base can block a new Work Item. An ambiguous or invalid base does not grant
  readiness. Recovery successors remain explicit continuations.
- For a tracked base, use a dedicated linked task worktree, not the primary
  checkout or the integration branch. The same topology applies at ordinary
  close. The [lifecycle closure guide](work-item-lifecycle-closure.md) also
  describes the eligible local-only primary worktree case. Do not fabricate a
  remote binding or switch bases to bypass a hold.
- `work-item new` is a start boundary too. Its machine receipt and human
  output include `startAdvisory`, a read-only inventory of residual Work Items,
  locally known non-default remote-tracking branches, worktrees, and cleanup obligations. This branch inventory reflects fetched refs and is not a provider-side claim. Review its `warnings` and
  `nextActions` before implementing: unrelated leftovers are advisory and may
  continue, while an exact resource conflict must be resolved first. After
  every lifecycle command, read the returned next action (or `status`) and
  perform that action before advancing. A completed Work Item result and its
  branch/worktree cleanup are separate facts; cleanup failure is recorded as
  pending and must not silently turn a completed result back into unfinished
  work.
- Before editing, read `.ai/README.md` and `.ai/glossary.md`; query `inspect`,
  `status`, and `doctor`; keep edits inside the declared scope; preserve tests
  and evidence; update the Summary; and run the Contract's project checks.
- If `preflight` reports `not_ready` or `needs_human_confirmation`, pause and
  show the Preflight Review to the person. An advisory successful exit does not
  authorize implementation.
- A scaffold with empty intent, goal, scope, out-of-scope, acceptance, or
  authority is explicitly `yellow` with `reviewState:
  needs_human_confirmation`; it is never treated as ready. A yellow
  `verification_pending` result may be checkpointed to collect declared
  evidence, but a human-confirmation result may not cross the checkpoint.
- The pre-edit Contract review binds the repository, Work Item, Contract
  digest, and snapshot digest. Changing either after review requires a fresh
  preflight before checkpointing.
- When `reviewState` is `needs_human_confirmation`, preflight also returns a
  structured `humanDecisionRequest` containing what happened, why it matters,
  options, a recommendation, the question, and a resume condition. It is a
  human-facing request, not approval; an Agent must amend the Contract and
  rerun preflight rather than treating the request as authorization.
- Read the rules for [Decision and scenario evidence](agent-workflow-authorized-verification.md).
- Deliver a separate visible human Outcome with `Outcome: 🟢`, `Outcome: 🟡`,
  or `Outcome: 🔴`, unknowns, evidence, human decision, and next action. A
  missing, folded-only, stale, contradictory, or malformed Outcome fails
  closed and cannot authorize progression.
  Top-level `finish`, `archive`, and `close` keep stdout JSON stable and emit
  this handoff on stderr by default; `--json` is the machine-only form. A
  blocked `finish` emits its persisted red/yellow Outcome and still returns the
  original nonzero failure. Because the CLI cannot force a host conversation
  panel to expand, hosts must surface stderr or replay `work-item outcome`.
- A green Rust terminal is the reference equivalent of `status=completed` plus
  `humanStatusColor=green`; it additionally requires `state=Verified`,
  `decisionState=green`, current bindings, and direct human-visible delivery.
  The handoff reports issue count, blockers or stopping reason, resolved issues,
  risks, verification, impact, and next action. Facts require evidence and
  unsupported benefits are explicitly an inference.
- Resolve an in-scope defect in the current Work Item by amending and
  revalidating its Contract. Create a successor only when scope, authority, or
  base genuinely differs, the change is independent, safe in-scope repair is
  impossible, immutable failed delivery requires re-delivery, or a person
  explicitly directs it.
- Installation and upgrade acceptance use an immutable published Release tag
  and downloaded binary. After merge, closure verifies archived evidence,
  decision, merged PR head, synchronization of the Work Item’s bound target
  base, clean worktrees, and exact branch removal; archived evidence is validated against its immutable
  archive manifest rather than reclassified as stale solely because the merge
  changed the current repository snapshot. A failed step remains open for
  recovery.

## Project-specific adaptation

The reference source contains `make ai-*` commands and a `contractVersion: 2`
template protocol. They are not commands or schema requirements here. This
Rust project uses the installed shared Runtime and the explicit lifecycle:

```text
start → preflight → checkpoint → verify → finish → archive → close
```

Every repository-bound command carries `--repo`. The Runtime has no global
current repository, Work Item, or project profile. Contract criteria remain in
their source language; only the human presentation layer is localized.

The hosted quality boundary is dynamic and convergent. Pull Request runs for
the same PR share a concurrency group and superseded runs are cancelled;
`main` and release truth are not cancelled by that PR policy. A first route
planning job selects `light`, `standard`, or `strict` from changed paths,
stage, and risk. A documentation-only `light` route does not start the
Windows workspace job. The checks assigned to the selected profile still run. Before any repository gate runs, the route rejects a
malformed or stale active Summary, an impossible checkpoint count, or a
`finish_ready` state without green preflight. Failures have one stable root
code and remediation, so expected negative fixture output is not mistaken for
multiple independent failures. An adopter receives the same boundary through
its own Repository Context; Work Item, evidence, and failure state are never
shared across projects.

Before implementation, Contract review also checks declared intent, scenario
shape, acceptance statements, and the parallel boundary. A malformed scenario
list, duplicate scenario, empty acceptance statement, or invalid slot boundary
is a review finding, not a fact the Agent may repair by inference. Risk policy
decides whether scenario coverage is required; the Runtime remains yellow/red
until human-owned declarations and fresh evidence are present.

### Verification evidence reuse

Before every verification invocation, query the repository-bound Runtime's
`work-item status` and `work-item validate`, then inspect the current formal
receipt and any receipt consumed by downstream coverage. Reuse is justified
only when Runtime reports `verification=verified` and
`evidenceFreshness.state=fresh`, Runtime accepts the formal receipt, and its
Work Item/repository identity, Contract digest, source snapshot, Runtime
executable digest, verification plan and target, and complete required
check/scenario set match the requested action. Include relevant toolchain or
environment identity when that check binds it. Consumers must use the same
formal receipt bytes. If all predicates hold, proceed without spawning those
checks again.

Freshness alone does not prove that every acceptance item is covered. Map each
remaining missing item to its declared evidence class and check before deciding
what to run. If evidence is absent, stale, invalid, incomplete, or bound to
different inputs, preserve the old receipt and follow Runtime's currently
admitted next action. Re-run only checks whose required evidence is missing or
invalidated; do not repeat a complete unrelated suite to satisfy a different
gap. Changes to source content, Contract, Runtime executable, plan, target, or
a check-relevant environment invalidate only dependent evidence, subject to
the canonical gate's required scope.

Hosted checks are a separate evidence class. Reuse them only when the recorded
run is for the exact current PR head and every required job succeeded. A local
receipt never substitutes for hosted evidence. In CI, the package-coverage
consumer must validate and consume the exact formal Runtime receipt produced
for that head; it must not launch those package tests a second time. Before
rerunning a failed or incomplete hosted workflow, inspect its exact failed
gate and rerun only when the required evidence for the current head is still
absent or invalid.

### Parallel validation and CI jobs

Parallelism applies to independent validation work, not to Work Item lifecycle
or shared-state mutation. Keep Contract/source snapshot changes and lifecycle
transitions serial. Work Item verification defaults to one worker; requests
above one worker are rejected until Runtime can prove per-node dependency
readiness and isolated outputs. Preserve a serial single-Work-Item path, and do
not bypass it by splitting required Work Item gates into concurrent commands on
the same checkout.

Independent validation nodes may fan out only after their prerequisites are
satisfied and while they share one immutable input identity (base/head,
Contract, Runtime, target, and check-relevant environment). Give each worker
isolated outputs/worktrees and bound CPU, memory, and external-resource use;
serialize any check that mutates shared state or cannot prove concurrency
safety. The hosted Work Item verification in this repository therefore uses
`--workers 1`. Combine results only after all required nodes finish, retaining
each node's input identity and failure.

Independent CI jobs can run as siblings in the workflow DAG when they
consume the same immutable route/source artifacts and have no dependency on one
another. Keep producer-consumer edges serial: the package-coverage consumer
waits for and validates the exact hosted Runtime receipt before consuming it.
Reuse a complete fresh receipt for the same
identity instead of rerunning its producer; a changed identity or
missing/invalid evidence requires only the affected checks to run again.
Concurrency limits and shared runner/resource contention may still limit
realized speedup, so parallel eligibility is not a promise of a specific
wall-clock reduction.

### Serial fallback and cross-Work-Item coordination

One Work Item runs serially by default. A parallel compatibility result of
`compatible: false` / `parallel_compatibility_not_declared` denies only parallel
execution; it does not deny an otherwise admitted serial action. Parallel work
requires explicit compatibility and concurrency declarations, separate
linked worktrees, registration, a current slot lease, and refreshed dependency
admission before affected actions. Use Runtime `work-item --help`, coordination
and slot help, and the actual MCP `tools/list` schema to discover supported
operations. A manifest capability or a legacy parser accepting the manifest
does not prove that Runtime supports coordination writes.

Coordination inspection is read-only. Registration, impact/outcome writes,
pause request/acknowledgement/safe-pause, resume/re-evaluation, event recovery,
lease operations, and composition use explicit mutation actions. Keep requests
and leases bound to the active generation; reject stale generations, preserve
resolved events, and let unrelated work continue only after its own refreshed
admission. The repository-bound installed Runtime remains the lifecycle owner;
candidate-only collaboration behavior must be explicitly advertised and
implemented. If the current Runtime lacks those tools, do not silently ignore
or imitate the protocol—continue serially if admitted, or stop if parallel
coordination is required. See the [ordinary Work Item guide](../../agents/skills/ordinary-work-item.md)
for the actionable discovery sequence.

### Contract amendments and environment drift

An active Contract is an implementation plan and may be changed through
`work-item amend --request` with a reason, unique `changeId`, and the current
`expectedContractDigest`. The Runtime validates the whole result, rejects stale
digests without rebasing, protects identity/lifecycle/observed facts/evidence,
and re-runs policy for sensitive authority or gate changes. Exact retries return
the same append-only receipt; `work-item amendments` is read-only. Accepted
changes invalidate affected verification and require fresh preflight.

Environment drift comes from Runtime-observed execution facts, never a
caller-supplied digest. CLI `check-environment-drift` and MCP
`work_item_environment_drift` with `action=check` are read-only; explicitly use
`record-environment-drift` or MCP `action=record` to persist an append-only
event in shared repository state before an affected action. The request-scoped
observation ledger is not a cross-process event bus. Refresh dependency
admission immediately before each consuming action; stale generations fail
closed, while unrelated work may continue only with its own fresh admission.
Recovery appends a resolution and retains the original event.

Require the advertised amendment/drift capability before admitting those actions. The ability to read a Contract or manifest does not establish capability. If absent, do not emulate the constraint; continue serially only when admitted.

Agent Risk and checkpoint controls use the same Rust lifecycle validator.
Typed required verification declarations are consumed at preflight, verify,
finish, archive, and close; missing, duplicate, failed, or invalidated gates
never become permission through a presentation field. A typed
`checkpointPolicy` selects only Verification strength (`light`, `standard`,
`strict`, or `release`) and required stages/checks; it does not imply Evidence
Assurance. `work-item revalidate-amendment --repo <repo> --id <id> --reason <text>`
appends Contract-amendment evidence without replacing `before_edit`. After
verification it invalidates prior required checks and requires fresh preflight
and verification. Resume history is checked against checkpoint timestamps, so
stale predecessor evidence cannot authorize a current Work Item.
For repositories created before typed checkpoint evidence, an amendment may
deterministically upgrade the stored legacy checkpoint identity fields into a
typed `before_edit` entry; it does not infer intent, authority, or verification.

Checkpoint snapshots are intentionally temporal. A valid `before_edit` or
amendment entry records the repository state at that authorization boundary and
may be older after an authorized edit and fresh preflight. Only `before_finish`
is terminal evidence: it must match the current Contract, repository identity,
and snapshot, and stale, foreign, malformed, duplicate, or symlink-backed
entries fail closed.

Finalization is snapshot-sensitive too: after the final verification, run
`finish` and `archive` before committing Runtime-generated finish/outcome/archive
records. A commit changes snapshot identity even when it contains only `.ai/`
files; a commit between verification and archive makes the receipt stale and
must be retried from the current Work Item, never bypassed. Commit archived
records only after archive succeeds, then run provider finalization and hosted
checks.

## Resource finalization boundary

[Work Item closure guide](work-item-lifecycle-closure.md#resource-bound-route)

### Resume a hosted handoff after a restart

[Work Item closure guide](work-item-lifecycle-closure.md#resume-a-hosted-handoff-after-a-restart)

## Pending parity registration

Read this section in [Pending parity registration](agent-workflow-parity.md#pending-parity-registration).

## Source-only publication

[Release and Distribution](../release/distribution.md#source-only-publication)

## Managed release-tag transition ordering

[Work Item closure guide](work-item-lifecycle-closure.md#managed-release-tag-transition-ordering)

## Agent provider surfaces

Read this section in [Agent provider surfaces](agent-workflow-provider-operations.md#agent-provider-surfaces).

## Cross-checkout closeout recovery

Read this section in [Cross-checkout closeout recovery](agent-workflow-provider-operations.md#cross-checkout-closeout-recovery).

## Registering a complete old v1 source

Read this section in [Registering a complete old v1 source](agent-workflow-parity.md#registering-a-complete-old-v1-source).

## Safety boundary

Rules remain language-neutral and repository-local. Do not include secrets or
machine credentials, edit user-global Agent or MCP configuration, or treat
managed Agent prompts as governance authority. Do not copy V1 runtime code,
schemas, installers, or template implementation into this repository.
Never revert user changes unless explicitly asked. The default instruction read
set is `.ai/README.md`, `.ai/glossary.md`, `AGENTS.md`, and current
machine-readable governance records; `docs/archive/**` and reference material
are historical/informational unless explicitly included by a person or Contract.
Generated status, receipt, and archive files must be produced by the Runtime,
not hand-edited.
The reference template's hosted-verification snapshot exception has no
equivalent command here; never push an unpublished local snapshot as a
substitute for the reviewed branch/PR workflow.

## Explicit lifecycle layout evidence

[Work Item closure guide](work-item-lifecycle-closure.md#explicit-lifecycle-layout-evidence)

## Bounded task authorization

Read this section in [Bounded task authorization](agent-workflow-authorized-verification.md#bounded-task-authorization).

## Managed cheap-first verification entry

Read this section in [Managed cheap-first verification entry](agent-workflow-authorized-verification.md#managed-cheap-first-verification-entry).

### Explicit usage source coverage

Read this section in [Explicit usage source coverage](agent-workflow-authorized-verification.md#explicit-usage-source-coverage).

## Review cleanup after replacement

Read this section in [Review cleanup after replacement](agent-workflow-provider-operations.md#review-cleanup-after-replacement).
