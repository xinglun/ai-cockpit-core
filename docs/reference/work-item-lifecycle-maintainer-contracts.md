---
author: Ray
title: "Work Item lifecycle maintainer contracts"
description: "Match each lifecycle decision to the crate and maintainer contract that defines its validation and failure behavior."
audience: [adopter, maintainer, reviewer]
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Work Item lifecycle maintainer contracts

[Lifecycle closure procedure](work-item-lifecycle-closure.md)

## Maintainer contracts

### cockpit-cli / main

**`output_language`.** Select the language used by the human handoff. Adapters should pass the
active conversation language explicitly. The environment fallback keeps
direct CLI use useful while preserving one deterministic protocol mapping.

### cockpit-protocol / usage

**`usage_record_request_schema`.** The MCP request schema projects the same strict Rust request parsed by CLI.
Optional nullable measurements are never filled with zero by the adapter.

### cockpit-repository / archived_reopen

Audited return of an archived, never-merged and never-released Work Item to a
correctable state.

Archive is terminal for ordinary lifecycle commands: `amend` and `retry` only act on
an active Work Item. When a hosted or release gate fails *after* archive but before
the archive reaches the default branch, a human may reopen the same Work Item instead
of opening a successor. The archived bytes are preserved verbatim under
`.ai/work-items/archive-history/<id>/<sequence>/`, the active records are restored,
and the Work Item re-enters the existing audited `retry` boundary. Nothing is removed
from Git history and no tag is touched.

**`finish_commit`.** The commit this Work Item's release candidate was finished at: the parent of the commit
that introduced the archive (or HEAD when the archive is not committed yet).

**`observe_github`.** Observe, read-only, the facts the human decision relies on. Every answer comes from the
service or the local objects, never from the decision file; any query that is not a
definite answer stops the reopen (unknown is never read as "absent" or "unmerged").

**`archive_is_on_default_branch`.** The archive must not have reached the default branch: a merged archive is immutable
history on a protected branch and can only be superseded by a successor.

`git ls-tree` separates "the path is not in that commit" (success, empty output) from a
failed read (non-zero exit, e.g. a damaged object); only the former means "not merged".

**`rollback`.** Undo a half-finished migration. The history backup is removed only after every archived
artifact is back byte-for-byte; any restore error keeps the backup and is reported.

**`reopen_archived_work_item_with_test_hooks`.** Test entry point: `hook` is called with the name of each risky step and may fail it, and
`query` replaces the GitHub read-only query so failure paths can be exercised offline.

**`record_reopen_delegation`.** Record the one-time human delegation. The decision is stored as an immutable,
digest-named record; nothing about scope, tags or a Release is delegated.

**`verified_ci_failures`.** Hosted CI executions for exactly this commit. Only a definite answer counts: an unanswered
query, no execution at all, an execution still in progress, or only passing executions all
stop the reopen.

### cockpit-repository / audit_query

**`query_audit_events`.** Read existing audit sources and usage receipts without creating repository
evidence. Temporal filters use only Runtime recordedAt.

**`export_audit_events_filtered`.** Filtered export deliberately returns the same typed page as audit query.
The existing no-filter `export_audit_events` retains its schema-v1 wire
contract and explicit local output behavior in the transport adapter.

### cockpit-repository / contract_amendment

**`DelegatedDevelopmentReview`.** Runtime-captured local provenance for an agent technical review. It is
deliberately separate from HumanDecision/decisionEvidence.

**`material_review_profile_transition`.** Append-only provenance for an explicitly amended material-review
profile. This preserves the prior exact request and receipt but does
not authorize review under the new profile.

**`ValidatedAmendmentPredecessor`.** A historical Contract obtained from a completely validated committed
amendment chain. No caller can construct this from an arbitrary digest or
a mutable Summary invalidation marker.

**`record_activation_recovery`.** Append a present-time baseline acceptance. This never records a Contract
approval and cannot authenticate the missing historical transition.

**`prepare_activation_transition`.** The caller holds the Work Item lifecycle lock. A zero-history scaffold has
no amendment boundary to bridge; its existing initial-declaration behavior
remains unchanged. Journal-relevant activation is strictly three-field.

**`validated_contract_transition_chain_reaches`.** Prove that one historical Contract digest reaches the current Contract
through the append-only amendment journal and any committed native
activation continuity edge. Unlike verification predecessor recovery,
material-review receipt continuity does not require a checkpointed
verification for the historical Contract.

