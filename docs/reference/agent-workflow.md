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

- Start from the latest commit on the repository's discovered remote default
  branch. Record the remote, default branch, and base revision in the Work Item
  Contract.
- Delivery order is conditional on the Contract. Without an external resource:
  latest remote default base → dedicated branch/worktree → implement →
  preflight → checkpoint → verify → finish → archive → close → synchronize
  default branch → remove the exact branch/worktree. After that exact
  no-resource cleanup, record its result with
  `ai-cockpit work-item ordinary-cleanup --repo <repository> --id <work-item>`.
  With an external resource:
  latest remote default base → dedicated branch/worktree → implement →
  finalize-plan → preflight → checkpoint → verify → finish → reviewed PR →
  merge → declared hosted, candidate, release, or public-artifact evidence →
  archive → synchronize default branch → perform exact provider cleanup under the accepted plan
  → record finalize receipt → finalize-verify → close
  → clean the closure/control context. In the resource-bound route, an
  authorized operator performs declared cleanup of the exact provider-bound
  branch/worktree after merge and required acceptance; `finalize` records the
  observed identity-bound result and `finalize-verify` validates it before `close`;
  `close` records the terminal decision and does not delete those resources.
  Cleanup after `close` refers only to the closure/control context. Never
  pre-merge a feature branch into local `main`, delete its branch before merge,
  or let a provider auto-delete it to bypass finalization. A failed remote
  step preserves the retry checkout and identity; `ready_on_base` is true only
  after reviewed merge when applicable, synchronized default branch, and exact
  cleanup, not for a detached worktree.
  A historical resource-bound PR is a read-only archive route requiring its
  exact archived Contract and a valid archive manifest; it is not an ordinary
  no-Contract route.
- When an active Work Item has complete typed schema-v2 verification evidence
  from an older Runtime, use the explicit `ai-cockpit archive-historical
  --repo <repository> --id <work-item>` compatibility command. It validates
  the old receipt and its repository, Contract, and source bindings without
  rerunning source verification or rewriting evidence. The normal `archive`
  command remains current-Runtime-bound, and finalization/close are still
  required.
- Use one Contract, one dedicated branch/worktree, and one PR per Work Item.
  Compatible independent Work Items may run concurrently when scope, evidence
  ownership, repository context, and serialized projections are isolated.
- Before `start` or `work-item new`, read the top-level `status.readiness`
  projection. A normal next Work Item is rejected when an archived item lacks
  a valid close decision, the worktree already contains non-`.ai` changes, the
  HEAD is detached, or a discovered remote default base does not equal HEAD.
  `readyOnBase` is the only positive readiness claim; missing or ambiguous
  remote metadata is `unknown`, never an implicit green. Recovery successors
  remain an explicit continuation of their predecessor.
- A normal `start` or `work-item new` must run from a dedicated linked
  worktree on a non-default branch. The repository primary worktree is reserved
  for the synchronized default branch, because binding an implementation there
  makes exact branch/worktree removal impossible to prove at finalization. The
  Runtime rejects the primary worktree and known default branch before writing
  a Work Item. A linked worktree without an unambiguous remote default base is
  also rejected; this is a fail-closed topology check, not a provider bypass.
  Before closing an ordinary Work Item, the Runtime applies the same topology
  boundary: a primary checkout or discovered default branch is rejected before
  any close decision or cleanup receipt is written. Return to the dedicated
  linked Work Item worktree; this prevents an impossible binding and preserves
  the verified result for later cleanup.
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
- A human may record the bounded review only through the repository-local
  `decisionEvidence` projection. The strict receipt binds `decisionId`, Work
  Item, repository, Contract digest, preflight decision digest, snapshot
  digest, actor, timestamp, and reason. A valid receipt may unlock the
  checkpoint transition; it never proves a test, scenario, verification, or
  release result. Missing, stale, foreign, malformed, or symlinked receipts
  remain stopped.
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
- A required high-risk scenario that can only run after implementation may be
  marked `unverified` in Contract `scenarioCoverage` only when both a non-empty
  `expected` (or `expectedResult`) and a concrete `verificationPlan` are
  present. This is implementation planning evidence, not completion evidence;
  Summary scenario guards and `finish` still require executed evidence.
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
  decision, merged PR head, synchronized default branch, clean worktrees, and
  exact branch removal; archived evidence is validated against its immutable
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

