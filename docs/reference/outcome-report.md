---
author: Ray
title: "Human-facing Outcome"
description: "The human handoff emitted from a Work Item Outcome."
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - human_outcome_handoff
---

# Human-facing Outcome

`ai-cockpit work-item outcome --repo <repository> --id <work-item>` emits a
reader-first human summary by default. Use `--view full` to open the complete
audit-oriented handoff, or use `--json` when a machine needs the stable
`OutcomeV2` object. The summary and full view are projections only; neither
changes the stored Outcome or its governance meaning.

The human summary and full text start with `Outcome:`, a status marker, a localized headline, and the Work Item ID. This text format does not apply to JSON. For example, a green verified result starts with
`Outcome: 🟢 Declared verification passed — WI-990003-example` rather than a generic success claim. The handoff is returned directly
by CLI stdout and MCP `content[0].text`, so an Agent or UI must not hide it in a
collapsed log. `work_item_status` is the separate read-only status projection.
Its lifecycle phase is `archived` after archive and becomes `closed` only when
the repository-bound, confirmed close decision is valid; an invalid or missing
decision never promotes an archive to `closed`.

Top-level `finish`, `archive`, and `close` keep their existing lifecycle JSON
on stdout and render this same validated report on stderr by default. Their
explicit `--json` mode suppresses the stderr report for machine-only callers.
If `finish` is blocked, it renders the persisted red or yellow Outcome before
returning the original nonzero error. This extra handoff never weakens a gate.
The CLI cannot force a host application to open or expand a conversation UI;
hosts must surface the returned body or stderr, and a person can replay the durable handoff with
`ai-cockpit work-item outcome --repo <repository> --id <work-item>`.

## Display lifecycle times in a chosen time zone

For a read-only Outcome, add `--display-timezone Asia/Tokyo` to the CLI command
above, or pass `displayTimezone: "Asia/Tokyo"` to MCP `work_item_outcome`.
The IANA time zone affects the human handoff only. Recorded UTC facts stay
unchanged, and missing transitions or unconfirmed elapsed times stay unknown.

With CLI `--json` and a time zone, read `humanHandoff` and `displayTimezone`
alongside the Outcome fields. In MCP `structuredContent`, read
`humanHandoff` for the display and `outcome` for the facts. Omit the time
zone for immutable archive delivery with `--delivery` or `delivery: true`.

## Archive delivery boundary

`archive` and supported historical-archive paths always prepare the complete
human Outcome. Normal output writes that body to stderr and returns the same
body in the versioned `outcomeDelivery` object on stdout. `--json` keeps stdout
as valid JSON and suppresses the separate stderr handoff; it does not remove the
body, its digest, or its ordered segments from `outcomeDelivery`. The MCP
`work_item_outcome` tool accepts `delivery: true` for the same full view and
returns the body in both `humanHandoff` and `content[0].text`.

Preparation, tool return, host acceptance, and host display are separate facts.
The Runtime can prove preparation and the tool can prove return to its consumer;
the current CLI/MCP boundary has no general Codex or Claude display-confirmation
API, so host confirmation is `unknown` unless a host explicitly supplies it.
Adapters must send each segment as its own assistant message, preserve the
delivery id and body digest, and resume or retry that same payload after an
interruption. A retry never re-runs verification or archive. Without host
idempotency, a resumed delivery reports duplicate-message risk rather than
claiming strict exactly-once delivery or that a person read or approved it.
CLI and MCP return the complete handoff by default. Without a configured host
adapter they report `hostDeliveryMode: "full_handoff_only"`, and host acceptance
and display remain unknown. An executable configured via
`AI_COCKPIT_OUTCOME_HOST_PROGRAM` can dispatch through the same application
service (`external_command`) only when the verified archive origin and exact
delivery progress permit it. A historical archive with unverified delivery
origin stays local when no bound dispatch record exists. An adapter must return
a receipt for each message it accepts; configuration alone proves neither
acceptance nor display. This project includes no built-in Codex or Claude
send API. Resume never accepts a bare numeric offset: it requires a
contiguous progress record containing accepted receipts bound to the same
delivery, Work Item, archive, language, and segment digests. An unknown receipt
cannot advance that boundary.

