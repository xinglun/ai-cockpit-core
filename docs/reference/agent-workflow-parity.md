---
author: Ray
title: "Pending parity and historical source"
description: "Register temporarily missing parity entries and check older source without claiming implementation is complete."
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Pending parity and historical source

[Workflow and routes](agent-workflow.md) · [日本語](agent-workflow-parity.ja.md) · [简体中文](agent-workflow-parity.zh-CN.md)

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

## Registering a complete old v1 source

Use the [explicit legacy source registration commands](commands.md#explicit-present-day-registration-of-legacy-v1-source) only under current authority for that exact destination. Keep a complete independent source at a full commit and persist the original plan and record bytes separately before writing. Registration records current `explicit_attestation`, preserving historical producer, time, verification and provider facts.

Read-only plan and explicit record are separate actions. R precedes G; a later lawful Retained→Deleted append freezes E before T through the same guarded finalization writer. For partial states, use `resume` or `resume_extension` with the independently retained original bytes/digests. A root repair that reports pending does not accept an incomplete extension or release closed/scope. Query status after uncertain publication and preserve canonical files.

A complete registration does not require the original source to remain online. Explicit external dependencies still must validate. Ordinary/v2/unregistered-v1 behavior is not automatically migrated, and total loss or rollback of all local registration anchors is not detectable. See the command reference for strict field roles and finite budgets.