New Work Items must complete provider-side branch and worktree cleanup before
`close`: a `retained`, `blocked`, or `unknown` finalization result is not a
terminal success. An explicitly closed unmerged failed delivery may use
`abandoned` only when its failure code is `unmerged_pull_request`, its branch
and worktree are removed, and no merge commit is claimed; this remains a
terminal failure record rather than a merged success. The Runtime rejects that
ordering in both the legacy library entry point and the Runtime-bound CLI path.
For immutable historical records
created by an older Runtime, `work-item finalize` may append one identity-bound
deleted transition after close. This is a bounded reconciliation only: it
must bind the closed root digest, preserve the original close bytes, and prove
the exact merged-PR, deleted-branch, and removed-worktree postconditions. It
does not authorize a new Work Item or weaken the normal cleanup-before-close
rule.

Finalization evidence is append-only. The canonical `<id>.finalize.json` is the immutable chain root; later provider observations use `<id>.finalize.<digest>.json` and bind the predecessor digest and sequence. The archived Contract freezes its `baseRevision`. A provider PR receipt keeps `pullRequest.baseRevision` as the actual comparison base; legacy receipts without `contractBaseRevision` must still equal the Contract base, while new receipts may carry `contractBaseRevision` and must bind it to that immutable value. Rebase before archive requires a fresh active Contract binding and review; rebase after archive is prohibited and requires fail-closed recovery instead of rewriting either record. `finalize-verify` and `close` require one unique linear head. Stale predecessors, forks, malformed records, symlinks, missing or wrong Contract-base binding, and identity drift fail closed. A pre-merge blocked root advances through continuous merge-observation (`retained`) and cleanup (`deleted`) transitions. If committing the canonical governance receipt advances the PR head, only the first unmerged-to-merged observation may declare `governanceAppendRevision`: all PR, branch, and worktree heads must move together, and Git must prove the old head is its ancestor. That append range may add regular same-Work-Item finalization receipts and the complete Runtime-generated post-finalize evidence bundle at exactly `.ai/evidence/<id>/quality-route-post-finalize.json` and `.ai/evidence/<id>/repository-gates-post-finalize.json`. Every accepted path is an `A`-only Git change whose tree entry is a `100644` regular blob. The evidence files must have their fixed schemas and bind the archived Contract, PR base and bounded head, route receipt digest, manifest digest, selected profile, and passing required gates. They are bound observations, not authority by themselves, and the range must still contain a finalization receipt addition. Missing bundle members, another Work Item or filename, malformed or duplicate-key JSON, mismatched bindings, deletion, modification, rename, symlink, unrelated change, non-merge drift, or later head drift is rejected. Archive bytes are never rewritten. Cleanup retains the accepted head.

## Pending parity registration

`docs/reference/pending-parity-registry.json` is a typed, temporary bridge for
an archived code Work Item whose three parity rows cannot safely be added to
the same scoped PR. It is not parity evidence and never means Implemented. An
entry binds the repository, full Work Item ID, GitHub PR, Contract base,
canonical finalization head, exact archive/evidence/finalize paths, three
exact `In progress` rows, and an RFC 3339 creation time. `headRevision` equals
the canonical receipt's PR, branch, and worktree heads.
`registryBaseRevision` separately binds the direct parent of one registry-only
commit, so a reviewed base merge is not confused with finalization identity.

Normal archive, verification, and finalization validation runs first. Only an
exact feature-branch or pull-request entry can replace the three
`missing_parity_entry` findings with `pending_parity_registration`. Unknown or
duplicate fields, foreign identities, unsafe or symlink paths, missing or
mismatched records, another ancestor, non-registry append, partial parity, and
malformed JSON fail closed. On the default branch, after merge, or when any
parity row exists, the entry is `stale_pending_parity_registration`. A
follow-up adds all three exact rows and removes the entry atomically without
rewriting predecessor `.ai` records.