**`current_amendment_review_request_available`.** Validate the native amendment and its current invalidation projection
before admitting only the operation that generates a review request.

**`reviewed_task_owner_baseline`.** Reuse the fully validated native mechanical-review lineage; never infer
an owner baseline from a caller-supplied file or Summary marker alone.

### cockpit-repository / historical_compatibility

**`close_decision_is_valid_for_status`.** Validate the close receipt before exposing a terminal `closed` status.
Merely finding a decision file is not enough: the record must be a regular
repository-local file with the same Work Item identity, a confirmed closed
state, and a strict structured human decision whose summary agrees with
the structured value. Invalid records remain visible as unknowns and can
never promote an archived Work Item to `closed`.

**`close_decision_is_valid_without_source_registration`.** Lower historical predicate for validating the registration's own immutable
payload. Public status must also conjoin the explicit source obligation.

**`recovered_closeout_files_valid`.** New recoveries leave an independent origin requiring their v2 receipt.
Missing proof cannot fall back to ordinary-close or legacy-v1 semantics.
With no origin, the existing ordinary/v1 compatibility boundary is kept.

**`historical_legacy_close_decision_is_valid`.** 旧 Runtime 的 close receipt 仅在完整 Outcome binding 保留时作为
historical compatibility 接受。当前 close 仍要求 canonical vocabulary。

**`canonical_close_decisions`.** Return the finite vocabulary accepted by the close lifecycle boundary.
Free-form prose remains in `reason`; the read-only status projection has a
separate, evidence-bound compatibility path for complete older receipts.

**`legacy_verification_evidence`.** Return true only for a readable, regular legacy evidence file. Malformed
v2 JSON, symlinks, and v2 records with missing nested identity remain
contradictory/red; current corruption cannot hide behind this projection.

**`infer_legacy_shared_worktree_retained`.** Infer the narrow compatibility classification for a legacy finalization
receipt that predates the explicit `historical` field. A linked worktree
or an external provider is never accepted by this projection.

**`is_historical_successor_binding_error`.** An archived append-only chain may contain an older successor receipt whose
target was never bound (for example, a failed recovery attempt from an
older Runtime).  Once a newer, valid `supersede` receipt exists, that
historical binding failure must not prevent the predecessor from being
projected as superseded.  This exception is intentionally narrow: it only
applies to archived records and only when a later valid candidate wins;
malformed, foreign, or otherwise untrusted receipts still fail closed.

### cockpit-repository / legacy_closeout_source

Explicit present-day proof obligations for legacy-v1 closeouts.

A canonical name is an obligation even when its content is damaged. Parsing
or a foreign identity must never make that Work Item disappear from scope.

**`validate_legacy_closeout_source_wire`.** Validate the raw MCP envelope before duplicate fields can be discarded by
Value deserialization. The envelope allows twice the nested record budget.

**`PinnedRoot`.** A capability opened from the filesystem anchor, never through a target
root or ancestor symlink. Callers canonicalize user aliases once at entry.

**`read_regular_cap_bounded`.** Open without following a link or waiting for a FIFO peer, verify the open
handle is a regular file, then read at most the declared budget plus one.

**`validate_root_repair`.** Repair only the original root pair. New applicable decisions are observed
for freshness but gain no registration authority from this operation.

**`plan_legacy_closeout_source`.** Build an exact frozen present-day observation without writing either repo.
The caller retains this output independently before invoking record.

**`record_legacy_closeout_source`.** Publish requirement first, then the exact frozen registration. Canonical
files are never unlinked on errors; partial publication remains an obligation.

**`read_legacy_closeout_source_input`.** Bound every caller input before parsing and reject duplicate keys. No parent
component or leaf is followed through a symlink.

**`record_extension_locked`.** Sole registered extension publisher; both public transports arrive holding
the same unforgeable repository/Work Item lifecycle guard.

### cockpit-repository / lifecycle

