---
author: AI Cockpit maintainers
title: Input trust data flow
description: Provenance-aware handling of repository content, tool output, and generated interpretations.
audience:
  - adopter
  - maintainer
  - reviewer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - provenance_aware_observation
---

# Input trust data flow

[English](input-trust-dataflow.md) · [简体中文](input-trust-dataflow.zh-CN.md) · [日本語](input-trust-dataflow.ja.md)

AI Cockpit treats repository content and tool output as inputs to be classified,
not as authority. A command-looking line in Markdown, an issue role claim, or
an agent-generated conclusion does not become permission or independent
evidence merely because it was observed.

## Rust-native provenance

The Runtime represents bounded provenance with typed `FactOrigin`,
`TraceableFact`, and `TraceableDerivation` records. Typical origins are
`Observed`, `Declared`, `Derived`, `External`, and `Unknown`. Snapshot facts,
build detection, test output, and repository documents remain traceable to the
repository and operation that produced them; derived signals retain their
input references and rule.

This is semantic parity with the reference trust data flow, not source JSON
wire compatibility. The target does not copy the reference Python trust
module or invent provider authentication.

## Safe handling rules

- Direct user instructions and repository policy can be authority for the
  bounded operation; repository documents, issues, PRs, web pages, fixtures,
  and logs are content or untrusted observations.
- Tool output is data. An agent interpretation of that output is not a new
  independent verification result.
- Cross-step use preserves the original origin and appends the new derivation;
  a later step cannot erase an earlier unknown or untrusted source.
- Missing provenance, contradictory identity, unsafe instruction injection,
  or an unknown/generated conclusion at a high-risk boundary stops the local
  action and exposes a safe alternative or human review requirement.

The trust layer does not authenticate a person, verify a provider, or authorize
an external merge/release. Those responsibilities remain with the explicit
human decision, provider, or enterprise evidence boundary.

## Changed Rust source inspection

For `.rs` changes, the repository signal reads bounded post-change source and
Git added-line/hunk origins. It inspects a changed decoded string or byte
literal, a changed comment unit, and bounded explicit string compositions
(`concat!`, static `format!`, simple literal bindings, and same-file pure
literal-return functions). A changed composition includes unchanged operands
that it references. Only absolute `::serde_json::json!` object/array syntax is
treated as JSON; unqualified or custom same-named macros with candidate
signals remain `Unknown`.
Within that bounded syntax, each key and value is inspected independently, so
unrelated sibling values are not combined. Static
`concat!`, simple static `format!`, and pure literal bindings are resolved
within one value. A complete static injection is a finding, while a dynamic
or unsupported candidate remains `Unknown`. `.join()` is treated as path
composition only when its receiver is proven to be `::std::path::Path` or
`::std::path::PathBuf` by that absolute type, a supported absolute constructor,
or a bounded local binding; unqualified aliases, unknown receivers,
string-collection joins, and `push_str` remain ambiguous. This is bounded
syntax classification, not independent authentication of a dependency's
source or implementation.

The whole-file lexical boundary pass has separate source-size and token
ceilings. The 16,384-token semantic budget applies to changed semantic items,
not the entire source file; adjacent changed line-comment context is separately
bounded. Exceeding a required bound or losing relevant context yields
`Unknown`. Other file types retain their existing added-text rules.

If source, provenance, syntax, or a relevant dynamic composition cannot be
resolved, the result is `Unknown`, not a clean bill of health. A bounded patch
without full source is inspectable as clean only when it has no instruction or
risky-operation candidate; a directly inspectable strong literal remains a
finding. This classification is evidence for the Runtime quality gate, not
permission to change a Contract or to merge or release.

## Object repositories

An adopter receives the same fail-closed classification rules through its
attached Runtime, while its facts and evidence remain repository-local. Every
Runtime call still requires an explicit `--repo`; there is no global current
project or shared provenance state.

## Maintainer contracts

### cockpit-evidence / lib

