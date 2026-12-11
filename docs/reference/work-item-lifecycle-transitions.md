---
author: Ray
title: "Work Item lifecycle state transitions"
description: "Check what each lifecycle command reads or writes and which evidence permits the next Work Item transition."
audience: [adopter, maintainer, reviewer]
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Work Item lifecycle state transitions

[Maintainer contracts](work-item-lifecycle-maintainer-contracts.md) · [Lifecycle closure procedure](work-item-lifecycle-closure.md)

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