For adapters that need an explicit conversation handoff, the structured archive
result also exposes `assistantMessageEvents`. Each event has
`event: "assistant_message"` and carries one verbatim `segment`; the list is
ordered and has the same count, identities, and body digests as
`outcomeDelivery.segments`. A conversation layer may emit each segment as its
own assistant message without re-reading the repository or summarizing the
body. The events prove only the prepared handoff payload; they do not upgrade
`full_handoff_only` or `unknown` into host display confirmation.

### Replying in the current conversation

A newly completed CLI archive with a validated frozen Outcome can also return
`conversationHandoff.action: present_outcome_summary_now`. Use its inline
summary and the frozen facts it points to in the same response. If the supplied
summary is absent, use at most one suggested read; an unbound result describes
current status only, not the original archive. Reply in the language the user
requested, or in the current conversation's language if they did not specify
one. Preserve the native signal and evidence references. When `probeReply` is
present, report the recorded observed, updated, and remaining counts. Name
the recorded updates and remaining items with their evidence references; an
empty remaining list is not proof that no issue remains. This is guidance for
the Agent's reply, not a report that the Runtime sent or displayed it.

## Successor delivery continuity

An active successor handoff may add a separately versioned, read-only continuity
projection when the Runtime verifies the predecessor/successor recovery chain
and predecessor archive. It identifies the preserved local archive, whether
external validation is still pending, the active successor lifecycle, and a
next action only when Runtime currently admits it. Invalid or missing lineage
is shown as unknown, never as delivered or complete. This projection does not
rewrite the predecessor Contract, Summary, Outcome, Events, reports, or archive
manifest; `OutcomeDelivery.deliveryState` remains a handoff transport state.

The default summary has four sections:

1. Result: current verification, lifecycle, human decision, and governance signal
2. Key changes: evidence-backed delivered changes
3. Remaining uncertainty: blockers, risks, limitations, unknowns, and missing benefit declarations
4. Human next step: the decision needed and why, or an explicit statement that no new decision is required

When a release Work Item supplies an explicit, evidence-bound `release`
projection, both views include its version, release link, install acceptance,
upgrade acceptance, cleanup status, and evidence references. Ordinary Work
Items do not receive a release section, and a release-shaped Summary without a
bound evidence reference remains unknown rather than becoming a publication
claim.

The full view retains the audit-oriented order:

1. Task Result plus separate Verification, Lifecycle, Human decision, and Governance signal status
2. What was completed
3. Problems found
4. Stops triggered
5. Problems resolved
6. Risks avoided
7. Remaining risks
8. Unknowns
9. Human decisions
10. Verification and evidence
11. Impact
12. Next action

Empty sections are omitted from the summary when they do not carry a decision-relevant
fact. Blockers, pending human decisions, invalid or expired evidence, historical
classification, and unknowns are never omitted for length. Other lists are not
silently truncated; use the full view when a complete list is needed. Summary
claims remain evidence-bound data and raw evidence text is never interpreted as an
instruction or authorization source.

## Release note: reader-first Outcome summary

The current presentation release changes the default human `work-item outcome`
view from the complete audit report to the four-part summary above. This reduces
empty-column reading for ordinary tasks while keeping verification, lifecycle,
decision, blockers, uncertainty, and evidence references visible. The complete
report remains available with `--view full`, and the MCP `work_item_outcome` tool
accepts `view: "summary"` (default) or `view: "full"`. Existing machine-readable
JSON fields, validation rules, exit codes, authorization semantics, and persisted
evidence remain compatible; optional reason/finalization fields are additive.
Top-level `finish`, `archive`, and `close` continue to render the
complete handoff on stderr for lifecycle error and audit context; `--json` still
suppresses that separate human channel, while archive JSON retains the complete
`outcomeDelivery` body for adapters.

Status markers are decision signals, not release authorization:

- `🟢` verified evidence is present; review evidence before proceeding.
- `🟡` the result is partial, not ready, or unknown; repair or investigate.
- `🔴` a required control failed; inspect the displayed reason projection and stop until the actual gap is resolved.