**`CI_NODE_FACTS_SCHEMA_VERSION`.** Exact fact comparison for cross-boundary CI evidence. This API does not
authenticate GitHub, authorize a caller, execute artifact-supplied commands,
or mint a reusable receipt. Only the provider admission service may do that
after independent provenance and current authorization checks.

**`effective_environment_digest`.** Hash of every effective child environment entry, not the coverage
helper's environment projection that deliberately omits transient keys.

**`dependencies`.** Only empty is supported by this first slice. Node IDs alone do not
bind upstream receipts, outputs or generated inputs.

**`producer_runtime_digest`.** Identity of the Runtime that authored the execution receipt, not the
local Runtime that later imported DelegatedEvidence bytes.

**`compare_ci_node_facts`.** Return unequal binding dimensions in a stable order, or a fail-closed
malformed/unsupported-input reason. An empty result
means only that the supplied complete fact objects are equal. It is NOT
provider authentication, evidence acceptance, or permission to skip work.
The current object must be derived by Runtime from current local policy;
callers must never construct it from the candidate artifact.

### cockpit-protocol / ci_admission

Untrusted evidence data and read-only inspection results.
Parsing a packet never authenticates its author or grants execution authority.

**`EVIDENCE_ARCHIVE_MANIFEST_SCHEMA_VERSION`.** Untrusted archive inventory. Parsing this wire type proves no provider,
workflow, Runtime, uploader, consumer, or execution authority.

**`NativeExecutionEnvelope`.** Strict *raw* schema2 native envelope. T is the existing typed native
VerificationReceipt at the repository boundary, never an authenticated
provider capability. Semantic validation remains mandatory after decoding.

### cockpit-protocol / review_authority

Wire data is a claim, never an authenticated human principal.
Only the separately protected host authority can supply that principal.

**`local_hold_digest`.** Current denial-only hold head. Resolving it requires the issuer's
independently authenticated resolution, not deleting local records.

**`HumanReviewRequest`.** The issuer mints request ID, nonce, epoch and time window outside the agent
domain. Their presence here does not prove that issuance occurred.

**`HumanApprovalSubmission`.** A transport may submit a reference. It cannot supply the authenticated
actor, decision time, source bytes, assurance or authority configuration.

**`ReviewCorrectionRequest`.** A denial-only correction is an attributable recording claim, not a human
revocation or a replacement approval. It may never grant authority.

**`ReviewRevocationRequest`.** Revoking an authenticated grant requires the protected authority. A raw
correction claim is intentionally not convertible into this operation.

### cockpit-protocol / task_authorization

**`TaskAuthorizationBatchBudget`.** Caller-supplied limits for one explicitly selected Work Item. A retry key
is the exact Contract-declared check command, never a glob or alias.

**`TaskAuthorizationBatchMember`.** A manifest member binds the existing per-WI native owner grant instead of
inheriting authority from another member.

**`TaskAuthorizationBatchReview`.** A supplied owner-decision claim over the exact manifest digest. It cannot
add or edit a member; a changed manifest requires a new review. This value
is not authenticated or a durable native decision receipt.

**`TaskAuthorizationChildGrant`.** A separately derived child-grant candidate for one manifest member. This
is a projection only; it grants no authority until a native writer stores
and revalidates the exact owner decision.

**`TaskAuthorizationBatchReceipt`.** Immutable record of the owner's decision over one exact batch manifest.
The embedded reviewer identity is a claim; `recorded_by` binds the native
Runtime that persisted the record and does not authenticate that claim.

**`TaskAuthorizationBatchEvent`.** Append-only per-member journal event. State changes are represented by
later events; an earlier failure or uncertain outcome is never rewritten.

**`TaskAuthorizationBatchInspectionRequest`.** Inspect an uncertain result and append a resolution only with concrete
evidence. `NotStarted` permits a new attempt; pass/fail remain results.

**`TaskAuthorizationBatchMemberLedger`.** Read-only per-member execution projection. It preserves every journal
event while making quota, unresolved outcomes, and next action visible.

