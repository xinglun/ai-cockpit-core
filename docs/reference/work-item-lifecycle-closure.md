---
author: AI Cockpit maintainers
title: Work Item lifecycle closure
description: Safely close a reviewed Work Item after archive, merge, and exact cleanup.
audience: [adopter, maintainer, reviewer]
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Work Item lifecycle closure

[简体中文](work-item-lifecycle-closure.zh-CN.md) · [日本語](work-item-lifecycle-closure.ja.md)

Closure is the final handoff after `start → preflight → checkpoint → verify →
finish → archive`. It is not a branch-deletion shortcut. For a resource-bound
Work Item, the reviewed PR, exact Work Item head, archived Contract, Summary and
evidence, provider-side cleanup, and
synchronized base must be supported by identity-bound evidence. The Runtime
validates its receipts and local postconditions; it does not perform provider
deletion or directly query provider state. `ready_on_base` additionally
requires the synchronized base and clean-worktree readiness checks.

`WorkItemState::transition_to` validates a typed state transition without I/O.
Observation, authorization, evidence validation, and persistence remain the
responsibility of the surrounding Runtime operation.

## Ordinary local route

For a Work Item with no external resource bound, use the same `attach`, `start`,
`preflight`, `checkpoint`, `verify`, `finish`, `archive`, and `close` commands.
A repository with no remotes uses the committed branch checked out in its
primary worktree as the local base. A linked worktree must start on a different
branch at that same commit; an eligible sole primary checkout can work in
place. A clean linked branch at the local base is `ready_for_work_item`, not
`ready_on_base`. Commit the archive in Git before recording the explicit human close
decision. A PR, hosted service, and provider finalization receipt are not
required for this ordinary route. Local verification does not satisfy a
declared hosted evidence requirement; the step requiring that evidence
remains blocked if it is missing or unknown.

### Existing remote with a development branch

During initial attachment, `ai-cockpit attach --repo <clone>` offers a terminal
user the locally observed tracked branches when there are multiple choices.
The terminal user can choose a branch or explicitly press Enter to keep the
legacy default. A noninteractive first attachment with multiple choices
lists them and stops without writing until an explicit choice is supplied.
Use `attach --repo <clone> --list-development-bases` for a read-only JSON list. Set the initial choice or change it later from the
primary checkout with `attach --repo <clone> --development-base origin:develop`
(or for example `origin:main`). The exact remote and branch are stored in the
project configuration. Plain reattachment preserves the selection. If the
primary checkout has an active Work Item, finish it before changing the
setting; a change does not repin active or archived Work Items.

Synchronize the selected remote-tracking ref, then start on a dedicated
branch/worktree at that exact commit. The start fact records the remote,
target ref, tracking ref and revision. Without a selection the existing base
selection behavior remains; an explicit but unresolved selection does not
fall back to a different branch.

Commit the archive and, when the explicit human close decision has been
recorded, commit that decision before the ordinary delivery merge. Push the
task branch and use the team's existing human-reviewed MR/PR to merge into the
selected development branch. Before cleaning up, confirm the exact source head
and intended target were merged and that the close records reached the target.
After synchronizing the tracking ref, Git ancestry can prove a regular merge
or fast-forward that preserved the task commit. A squash or rebase can change
the commit identity: absence of ancestry is not proof it was not merged, and
matching content alone is not proof of MR/PR approval. Use the team's confirmed
merge record for those cases. Remove only the intended remote task branch,
local task branch and worktree through the team's existing Git process. The
Runtime does not push, merge or delete, and a missing remote-tracking ref does
not prove the remote branch is deleted. `work-item ordinary-cleanup` can record
whether the bound local branch and worktree were removed. The receipt covers
those local observations only. For a GitLab MR, rely on the team's GitLab
records for review, merge and remote branch deletion.

## Resource-bound route

```text
resource-bound:
verify → finish → push → reviewed PR and hosted checks → merge
→ declared acceptance evidence → archive → synchronize default branch
→ perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close → clean closure/control context
```

After merge and declared acceptance, an authorized operator performs the exact
provider cleanup under the accepted plan. The Runtime does not delete the
branch or worktree: `finalize` records the observed identity-bound receipt,
then `finalize-verify` validates it before close. A retained resource or
missing receipt does not authorize a new resource-bound close. Run the
repository-bound close command only after that verification succeeds. `close`
validates and records the terminal human decision; it does not delete the Work
Item branch or worktree. A provider must not auto-delete the branch to bypass
this proof. Synchronize the default branch as required by the Contract before
resource finalization. Any cleanup after close is limited to the
closure/control context and readiness checks.