Empty data is not treated as a positive fact. Risk findings are rendered as
`Not recorded` or `Not assessed` when the evidence cannot support a stronger
statement; only an explicit evidence-backed claim may say that no risk was
found within a named check scope. Other empty sections use `Not recorded`.
The report never fills a governance decision from inference. A green result
does not authorize merge, release, publication, or a security claim.

A red marker is not itself an evidence diagnosis. The Runtime derives stable
reason keys from the existing failed gate, unknowns, governance-control
findings, scope/authorization rules, and evidence state. It distinguishes
verification failure, invalid/expired evidence, missing acceptance evidence,
intent misalignment, scope or authorization gaps, and unknown causes. Summary
and full views share this projection, and the CLI/MCP human handoff preserves
the same semantics across `en`, `zh`, and `ja`.

The status lines deliberately keep four dimensions separate:

- Verification describes the `OutcomeState`, for example `Declared verification passed`.
- Lifecycle describes the current active, checkpointed, finish-ready, archived, or closed projection.
- Human decision says `Not recorded`, `Recorded: <decision>`, or `Unknown`; it is not inferred from verification.
- Governance signal is a green/yellow/red signal and explicitly says it is not a human approval.

A valid structured human decision also shows its actor, authority source,
evidence and policy references, and assurance level. The assurance level is
`Unknown`/`未知`/`不明` when the record contains no such fact; the renderer never
upgrades the authority source or evidence into a higher assurance level.

Test-weakening output is scope-limited. A message that a weakening rule was not
triggered is rendered as a result for the referenced check scope and explicitly
does not prove that tests were not weakened.

The green marker is emitted only after the Runtime validates a complete, fresh,
identity-bound `evidenceSchemaVersion=2` verification receipt for the current
Work Item and repository. Missing or stale evidence is yellow. Tampered,
malformed, identity-mismatched, or digest-inconsistent evidence is red. The
same fail-closed validation is enforced by `finish`, `archive`, and `close`; an
evidence path existing is never sufficient. Legacy evidence is not rewritten as
green and must be regenerated by a fresh verification. The current CLI binds
`runtimeVersion` and `runtimeDigest` to the executable performing
`verify`/`finish`/`archive`/`close`; a well-formed receipt from another Runtime
is therefore rejected. The v2 envelope and captured receipt reject unknown
fields and require nested Work Item, repository, and Runtime identity. A
digest-only retention record has no captured receipt to validate. A readable
pre-v2 record (identified by the absence of `evidenceSchemaVersion`) is
projected as yellow `legacy_evidence_historical`: it is historical input, not
a current failure or a fresh green result. A v2 record with missing identity
remains red.

Archived v2 evidence produced by an older Runtime is projected with a yellow
historical marker and `historical_evidence_not_revalidated`. The handoff must
not add `verification_or_human_input` or a missing-evidence recovery gate: the
bytes are valid historical context, not a current verification failure. A new
verification is required only when a current result is needed.
The machine projection uses `historicalStatus: "runtime_historical"`; this status
must also suppress human-facing missing-evidence and recovery wording.

The v2 envelope `createdAt` and retention `createdAt` must be RFC3339 timestamps.
Optional retention `expiresAt` accepts RFC3339 or the retained epoch-seconds
compatibility form. A malformed or semantically invalid
timestamp is evidence corruption: Outcome is red and `finish`, `archive`, and
`close` stop. This check protects both current evidence and retention metadata;
it does not rewrite historical bytes.

Acceptance criteria, intent, and scope are governance source text authored by
the Work Item owner. The report preserves them under “Acceptance criteria
(contract language)” and never silently translates or changes Contract bytes.
Runtime-generated headings, summaries, statuses, unknown codes, and recovery
hints are localized to the conversation language.

When a predecessor has an explicit `supersede` recovery decision, Outcome
includes `historicalStatus: "superseded"` and uses a yellow historical marker.
This means the original evidence is preserved and is not being revalidated as
the current result; it is not a red failure and not a green authorization.