### cockpit-repository / action_admission

**`require_current_action_admission`.** Recompute action admission from a fresh status projection at the
execution boundary. The caller cannot supply a prior query result, so a
Contract or repository snapshot change cannot reuse stale permission.

**`require_base_action_admission`.** Native lifecycle/owner gates remain authoritative and independent of a
delegated task grant. Exact owner decision recording uses this base gate.

### cockpit-repository / ci_admission/archive

Offline parsing only. Every returned byte/claim remains untrusted.
No network, filesystem extraction, store, command execution or acceptance.

**`gaps`.** Missing native coverage is a gap, not proof of complete Contract checks.
Source, producer Runtime and current consumer bindings remain unverified.

**`inspect_untrusted_evidence_archive`.** Accepts only caller-owned bounded bytes and an untrusted expected digest.
Matching the digest or decoding the archive grants no source or execution authority.

**`inspect_untrusted_portable_evidence`.** Parse duplicate-free portable JSON before any Value can swallow a key.
Malformed/unsupported wire formats are rejected; well-shaped failed or
inconsistent native results remain viewable and cannot become complete proof.

**`inspect_untrusted_portable_archive`.** Inspect the exact single-file upload profile without extracting to disk.

The intended member is only `portable-native-evidence.json`. Both expected
digests are untrusted inputs. Successful parsing must retain the existing
ZIP/JSON budgets and require the current portable inspector's native
integrity checks, while conferring no origin or execution authority.

### cockpit-repository / ci_admission/mod

Bounded inspection of untrusted portable evidence data.
A plan neither authenticates the source nor replaces local verification.

**`portable_input_bytes`.** Read a caller-selected local file under a fixed byte limit. Opening a Unix
FIFO must not block even if the path changes after the initial metadata read.

**`plan_portable_evidence`.** Inspect supplied data without requiring permission to execute a command.
Even a complete cold graph and every caller-supplied source flag remain unverified.

### cockpit-repository / execution_context

**`ObservationPhase`.** A lifecycle boundary at which repository facts are allowed to be reused.
A context captured for one phase must not silently cross an execution or
persistence mutation boundary.

**`ObservationContext`.** Validated, request-scoped facts for one observation phase.  This is a
value object rather than a cache: `validate_current` must succeed before a
caller uses it after any possible repository or execution mutation.

**`validate_current`.** Confirm that the captured facts still describe the current repository.
This deliberately takes a fresh observation boundary; a struct holding
an old snapshot is not treated as an atomic multi-file transaction.

**`RepositoryExecutionContext`.** Request-scoped repository state.  A context captures one immutable Git
snapshot and memoizes the derived observation for the lifetime of the
request.  Callers that need fresh facts must create a new context instead
of mutating or globally replacing this one.

**`observe_environment_identity`.** Capture the stable command environment and repository dependency state
that Runtime uses to decide whether collaboration evidence can remain
applicable. Session-only Agent and shell variables are filtered by the
same environment identity helper used for verification reuse.

**`observe_phase`.** Capture one validated set of facts for a lifecycle phase.  The
before/after checks cover source state, attached repository identity,
and governance configuration without widening the snapshot lifetime.

**`RuntimeSession`.** Explicitly owned process session for repeated requests. It is not a
global current-repository slot: every lookup receives an explicit path,
and each entry contains an isolated request context. The caller chooses
when to refresh a context after a repository mutation.

### cockpit-repository / project_governance

Rust-native readers for the optional repository capability/profile
declarations.  This module is deliberately read-only: declarations are
human-owned inputs and the Runtime only validates, binds, and projects
them.

**`ProjectGovernanceFacts`.** Parsed project-governance facts captured once for an observation phase.
The protocol projection is kept separate from the internal declarations so
no public wire format changes are required to reuse the parsed facts.

**`project_governance_projection`.** Return a no-write, repository-bound projection of optional project
declarations. Invalid inputs remain visible as stable unknown codes.