Read this section in [Work Item lifecycle state transitions](work-item-lifecycle-transitions.md#cockpit-repository--lifecycle).

### cockpit-repository / observation_ledger

**`ObservationLedger`.** Request-local, content-bound observations used by Outcome assembly.

The ledger deliberately records content digests and type changes rather
than mtime/size signals. Candidate sets are retained separately from file
dependencies so a new or removed decision cannot be hidden by reusing the
files that were already read.

### cockpit-repository / resource_lifecycle

**`plan_resource_finalization_with_runtime`.** Runtime-aware variant used by the CLI/MCP entrypoints.  The legacy
three-argument function remains available for existing library callers that
only plan an active Contract; an archived handoff requires the executing
Runtime identity so the append-only binding is auditable.

**`closed_finalization_projection_kind`.** Return the historical classification for an old-runtime finalization head
that is already closed.  Historical bytes remain immutable: the only
authority for this projection is the close receipt binding its exact head
path, digest, sequence, Work Item, and repository identity.

**`validate_historical_finalization`.** Validate the additional facts that make a historical compatibility receipt
honest.  The protocol validates the typed shape; this repository-bound
check binds a direct merge to the actual Git commit/parents and restricts
shared-worktree history to the repository's primary checkout.

**`record_historical_finalization_recovery`.** Record an explicit Runtime-bound classification for a legacy finalization
receipt. The predecessor remains byte-for-byte immutable; the new record
is accepted only when it binds the exact predecessor digest and the
current Runtime identity.

**`historical_finalization_recovery_plan`.** Produce a read-only, fact-bound recovery plan for a legacy finalization.
The plan deliberately contains no generated human authority or decision;
it only supplies immutable predecessor facts and, when explicitly given,
Git's real direct-merge parents.

**`record_resource_finalization`.** Persist a provider-side finalization receipt after strict identity and
local postcondition validation.  The Runtime never calls a provider or
deletes a branch implicitly; it records delegated evidence and refuses
close on blocked/unknown/contradictory results.

**`record_resource_finalization_locked`.** The single finalization writer. Callers already holding the same Work Item
lock use this crate-private core rather than recursively acquiring it.

**`prepare_resource_finalization`.** Pure validation shared by ordinary finalization and the legacy extension
planner/writer. Publication is only performed by a matching held-lock core.

**`validate_post_close_finalization_reconciliation`.** A close receipt is immutable, but an older Runtime could record close
while the provider-side finalization receipt was still retained.  Permit
exactly one append-only cleanup transition for that legacy case: the
close must bind the current finalization head, and the new transition must
be the next sequence with a fully deleted result.  New closes are blocked
before this path by `require_resource_finalization_for_close`.

**`finish_has_policy_bound_task_outcome_projection`.** Select archive embedded-report behavior from the fixed finish binding. A
finish cannot delete an inherited policy to choose another renderer; a
policy-free legacy finish remains subject to the caller's separately
validated historical route.

**`validate_post_merge_layout_stages`.** Schema-v3 validates lifecycle artifacts rather than prescribing how many
commits the operator used. No historical stage is synthesized or rewritten.

**`reconcile_finish_process_cleanup`.** Verification may append a WI-local process observation after the last
pre-finish commit. Admit only a suffix linked to an immutable, completed
execution checkpoint. Numeric PIDs remain observations, never signal
authority; all other Summary fields still require exact projection bytes.

**`require_resource_task_caller`.** This is a local task boundary only. Existing provider/receipt/sequence and
human-close checks still determine whether the requested operation is valid.

### cockpit-repository / usage

**`validate_frozen_usage_snapshot`.** A finish report's receipt refs are a frozen claim about evidence already
observed. Reconstruct that exact cutoff from immutable receipt files so a
missing or time-shifted receipt cannot become "no usage collected".

**`record_work_item_usage`.** Append one caller-submitted usage claim through a fresh Runtime admission.
No caller-supplied source kind can raise model or count assurance.

**`query_work_item_usage`.** Apply an exact filter to the reported model. The configured model is
retained in receipts but never substituted for the reported model.

**`read_work_item_usage_receipts`.** Return typed receipt metadata without loading the referenced source
payload. Callers can verify each receipt against the query's digest refs.

**`all_usage_receipts`.** Return only validated receipt metadata and byte refs for the shared audit
reader. This is read-only and retains the same frozen-report checks as a
Work Item usage query.

### cockpit-repository / usage_import

**`import_work_item_usage`.** Parse supplied bytes under the same lock/read/admission boundary as explicit usage records.
Source labels and hashes never promote the result to authenticated metering.

### Reopen and prepared verification

An archived reopen depends on an explicit human decision or standing human
delegation recorded for that reopen. The read-only provider query can report
no answer. The finite compatibility request is read-only. Prepared
verification plans derive executable arguments from current requests, and the
opaque prepared-run identity comes from the durable native run record.