For an ordinary archived Work Item with a bound resource context, finalization
is projected from the Runtime's receipt validator and resource observations.
Missing receipts, corrupt records, identity mismatches, pending cleanup,
retained resources, and verified deletion have distinct states and actions.
Missing or invalid facts instruct the Agent to inspect or re-observe and never
to repeat deletion; a retained disposition never becomes a delete suggestion;
verified deletion only leaves the Runtime's close decision. Human wording is
not an authorization source. An archived Work Item remains non-terminal until
the Runtime accepts finalization and its explicit close decision.

Outcome assembly captures the repository snapshot and relevant lifecycle,
decision, evidence, and finalization records in one request-scoped observation
boundary. A deterministic change during assembly causes at most one retry;
continued change is returned as explicit unknown/failure. The pure renderer
performs no I/O and never extends the captured context across execution or
persistence stages.

`ai-cockpit diagnose` reports Runtime-internal primary-path phases for identity,
Git/snapshot, read/hash, parse, governance, and projection/serialization. It
also reports actual scoped read/hash bytes and Git calls. Unsupported child
process counts are marked unavailable rather than zero, and benchmark-tool
overhead is kept separate from these Runtime measurements.

The CLI adapter must pass the active conversation language with
`--language en|zh|ja`; direct CLI calls fall back to `AI_COCKPIT_LANGUAGE`, then
the process locale. Agent conversations must not derive this from the Contract
source language or guess from a host locale. JSON field names and enum values
remain stable across languages.

## MCP human handoff

When an Agent needs to show a result to a person, it must call the
repository-bound `work_item_outcome` tool with an explicit `workItemId`. Its
text content is the same localized handoff rendered by the CLI, not a raw JSON
dump. `structuredContent.outcome` remains the stable OutcomeV2 object;
`humanHandoff` is only a presentation projection and cannot authorize a merge,
release, or decision. `work_item_get` remains a machine record lookup. The
adapter must set `language` to the active conversation's `en`, `zh`, or `ja`;
Runtime-generated labels follow that choice. A missing language is only a
direct-call fallback, not evidence of the conversation language. Contract
source text remains unchanged. For an archived WI, pass
`delivery: true`; this is the full, independent delivery payload and must not be
replaced by a later Agent summary.

## Task Outcome report and events

Newly generated OutcomeV2 records also contain a strict `taskOutcomeReport`.
Its sections are evidence-bound and may be empty; an empty section is not a
success claim. Claims without a repository-local evidence reference must carry
`inference: true`. The report includes `failedGate` and `recoveryCondition`
when a required control is yellow or red.

When `finish` is blocked, the active Work Item keeps its checkpointed
lifecycle state and receives an active `state: "blocked"` Outcome projection.
That projection is repository- and Work Item-bound, has `decisionState: "red"`,
and names the failed gate and deterministic recovery condition. A later valid
retry appends a completion event; it does not rewrite the earlier blocked event.
Malformed, foreign, symlinked, or unknown event records fail closed.

When a retry follows a failed `finish` projection, Runtime restores the active
Summary to `checkpointed` through the identity-bound recovery receipt. It does
not make the blocked Outcome green; `verify` and `finish` must produce a fresh
current Outcome before archive or close.

An interrupted ordinary finish publication is separate from a failed finish
projection. Use the current native status: while publication is pending, resume
the exact finish only if it is still admitted; otherwise preserve the evidence
and stop. If the Runtime durably reports `ordinary_finish_invalidated`, preserve
the original Work Item and its evidence, then start a normal Work Item with a
fresh ID. Do not retry the old ID, carry over its authority, or treat an unknown
external result as safe to repeat. Unconfirmed publication is not completion.

`finish` writes `<id>.events.jsonl` beside the active outcome. The stream is
append-only and rejects malformed, foreign, secret-like, or relationship-invalid
events. When a Work Item is archived, generated report references and
`changedPaths` are projected from `.ai/work-items/active/` to the corresponding
`.ai/work-items/archive/` paths before the archive manifest is bound; the
resulting `eventsDigest` and report digests cover those archived bytes.
`close` validates the projected stream and records `finalReport` plus
`finalReportDigest` in the close receipt. Existing historical archive bytes are
never rewritten or backfilled; only a newly created archive receives this
active-to-archive projection.