A parity-writing Work Item uses a different, self-contained route. If its
Contract scope or acceptance, or its active Summary changed paths, explicitly
owns `docs/reference/reference-parity*` or parity registration, the light
governance gate requires all three lifecycle-bound rows before verification.
Standard and strict inherit the same static check; an ordinary code Work Item
is classified `active_non_parity` and is not forced into documentation scope.
Each row lists the future archived Contract, verification, canonical finalize,
and close paths and uses the conditional status
`In progress → Implemented after verified close` (localized in the Chinese and
Japanese ledgers). Git must prove the row commit strictly precedes addition of
the verification evidence. Missing, partial, wrong-status, foreign-path, or
post-archive-only rows fail closed. The unchanged row is therefore truthful
while active, awaiting merge/close, and closed without rewriting archived
evidence. This route does not relax the pending registry's default-branch stale
rule.

Operationally, a parity Work Item uses two commits at minimum: first commit the
three conditional parity rows and their documentation registration; only after
that commit is reachable on the feature branch should verification run and add
the Runtime evidence. Never combine the row registration and verification
evidence in one commit. If that order is missed, preserve the immutable
delivery and use an explicit recovery successor rather than rewriting history.

A pull-request merge ref is a combined tree, not a replay of the feature
snapshot. If the default branch contributes a later authoritative lifecycle
decision, every parity row must name that decision in addition to the retained
pre-merge receipt. Missing the later close path fails closed even when the push
head was green. A Runtime recovery successor preserves predecessor bytes and
tests the exact base-plus-feature topology before the delivery is promoted.

Recovery evidence is also validated when it is read, not only when it is
recorded. Before a current recovery candidate may affect Outcome projection or
superseded archive behavior, the Runtime rechecks its regular-file and filename
boundary, repository and current Runtime identity, predecessor
Contract/Summary/Outcome/Events digests, timestamp, decision shape, and exact
successor Contract binding. A malformed, foreign, stale, tampered, or
ambiguous candidate produces the stable `recovery_decision_invalid` boundary
and cannot move active artifacts. Historical archived records keep their
immutable bytes and historical projection; this current-read rule does not
retroactively rewrite or reclassify them.

New Runtime-created successors must include `predecessorWorkItemId`,
`predecessorContractDigest`, and `recoveryDecisionPath`. A legacy successor
that predates those fields is compatible only when its recovery receipt binds
the exact predecessor/successor/repository digests and the successor has a
verified archive, strict verification evidence, and a confirmed structured
close. The new append-only supersession receipt records
`successorBindingMode: legacy_terminal_evidence`; any missing, foreign,
stale, malformed, symlinked, or incomplete terminal evidence remains
`recovery_decision_invalid`. This path is an explicitly bounded historical
compatibility projection, never an unqualified green result, and it never
rewrites predecessor bytes.

An archived Work Item whose manifest is still `archived` may receive a valid,
append-only `supersede` recovery decision after the original archive (for
example when the provider's PR base cannot be reconciled with the frozen
Contract base). The Runtime may then close that predecessor through the
explicit recovery path without rewriting the archive manifest or its artifact
bytes. A normal archived Work Item with a bound resource context but no valid
provider finalization receipt remains yellow/not-ready; an invalid recovery
candidate is never allowed to bypass that finalization gate.

Recovery receipts are an append-only chain. When the canonical
`<id>.recovery.json` is an earlier retry, CI resolves valid digest-suffixed
`<id>.recovery.<digest>.json` successor/supersession records and binds the
selected path in each parity projection. Invalid or ambiguous candidates
remain fail-closed; the gate never treats a retry as a terminal successor.
When a retry's predecessor Contract, Summary, Outcome, or Events digest no
longer matches the archived record after fresh verification, CI treats that
retry as consumed historical evidence and continues to the actual
finalization decision. A retry with matching bindings and an explicit blocked
Summary remains a current recovery boundary.

A `retry` decision is an explicit lifecycle transition, not a green claim. If
a failed gate left the active item in `finish_ready`, Runtime moves only the
current Summary back to the legal `checkpointed` retry point and clears the
transient failure projection. The blocked Outcome and predecessor digests
remain referenced by the append-only recovery receipt; a fresh `verify` and
`finish` must generate the next current Outcome. Other lifecycle states reject
retry. Superseded manifests bind copied report digests directly, so historical
Outcome bytes are never rewritten merely to embed generated task-report
digests.