`ready_on_base` means the invoking checkout is clean and on the synchronized
default branch. `closed_but_current_worktree_detached` means closure succeeded
but another verified worktree owns the base; continue from that printed base
worktree instead of treating the detached checkout as ready.


### GitLab verification recorded after the source merge

The verification host can attest the authenticated caller and the exact admitted attempt.
The report binds the repository, Work Item, Contract, verification plan, source snapshot
and immutable execution receipt. Finalization, its read-only recheck, Work Item close,
and hosted archive review use the same verifier. Trust keys and a minimum revocation version and the expected digest of
the current signed revocation list come from the trusted host outside the checkout.
The host must supply a current checkpoint independently of the submitted archive.

If the proof or current revocation information is unavailable, obtain a fresh trusted
checkpoint or safely rerun the verification under an authorized host. The original
admission proof carries no authority to finalize or close the Work Item.

## Recovery and historical boundaries

Any missing, stale, foreign, or contradictory fact fails closed and preserves
the retry identity. A provider anomaly or stacked-PR recovery uses a separate,
explicit receipt; it never rewrites an immutable archive or turns an open PR
into a merged one. Historical source `make` commands and Python orchestration
are not Runtime commands. The Rust route preserves the same intent—review,
archive, exact cleanup—with explicit `--repo` and repository-local evidence.

### Historical archive quarantine

An explicitly authorized `supersede` recovery may close an immutable archived
predecessor when a legacy optional Task Outcome Markdown artifact no longer
matches its archived manifest digest. The recovery receipt must bind the exact
archive-manifest bytes with `predecessorArchiveManifestDigest`. The Runtime
never rewrites the artifact or manifest; it records a `historical_low`
`historicalArchiveIntegrity` marker in the close receipt and projects the
historical item as yellow, not as a current green verification. Required
Contract/Summary/Outcome bytes, identity, events, and all other artifact
integrity checks remain fail-closed. A missing, foreign, malformed, symlinked,
or differently digested manifest cannot use this quarantine path.

## Successor and historical recovery

A blocked predecessor does not become successful because a corrective successor
exists. Its failed evidence remains immutable and is projected as historical.
`work-item recover` accepts only an identity-bound retry, successor, or
supersede receipt that names the predecessor, successor (when applicable),
repository, archived Contract/Summary/Outcome digests, authority, and reason.
Missing, stale, foreign, or unrelated receipts remain fail-closed; they cannot
mask an unrelated Contract or Summary error.

Legacy resource-finalization records have a separate read-only path:

```sh
ai-cockpit work-item finalize-recovery-plan --repo <path> --id <id>
ai-cockpit work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>
```

For a historical direct merge with no provider PR, the plan may include the
real merge commit and parents. The resulting recovery is explicitly
historical/low-assurance and never invents a PR number or rewrites the old
receipt. The same rule covers shared-worktree `retained` history: the actual
resource disposition is recorded, not changed merely to satisfy a newer
Runtime.

When an older shared-primary receipt has no explicit `historical` field,
`finalize-verify` performs the same narrow, read-only projection only after
confirming `provider=local`, Contract/receipt identity, primary-checkout
topology, and retained clean resources. `close` may then consume that
`historical_low` result. Any missing or contradictory fact still requires the
explicit recovery plan/receipt; no archive or predecessor bytes are copied or
rewritten.

Provider-only post-archive or stacked-PR anomalies are not ordinary closure
shortcuts. They require a separate, human-authorized, append-only evidence
boundary supplied by the provider; the Runtime still requires exact Work Item,
repository, branch/head, archive, and clean-base bindings. An open or
unverifiable PR is never treated as merged, and a provider-specific Make/Python
recovery command from the reference project is not a Rust command.

The final state is therefore both a lifecycle fact and a handoff: `ready_on_base`
means the invoking checkout is clean on the synchronized default branch;
`closed_but_current_worktree_detached` means closure succeeded elsewhere and
the printed base worktree must be used for the next Work Item.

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

**`PreflightResult`.** The persisted preflight decision plus the repository-relative files this
explicit write operation actually changed.

**`action_admission`.** The same versioned action/blocker/next-step snapshot returned by
`work-item status`, when this Contract belongs to an active Work Item.

**`work_item_start_advisory`.** Inspect residual Work Item resources before a new Work Item is started.