### Projection versions and frozen history

The Contract, finish Summary, verification receipt, and frozen usage snapshot
are the facts used to rebuild a Task Outcome. The v1 JSON report is compared
strictly as canonical bytes; Markdown is a human-readable projection, not a
second source of facts. Before report files are written, Runtime records a
typed projection policy in the Summary. It binds the repository, Work Item,
Contract, source snapshot, producer Runtime identity, JSON format/schema, and
Markdown renderer/version. Finish stores a separate binding to that policy and
the exact JSON and Markdown digests; the completion event repeats the binding.
The report never contains its own binding.

New writers use the supported current renderer automatically. Callers do not
choose a renderer or supply digests. On replay, Runtime selects one renderer
from the validated predecessor policy. A missing, changed, downgraded, or
unknown current policy is rejected with the affected material and version,
expected/actual SHA-256 values, and a safe JSON pointer or Markdown line when
available. The next step is to preserve the original bytes and use a Runtime
with an explicit compatible adapter.

A report with no projection policy is readable only through the bounded
historical route: its original Git revision or the existing explicit
historical-evidence receipt must bind the raw report bytes. Runtime preserves
those bytes and does not render them again or add a policy retroactively. This
compatibility route relies on the repository's existing Git/receipt roots; it
does not claim independent author authentication after wholesale history
rewriting or authenticate an old Runtime binary from its label.

Compatibility is directional: a newer Runtime reads only the explicitly
supported older formats. An older Runtime may reject a newer event stream or
archive when it encounters an unknown field such as `projectionBinding`. Do
not remove fields or lower version markers to make newer evidence appear
compatible; that changes the evidence rather than migrating it. Preserve the
original bytes, report the unsupported format and reason, and use a Runtime
that supports it. Replacing a shared Runtime requires separate authorization.

Same-source verification refreshes keep finish report bytes unchanged. A
source-changing retry uses the native retry/re-finish lifecycle and retains
the predecessor evidence. Archive keeps the frozen JSON and Markdown; close
records a separate `finalReport` cutoff and digest without replacing finish
artifacts. If token usage cannot be established, it remains explicitly
unknown. This keeps normal evolution automatic and gives people a concrete
recovery step only when compatibility is genuinely unsupported.

## Adapter delivery contract

CLI and MCP project one prepared Outcome into independent assistant messages.
Each event uses the validated segment's original body, identity, order and
digest. This projection establishes no host receipt or human decision.

The application service selects the host and owns the durable dispatch state.
The default route returns the complete local handoff and leaves host acceptance
and display unknown. A configured adapter receives one JSON message request
on standard input and returns one `OutcomeMessageReceipt` on standard output.
A capability declaration or an executable alone supplies no receipt.

Before sending a segment, the application records its exact pending identity
in the repository's Git-common delivery journal. The accepted prefix must be
contiguous and identity-bound. A numeric offset or caller-supplied progress
cannot override that journal or authorize a send. The complete accepted chain
is retained so an exact repeat does not send any segment again.

If acceptance is unknown, use the full local handoff without resending or
rearchiving. Exact positive, read-only host evidence can confirm a pending
segment; only a known-new managed archive and its provably unattempted segments
can start external dispatch. Historical archives without reliable origin stay
local. Delivery state does not change lifecycle or authorization state.

Installed adapters share the canonical provider-neutral setup procedure.
Adapter health is derived from current repository files and ownership facts.
Cached manifest state does not substitute for that evaluation.

## Maintainer contracts

[Open the maintainer appendix](outcome-report-maintainer.md#maintainer-contracts).

### cockpit-mcp / lib

[Read the maintainer contract](outcome-report-maintainer.md#cockpit-mcp--lib).

### cockpit-repository / outcome_render

[Read the maintainer contract](outcome-report-maintainer.md#cockpit-repository--outcome_render).