When a human-authorized retry follows a `finish.lifecycle` failure, Runtime may set an
explicit `recoveryRetryPending` marker. That marker permits one fresh verification attempt
against the recorded recovery receipt; it never synthesizes a green preflight. `finish` clears
the marker only after replacement report and event bindings succeed, so a partial retry remains
visible and recoverable.

Merge is not Work Item closure. After hosted checks pass, the exact branch and
worktree are a separate resource-finalization boundary:

```text
finalize-plan → finalize → finalize-verify → close
```

These are Runtime commands. They require an explicit `--repo` and a typed,
identity-bound context/receipt; an authorized operator performs the exact
provider cleanup under the accepted plan, then `finalize` records the observed
identity-bound receipt. The Runtime does not delete resources. `finalize-verify`
validates that receipt. A Work Item may be archived only after verification,
and a new resource-bound Work Item may be closed only after `finalize-verify`
accepts an identity-bound `Deleted` receipt. `close` records the terminal
decision and does not delete the Work Item branch or worktree. A
`Retained` receipt is an intermediate merge observation or an explicit legacy
recovery fact; it never authorizes a new close. Archived verification evidence
remains immutable historical truth: after a Runtime upgrade it is projected as
historical rather than revalidated as a current result, while a new
finalization receipt is bound to the Runtime executing the close request. The
`pending:<stable-reference>` provider sentinel is provisional, like `unknown`,
and cannot pass `finish` or `archive`; replace it with the exact reviewed
resource context before recording verification and terminal lifecycle evidence.

Structural close is followed by a controlled documentation projection and the
terminal default-branch check:

```text
close → promote closed docs → terminal CI
```

Run `cargo run --locked --offline -p cockpit-repository --bin
cockpit-promotion-evidence-input -- <repo> <id> --promote` from the synchronized
detached closure context, then run `cargo run --locked --offline -p
cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> --check-all`.
The native Rust command first validates regular non-symlink archive,
verification, linear finalization, sequence-2 deleted, merge, and structured
close identities. It changes only the exact three Work Item documents'
machine-owned lifecycle frontmatter and the exact Work Item row in each
reference-parity document. It does not rewrite body prose or `.ai` lifecycle
truth. Invalid input fails before writes; a stale projection fails the quality
gate. This is an explicit repository workflow command, not an automatic
Runtime Core Markdown mutation.

There is one bounded terminal exception. A documentation-promotion Work Item
whose archived Contract has an exact docs-only scope containing its own
tri-language pages and all three parity ledgers is the projection boundary
itself. Its conditional pre-archive row remains intentional after close;
`--check-all` validates the terminal evidence but does not create a recursive
successor to rewrite the same Work Item. Any mixed, wildcard, or malformed
scope remains subject to normal fail-closed promotion.

## Source-only publication

For a clean public checkout, use the source-only release mode rather than committing private Work Items or their receipts. After standard PR CI and merge, run the read-only source provider preflight with the exact source commit, merged PR number, standard CI run ID and planned tag. Supply the previous published tag unless GitHub verifies this is the first publication. The preview reports the source and version, official targets, any tag conflict, and the typed release plan without creating a tag or granting authority. In Actions, select `source_only_preview=true` instead of `publish_candidate` to verify the same provider checks on the official workflow without building packages.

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
  merged head, remote, default branch, and intended cleanup. It never deletes a
  branch or worktree.
- `finalize` may act only on the exact merged branch/worktree after the PR,
  head, dirty-state, and protection checks pass. Silent branch deletion is
  forbidden.
- `finalize-verify` validates the identity-bound finalization receipt and
  repository-local postconditions. Provider-side state comes from delegated
  evidence; the Runtime does not directly query the provider. Synchronized
  default-branch and clean-worktree readiness are checked separately. A
  provider error, identity mismatch, or incomplete observation is `unknown`
  and keeps the Work Item open for recovery; it is not permission to continue.