This is deliberately a read-only advisory.  It tells an Agent which
branches, linked worktrees, active Work Items, and persisted cleanup
obligations need attention.  Only an exact identity/resource collision is
classified as a conflict; unrelated leftovers remain warnings so they do
not turn normal development into a forced stop.

**`start_work_item_prepared`.** One-shot agent entry: create/activate a Work Item, append the supplied
source references, persist its preflight, and create exactly one
before-edit checkpoint when no blocker or human-confirmation boundary is
present. A yellow verification-pending result is checkpointable; it does
not claim that verification has already passed.

**`start_work_item_with_preparation`.** Explicit staged startup writes the complete declaration but performs no
preflight or checkpoint. Omitting MCP preparation uses the default startup route.

**`activate_not_ready_scaffold`.** Activate a recovery-generated `not_ready` scaffold without replacing its
predecessor binding or repository facts.  A scaffold created by
`work-item recover` is intentionally reserved first; `start` is the
explicit human-owned transition that supplies governance fields and makes
it eligible for preflight.  Ordinary duplicate starts still fail closed.

**`default_verification_commands`.** Select only verification commands that the current repository can support
from observed build facts. Cargo's `--locked` mode is valid only when the
repository actually contains a lockfile; declaring it for a lockfile-less
adopter makes the Contract impossible to execute. Non-Cargo repositories
receive no invented command and must declare an owner-approved check.

**`scaffold_work_item`.** Create a deterministic, validator-readable Work Item skeleton.

This is the single scaffold writer used by both the transitional `start`
lifecycle and the user-facing `work-item new` command. The caller supplies
only fields that are explicitly human-owned; the repository facts are read
from one fresh snapshot and the attached profile.

**`scaffold_work_item_for_recovery`.** Create a recovery successor scaffold.  Recovery is not an independent
next Work Item, so it may be created while its predecessor is archived and
awaiting the explicit recovery/close decision.  It still uses the same
atomic scaffold writer and repository-local identity facts.

**`CheckpointObservation`.** Facts gathered for one checkpoint request. This is the observation phase;
governance and persistence consume the same Contract, Git snapshot, and
digests rather than capturing a second snapshot in the use case body.

**`checkpoint_governance_checks`.** Governance-only checks over already observed checkpoint facts. The
existing governance decision remains the single policy authority and is
evaluated against the captured snapshot; this helper does not persist.

**`synchronize_scenario_coverage_projection`.** Append a Contract-amendment revalidation record without rewriting the
immutable `before_edit` checkpoint.  A post-verification amendment marks
every prior required result stale; a fresh preflight and verification must
clear that marker before finish/archive/close can proceed.

**`amend_work_item_contract`.** Apply a typed, reasoned Contract amendment and record its revalidation.
Legacy additive inputs are translated to the same typed operation path;
repository identity, observed facts, lifecycle state, and evidence remain
outside generic amendment.

**`preflight_work_item`.** Evaluate and persist the preflight decision for an active Work Item.

Preflight is intentionally a repository-local receipt rather than process
state. A yellow result may be recorded before verification (for example,
when the Contract requires a verification receipt that does not exist yet),
while evidence produced only by later release/adopter/close stages is
deferred to those completion boundaries. `finish` requires a fresh green
result for the current source-verification boundary.

**`preflight_work_item_report`.** Evaluate and persist preflight, returning the paths actually changed by
this explicit write operation.

**`preflight_work_item_with_runtime`.** Evaluate and persist preflight while binding evidence checks to the
Runtime executing the request.  CLI and MCP use this entry point so a
foreign Runtime receipt cannot make the lifecycle appear green.

**`finish_work_item_with_runtime`.** Finish a Work Item while requiring evidence produced by the current
Runtime executable. CLI and MCP use the Runtime-bound entry point. Embedders
that manage Runtime identity separately can use the unbound wrapper.

**`validate_archived_revalidation_evidence`.** Validate the historical verification envelope used by an archived
Contract-amendment revalidation.  The current archive Contract may have a
different digest, but the old evidence must remain an intact, successful,
repository-bound v2 record and its bytes are never rewritten.

**`replacement_retirement_outcome_is_bound`.** A replacement retirement creates the predecessor's historical Outcome
after the successor decision is recorded. Permit precisely that transition
only when the immutable replacement manifest, retirement receipt, and
archived Outcome all bind the same predecessor and successor.

**`retry_contract_transition_is_bound`.** A retry normally remains bound to the exact Contract that existed when the
human decision was recorded.  A controlled `finalize-plan` or bounded
Contract amendment may advance that Contract before the fresh verification
cycle starts, however.  The generated Summary marker tracks the latest
Contract accepted by those Runtime operations; the narrow historical
checkpoint-evidence fallback keeps an interrupted pre-marker migration
recoverable without trusting an arbitrary Contract edit.