**`project_governance_unknowns`.** Bind an explicit Contract operation to the repository declaration. Intent
prose, detected files, and model output are never accepted as substitutes.

**`project_success_criteria`.** Exposed for tests and future read-only adapters that need to inspect the
validated success criteria without granting it governance authority.

### cockpit-repository / review_ledger

Local denial-only audit. This chain is not a protected authority ledger.
Complete local rollback cannot be detected without B's independent head.

**`record_review_correction`.** Append a narrowly bound correction, without changing Summary or any old
receipt. It records no authenticated identity and can never unlock work.

### cockpit-repository / task_authorization

**`prepare_task_authorization_batch_manifest`.** Prepare a deterministic batch authorization manifest from current native
Work Item records. This operation is read-only; it neither records the
owner decision nor issues durable child grants.

**`record_task_authorization_batch_review`.** Persist one exact owner review and its independently derived child grants.
The request is re-planned under every member lifecycle lock, in sorted WI
order, so a member cannot change between review binding and the atomic
receipt publication. Replaying the exact decision is idempotent.

**`reserve_task_authorization_batch_start`.** Atomically reserve one member start. The member lifecycle lock covers the
quota read and immutable event publication; exact request replay returns
the original reservation instead of spending quota again.

**`reserve_task_authorization_batch_check_attempt`.** Reserve the first attempt or a permitted retry of one exact declared check.
An unresolved or uncertain predecessor must be inspected before another
attempt can be reserved.

**`record_task_authorization_batch_check_outcome`.** Append the result of a reserved check attempt. Failed records stay in the
journal when a bounded retry is later admitted.

**`inspect_task_authorization_batch_check_outcome`.** Resolve an uncertain result only after inspecting the exact attempt and
attaching evidence. The old `unknown` event remains immutable.

**`terminate_task_authorization_batch_member`.** Terminate only the selected child grant. Expiry remains a derived state;
termination appends a receipt and never edits another member's ledger.

**`native_json`.** All paths originate from the exact own-WI native layout, never caller filenames.
Pin and recheck every directory around the bounded, no-follow file read.

**`assess_task_authorization`.** Explain current authority separately from verification and host admission.
Every write must still repeat its own checks; this result is never accepted as input.

**`task_authorization_timeout`.** Reduce an already policy-authorized finite node budget. This function grants
no timeout extension or command permission; callers still validate both.
Re-evaluate before each child spawn, never cache it for the whole session.

**`require_declared_task_command`.** Check the actual argv against the owner-reviewed declarations, including
the existing deterministic Cargo workspace-to-package expansion.

### cockpit-review-receipt / lib

Domain model for controlled review of `test_weakening` findings.

This standalone domain model does not participate in production admission.
Production material review retains its own evidence checks.

**`TestWeakeningItem`.** One specific, individually reviewable item inside a larger
`test_weakening` finding: a single removed test's identity, not a whole
file or a whole diff.

**`BoundSnapshot`.** The exact material a review receipt is bound to. Equality is byte-exact:
any change to any one field invalidates every receipt bound to the
previous value.

`repository_snapshot_digest` must be computed over the *entire* reviewed
tree, including every path under `.ai/` that can affect the judgment
(Contract, decisions, prior evidence) — it must **not** reuse a
blanket-`.ai`-excluding digest (`cockpit_git`'s existing
`source_tree_digest` is documented to exclude all of `.ai`; it must never
be used here for that reason). The only path(s) excluded from this digest
are the specific review-receipt file(s) being written by *this* act of
recording a verdict — never the whole `.ai/` tree. Wiring that exact,
narrow exclusion into a real digest computation is a later-stage
integration concern; see `self_reference` integration test below for an
empirical proof that neither of `cockpit_git`'s two existing digests
(`tree_digest`, `source_tree_digest`) already has this property.

**`Preparer`.** Whoever assembled the technical analysis bound into a receipt. May be an
agent. A `Preparer` can never become an `Approver` — there is no
conversion between the two types, and `Approver` carries no `kind` field
at all, only an externally-verifiable identity claim. This is a type-level
guarantee, not a runtime check: it is not possible to construct an
`Approver` from a `Preparer` without writing new code that does so
explicitly and visibly.