- `retain` is an explicit human decision, with owner, reason, scope, and an
  expiry/review condition. Retained resources never silently become cleanup
  success and cannot authorize a new `close`; an older closed record may only
  receive the bounded deleted reconciliation described above.
- `close` must not occur before `finalize-verify` succeeds with `Deleted`.
  Every failure preserves the retry identity and a visible yellow/red Outcome.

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

## Registering a complete old v1 source

Use the [explicit legacy source registration commands](commands.md#explicit-present-day-registration-of-legacy-v1-source) only under current authority for that exact destination. Keep a complete independent source at a full commit and persist the original plan and record bytes separately before writing. Registration records current `explicit_attestation`, preserving historical producer, time, verification and provider facts.

Read-only plan and explicit record are separate actions. R precedes G; a later lawful Retained→Deleted append freezes E before T through the same guarded finalization writer. For partial states, use `resume` or `resume_extension` with the independently retained original bytes/digests. A root repair that reports pending does not accept an incomplete extension or release closed/scope. Query status after uncertain publication and preserve canonical files.

A complete registration does not require the original source to remain online. Explicit external dependencies still must validate. Ordinary/v2/unregistered-v1 behavior is not automatically migrated, and total loss or rollback of all local registration anchors is not detectable. See the command reference for strict field roles and finite budgets.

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

Schema-v3 resource finalization uses `postMergeSync.lifecycleLayout` (`separate` or `combined`) and `postMergeSync.documentation` (`projected` or `absent`). Schema-v1 and schema-v2 retain their original rules. `combined` binds one real parent-to-commit finish/archive transition; it never invents an intermediate commit. The Runtime validates the canonical Summary, Outcome, reports, events, archive manifest and verification bindings together. Frozen reports may retain historical active paths. Existing verification and failed attempts keep their original bytes and Runtime identity; newly added attempts require execution bindings.

The source PR identity remains immutable. The sync PR binds its actual base, head and merge; its base must contain the source merge. Runtime proves the conflict-free Git merge result, rejecting conflicts and additional merge content instead of assuming the merge tree equals the sync head tree. Only this Work Item's lifecycle artifacts and required documentation may change on the sync branch.

`absent` is explicit evidence, not a documentation waiver: the source head, lifecycle parent, archive, sync base/head and merge must have no Work Item page, parity entry or active documentation reference, and the Contract must permit that absence. Historical evidence and report references remain valid. Provider identity, freshness and ambiguity checks, a surviving control checkout in the same Git common directory, Retained → Deleted, finalize-verify and a distinct real human close decision remain mandatory.


## Bounded task authorization

Opt in with a complete native `governanceProfile.taskAuthorization` policy; legacy and strict mode remain unchanged. Initial CLI `start --task-authorization <policy.json>` and MCP `work_item_start` with `taskAuthorization` save this typed policy. For a new owner decision, use staged start (`prepare:false` in MCP; omit CLI `--prepare`) so all declarations and source references are present before preflight, actual owner review and checkpoint. MCP's existing prepared default remains `true`.

The policy contains `schemaVersion:1`, an explicit `agentActor`, `authoritySource`, finite `allowedActions`, a subset `closeoutActions`, optional RFC3339 `expiresAt`, and an explicit `publicTarget` (`provider`, `repository`, `baseBranch`) when public actions are included. The native owner decision binds repository, Work Item, goal, paths, actions and verification standard. A caller file, actor string, or self-declared source is not human or external identity authentication. No host/provider approval is granted by this local mechanism.

For supported operations pass the actual typed caller (`schemaVersion`, `actor`, `authoritySource`, `assurance:"self_declared"`) using CLI `--task-caller <caller.json>` or MCP `taskCaller`. The Runtime repeats the current boundary checks under the Work Item lock, including at actual verification process spawn and cache-drift fallback. Calls without context do not inherit the configured actor. Unsupported Task-mode legacy closeout registration is refused explicitly. Resource targets currently require an exact GitHub PR URL matching the owner-bound repository and base; bind a new resource after archive without rewriting the owner Contract.

Resume with per-WI CLI `work-item status --json --authorization-request <request.json>` or MCP `work_item_status.authorizationRequest`. The strict request contains `schemaVersion:1`, `caller`, `action`, exact relative `paths`, and optional `publicTarget`. It is incompatible with all-WI queries. The response separates authority, evidence freshness, current action admission and `nextAction`: continue, reverify, resolve the current gate, check the native operation boundary (`check_operation_boundary`), check the host boundary, or stop. A query result is not a cached permit. Normal in-scope source commits preserve the grant; they can invalidate test evidence and require actual revalidation. New scope, permission, goal or acceptance/command changes still use the existing owner/mechanical-review rules.

Authority ends on delivery completion, withdrawal or the declared deadline, whichever happens first. To narrow the exact current grant, record `taskAuthorizationTermination` through controls with `schemaVersion:1`, current `grantId`, `decision:"withdrawn"` or `"completed"`, explicit `caller` and `reason`. The immutable bound record is idempotent and cannot restore authority or manufacture business success. Expiry is checked again at each boundary; a child is not started when the remaining time cannot fit its immutable declared budget. An already running effect is observed at its safe boundary, not blindly rolled back.

Archived work permits only declared remaining delivery/resource actions. After a separately valid native human close, only explicitly preauthorized native closeout publication and auxiliary cleanup remain eligible; source work cannot reopen. Mark delivery completed when these duties finish, or stop at withdrawal/deadline. Human close remains separate. This feature is opt-in source functionality; this Work Item does not enable it for itself, replace the shared Runtime, enable external B, or activate production permissions.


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

Document scope grants permission to edit; it does not by itself require a Work Item ledger entry. Broad document patterns do not trigger one. An exact ledger artifact, an explicit policy requirement or an existing registration still does. For source-only delivery, check the clean checkout of the exact candidate before pushing; do not copy the local Work Item or its evidence to make the check pass.

```text
ai-cockpit __governance-integrity-source-only --repo . --report target/governance-integrity-report.json
```

The verification receipt's `status` is preparation guidance. `pending_generation` means no usable verification receipt was found; it does not mean a job is running. `ready` requires the existing receipt check to accept the current Contract, source snapshot, and Runtime. `stale`, `contradictory`, and `unknown` are not ready. When verification moves the item to `finish` as its next safe action, read `verification` and `evidenceFreshness` from `work-item status --json` rather than rerunning preflight. Final gates still validate independently.

## Review cleanup after replacement

The target repository is not tied to GitHub or a branch called main. The replacement record and both Work Item Contracts establish the repository, old and new review, and configured development base. GitHub pull requests and GitLab merge requests use their own provider. When the host or binding cannot be verified, the plan explains what to resolve and performs no remote mutation.

Use `ai-cockpit work-item superseded-review-plan --repo . --id <predecessor>` to inspect the exact plan before acting. The replacement Work Item’s start and preflight checklists surface the same closeout plan, including when the provider or configured Git fetch remote is not yet bound. The predecessor’s individual status exposes it through CLI and MCP. Add `--observe` to get the current provider state without changing the review. `--close` requires the replacement Work Item's owner-bound `close_superseded_review` task grant and its explicit repository and base. It closes only the old PR or MR, never merges, reopens, deletes a branch, or changes earlier records.

There is no atomic commit check for this provider operation. The grant covers the specific review; the Runtime checks its head before sending and reads it back afterwards. If the result is uncertain, run `--observe` again on the same review; the attempt record prevents resending the close. A missing adapter or lost connection is not evidence of closure.

At Work Item start, the shared CLI/MCP `usageTracking` hint describes optional, host-neutral recording. Hosts can provide counters for identified Work Item events through the existing usage record command or tool. Never import a whole shared conversation total as one Work Item. If the host cannot supply counters, an Agent may optionally report an `agent-estimate` with the observed range in its evidence; leave unavailable fields null. The Outcome displays estimates separately and never adds them to reported totals. No private host logs are scanned and missing usage does not block finish.

For a review abandoned without a replacement, use `work-item withdrawn-review` to identify the archived review and its current head. Applying the withdrawal requires the exact URL, head and reason, and the authenticated provider author. No branch or archived evidence is removed.