**`require_current_retry_recovery_binding`.** Verify that a pending retry marker is backed by the current Runtime-owned
recovery receipt before any lifecycle operation consumes the marker.

**`validate_selected_legacy_terminal_successor`.** Resolve the exact prior successor selection without recursively asking the
recovery loader to validate a terminal successor that is being validated
by this very selection. The caller has already validated its own
predecessor bindings; the old receipt must repeat those same fixed facts.

**`reject_current_task_outcome_markers_in_legacy_archive`.** Capture a no-Git legacy terminal archive only for the explicit recovery
selection lane. Every manifest-declared file remains byte-bound; this
adapter does not claim a Git-authenticated archive introduction.

**`validate_legacy_successor_terminal_evidence`.** Validate the narrow compatibility boundary for a successor Contract
emitted before predecessor fields became mandatory. This is deliberately
stricter than merely finding an archive: every terminal projection and its
repository/Work Item bindings must be present and content-bound.

**`ArchivedContractRevalidationRequest`.** Record an append-only successor revalidation for an archived Work Item
whose reviewed Contract bytes changed after the historical verification.
The command derives every repository fact from current archive bytes and
requires explicit human authority; it never edits the predecessor archive
or evidence.

**`ArchivedVerificationRecoveryRequest`.** Request for an append-only verification recovery of an archived Work Item.
This is intentionally different from Contract revalidation: the archived
Contract remains unchanged and only a stale source-evidence projection is
replaced by a fresh, Runtime-produced verification receipt.

**`archived_verification_recovery_state`.** Return the current validity of an append-only archived source-integration
recovery.  A valid recovery replaces exactly the stale
`evidence_class_projection` judgment; it never makes another archived Work
Item or another evidence class current.

**`require_archived_verification_recovery_preconditions`.** Reject an archived recovery request before the expensive verification
command starts.  The final recorder repeats these checks under the
lifecycle lock, so this is an early-failure optimization rather than a
second authority.

**`record_archived_verification_recovery_with_runtime`.** Record a fresh current-Runtime verification for an archived Work Item.
The predecessor archive, outcome, Summary, and historical verification
evidence are never overwritten.

**`record_recovery_decision`.** Record an immutable, repository-bound retry, successor, or supersession decision. The
receipt binds the predecessor's exact Contract/Summary/Outcome/Event
digests and the Runtime identity. A second decision is appended under a
digest-suffixed filename; no predecessor bytes are replaced.

**`record_selected_successor_lineage_recovery`.** Record an append-only recovery for an already selected multi-hop successor
lineage. All bytes and identities are validated before the receipt is
written; this route never creates a successor and never rewrites a node.

**`closeout_recovery_closed_head`.** Read the exact historical head named by the immutable close. The current
resolver still validates the entire chain, including filename digests,
predecessors, sequence, identity, forks and governance-append constraints.

**`closeout_recovery_payload_matches`.** Compare against the complete archive and applicable decision inventory,
rather than trusting two matching but potentially truncated digest lists.

**`legacy_source_history_inventory`.** Validate existing historical semantics without recursively consuming the
source-registration obligation currently being assessed. The caller must
conjoin registration integrity for status; cross-WI visits remain bounded.

**`plan_cross_checkout_closeout_recovery`.** Build a read-only plan to restore a verified archived closeout from another
checkout of the same logical repository. The source Runtime projection,
archive manifest, close decision, and any provider finalization binding
must all be current before the plan is admitted.

**`closeout_recovery_install_immutable`.** Install one recovery file without replacing an existing path. A completed
temporary inode is linked into place; a crash before that point cannot
leave a partial evidence file under its canonical name.

**`recover_cross_checkout_closeout`.** Import exact evidence for one already closed Work Item from another
checkout of the same logical repository. The destination is locked for the
selected Work Item, conflicting files are never replaced, and its close
decision is installed last as the recoverable completion marker.

**`selected_successor_lineage_recovery_resolves_pending_close`.** Read a valid aggregate recovery receipt and report whether it covers an
archived node. Invalid or ambiguous aggregate receipts never hide a close
obligation from repository readiness.

**`preserve_task_outcome_projection_predecessor`.** Keep a replaced finish projection byte-for-byte inside its Summary before
the native retry path writes a new active report.