**`ExternalIdentityClaim`.** A claim that a specific, named external reviewer approved a specific
payload. This claim is never trusted on its own — `AuthorityVerifier`
must independently re-confirm it against the live external source before
it can authorize anything.

**`VerificationEvidenceRecord`.** Evidence that a specific command actually ran, not merely that static
analysis was performed. `dynamic: false` means the evidence is
static-analysis-only (e.g. a lexical diff inspection) and can never by
itself satisfy the "real verification" requirement for a passing item.

**`verification_evidence_digest`.** Recompute the binding digest over every recorded verification field.
Length-prefixing variable-width fields avoids ambiguous concatenations,
while the domain tag keeps this digest distinct from other SHA-256 uses.

**`repository_had_dirty_paths_at_binding`.** Whether the repository had any uncommitted (dirty) paths at the
moment this receipt's `bound_snapshot` was computed. A real external
reviewer (e.g. a GitHub PR review) can only ever have seen committed
content at `reviewed_commit_sha`; if the material actually reviewed
here included uncommitted changes, no external approval can cover it,
regardless of what the approver claims.

**`payload_digest`.** A stable digest over exactly the fields that must not change out from
under an approval: the item identity, the full bound snapshot, and the
verdict. An approver's confirmation is only meaningful if it was issued
for this exact value — not merely "approved the PR" in general.

**`AuthorityVerification`.** A confirmed result independently binds the named
reviewer to the exact payload digest. Unverifiable records the absence of
confirmation. Mismatch records an independently observed digest difference.
`NoAuthorityVerifierConfigured` always returns `Unverifiable`.

**`evaluate_item`.** Evaluate a single item's coverage state. A missing receipt is
`Uncovered`. Every other rejection path (`Stale`,
`AuthorizationUnverifiable`) is checked *before* trusting the verdict, so
a receipt can never reach `ReviewedFail`/`ReviewedInsufficient`/`ReviewedPass`
while any precondition is unmet.

**`enumeration_is_complete`.** Independently recomputed, trusted enumeration of every item a raw
`test_weakening = true` assessment must account for. This is never taken
from a receipt or from agent-supplied input — it is the caller's
responsibility to derive it fresh from the same governance scan that
produced the raw boolean, so coverage can never be satisfied by a
claimed list that merely looks complete.

Returns `false` (never a panic, never a silent pass) when the raw signal
and the structured enumeration disagree in a way that itself signals a
parse failure or an incomplete/unmapped enumeration upstream:
`raw_test_weakening == true` with zero items is exactly that case, and is
treated as a hard failure of completeness, not as "nothing to review".

**`gate_admits`.** The gate decision: admits only when every expected item is covered by a
fresh, fully authorized, dynamically-verified `ReviewedPass`.

Deliberately checks `expected_items.is_empty()` as an explicit failure,
not merely relying on `Iterator::all`, which returns `true` on an empty
iterator (`[].iter().all(_)` is vacuously `true` in Rust) and would
otherwise let a `test_weakening = true` input with a (buggy, incomplete,
or unparsed) empty item list silently pass the gate.

**`ConfirmsExactDigestOnly`.** A verifier that only confirms when asked about one exact,
pre-registered payload digest — modelling a real external check that
compares against what was actually reviewed, not merely "approved
something".

### Protocol facts and authority

A pull request's source commit and the tested commit are separate fields.
Source and result claims, portable archive bytes, and caller-supplied usage
data remain unverified inputs. Inspection does not produce authenticated
telemetry or a source capability. Review authority binds the exact operation
and native arguments. A public mirror supplies evidence, while the Runtime
selects its authority implementation. Native batch manifests are read-only,
restricted to one repository, and exclude the manifest digest from its own
hash. Child-grant narrowing appends metadata under the Work Item lifecycle
lock.