**`prepare_retryable_lifecycle`.** Restore the only legal retry point after a lifecycle gate has projected a
blocked Outcome.  The failed Outcome remains bound by the recovery receipt;
a fresh verify/finish cycle will generate the next current projection.

**`record_process_start`.** The Summary is a WI-local index, not an authority to signal a numeric PID.
The immutable execution checkpoint remains the source of the execution ID.

**`work_item_process_cleanup_report`.** A separate CLI process does not inherit a Child handle. A historical PID
can be reported, but can never be used here as a signal or wait target.

**`work_item_process_cleanup_with_caller`.** Request cleanup only from a live supervisor that still owns the exact
Child. The Summary's PID is a correlation fact, never signal authority.

**`VerificationRunCheckpoint`.** A diagnostic boundary prepared from the current plan before dispatch.
An interrupted run is never a complete attempt, a formal receipt or reuse
authority. Its completed receipts are actual observations; failed workers
remain execution-unknown because an error can precede or follow spawning.

**`record_interrupted`.** Append a failure fact through the pinned destination without consulting
Git/history again. Partition every planned node exactly once; uncertainty
is not inferred to mean an unstarted or successful process.

**`interruption_facts`.** Assemble the captured plan and exact node partition without filesystem
access. Returning facts does not claim they were published or validated.

**`VerificationExecutionCheckpoint`.** Execution facts captured before any post-command Git/history observation.
This is deliberately a different kind from a reusable verification attempt:
an exit status alone has not passed post-execution identity validation.

**`persist_verification_attempt`.** Persist the result of a verification attempt independently of completion
evidence. This is an append-only, identity-bound record: a failed
precondition or a later receipt-writing error must not erase the exit
status and bounded diagnostics produced by the executor.

**`persist_verification_attempt_superseding`.** Persist a terminal receipt-rejection attempt that explicitly supersedes
the execution-only attempt for the same completed verification. The link
preserves append-only history while making the final outcome independent
of wall-clock timestamp precision or digest sort order.

**`load_reusable_verification_attempt`.** Load one prior successful execution whose execution identity is unchanged.
A Contract digest may change when only governance projection is corrected;
the execution-scope digest remains the compatibility boundary, while the
later formal evidence write binds the result to the current Contract.

**`current_verification_attempt_projection`.** Find the latest integrity-checked attempt that still applies to the
current repository, Contract, Runtime (when known), and source snapshot.
Invalid or stale files remain untouched and are never projected as current.

**`record_verification_with_runtime`.** Record verification evidence while binding it to the Runtime that is
executing the request.  The legacy `*_with_snapshot` API remains available
for embedders that intentionally own their Runtime identity; all CLI/MCP
paths use this function so a foreign but well-formed digest cannot pass a
current lifecycle operation.

**`record_verification_with_caller`.** Current caller-bearing receipt publication. Immutable attempts remain
separate historical facts even if the grant ends before publication.

**`VerificationRecordTransaction`.** Keep the generated completion projection atomic across all of the files
written by verification recording.  Verification execution is an
independent, append-only fact, but the evidence, Summary, Outcome, and
task-report files form one lifecycle projection.  If a later projection
step rejects the result, restore the exact bytes that existed before the
attempt so a partial completion cannot masquerade as a valid retry.

**`refresh_active_outcome_verification_binding`.** Refresh verification evidence after a same-source retry while finish-ready.
The finish report is frozen: updating this binding must preserve both report
artifacts and their original finish policy/digests byte for byte.

**`MAX_RECOVERY_UNKNOWN_ITEMS`.** Replace a blocked active Outcome after the explicitly authorized retry has
produced a fresh, identity-bound verification.  Failure events remain
append-only; this file is only the current projection consumed by
`finish`/`archive` and must no longer strand the repaired lifecycle.

**`bind_typed_verification_receipt`.** Bind a raw execution result to its Work Item/repository/Runtime identity
and deserialize it through the strict wire type.  The CLI's raw result has
runtime fields at the envelope level; they are removed before adding the
required nested identity fields to the persisted receipt.

**`plan_local_node_reuse`.** Corrupt or unreadable optional evidence never authorizes reuse. Fresh execution
remains subject to the ordinary caller/declaration and start gates.

**`LocalNodeExecutionContext`.** An opaque native run may exempt only its own prepared checkpoint. Fresh is
restrictive: the executor still rechecks caller, profile and spawn gates.

**`local_profile_cache_requires_fresh`.** Optional-store problems are restrictive for both local and legacy profile
caches. They never prevent the ordinary fresh executor or core failure write.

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
