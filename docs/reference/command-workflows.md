# Command workflows

[Command reference](commands.md)

## Pre-verification projection and failure recovery

When a repository declares the tri-language reference-parity convention,
create the new Work Item's three regular, non-symlink pages under
`docs/work-items/` and exactly one row in each `docs/reference/reference-parity*`
ledger before `preflight` and before `checkpoint`. Each prearchive page must
declare `status: in_progress`, the matching `workItemId`, and
`lastVerifiedBy`; terminal fields belong only to post-close promotion. Runtime
checks this condition at `preflight`, immediately before a project verification
process, and before writing a close decision. A missing or malformed page or
row reports its exact path and reason and starts no expensive project process;
repositories without this convention retain the generic lifecycle route.

A failure does not by itself authorize a successor. Preserve the attempt and
repair the current Work Item when the same root cause remains inside its
Contract scope, authority, and base: amend/revalidate the Contract, then use a
bound `retry`. Create a successor only for a genuinely different scope,
authority, or base, an independent change, an unsafe in-scope repair,
immutable failed delivery, or explicit human direction. If classification is
uncertain, stop for human direction; do not open a new Work Item merely to
avoid the current lifecycle cost. A successor must be created through
`work-item recover` with predecessor bindings, never through a bare `start`.

## Post-close documentation promotion

After structured `close`, run:

```text
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> <id> --promote
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> --check-all
```

The first command validates the exact regular archive Contract and raw digest,
passing verification receipt, unique linear finalization chain, sequence-2
`deleted` head, merged provider identity, and approved close bindings before it
updates controlled documentation fields. Only `status`, `lastVerifiedBy`, the
four `terminal*` frontmatter fields, and the exact tri-language parity rows are
write targets. The second command is the mandatory quality/terminal-CI form;
it never writes. Missing, foreign, ambiguous, malformed, symlinked, mismatched,
or stale input fails closed. These repository helper commands do not imply
that Runtime Core automatically edits documentation.

## Contract/Summary control validation

The repository library exposes `validate_work_item_governance_controls` for
Agent/MCP adapters that need one stable report covering scenario coverage,
acceptance evidence, intent alignment, and an optional final-dimensions
receipt. The validator is read-only. It reports `blocked` or `unknown` rather
than filling missing fields. The final receipt uses the exact twenty
reference dimensions; `fourPillarProjection` is an explicitly named optional
view and `4D` is not a protocol field.
When an adapter supplies the current Runtime context, the validator also
requires matching `runtimeVersion` and `runtimeDigest`; the standalone value
helper only guarantees non-empty/versioned digest shape.

## Runtime identity

`inspect`, `doctor`, MCP `initialize`, and verification evidence expose runtime
version, runtime digest, and protocol version. `ai-cockpit --version` is only the
short executable version string.

## Release acceptance boundary

Use the prebuilt `cockpit-release adopter-acceptance` maintainer command
on Linux and macOS. On Windows use `cockpit-release.exe adopter-acceptance`
for the `x86_64-pc-windows-msvc` target on a local drive. Native Windows
attempts use tagged directory identities in `cleanup.json`. Ctrl+C and
Ctrl+Break request interruption and run the failure and cleanup checkpoints.
Resume a failed run with a tagged Win32 receipt from its original output
directory. This version cannot resume a cleanup receipt with a numeric
device/inode identity. Keep the original receipt and output directory. If an
older version created the receipt, use that version's original Git Bash
install harness and tools. On Windows, pass `--unc-source-repo <UNC-checkout>` alongside `--source-repo <local-checkout>` for a fresh native run. Both checkouts must have the same revision and worktree contents. Acceptance runs against the local checkout and records the original share's unchanged identity and tree digest in `isolation.json#originalUncSource`. For a fresh run from one UNC checkout, pass it as `--source-repo <UNC-checkout>`. The native command stages a self-contained Git checkout on a local drive, including staged, modified and untracked regular files, and includes the private copy in normal run cleanup. Automatic staging requires an ordinary `.git` directory and rejects links and external Git object stores. UNC layouts outside these constraints are unsupported by the native command.
The harness downloads and pins a public Release binary, runs the
adopter lifecycle in isolated directories, and emits `acceptance.json` and
`SHA256SUMS`. It must not be replaced with a workspace build or local target
binary, and a failed acceptance never changes the published Release truth.

The lifecycle portion is intentionally complete: `finalize-plan` precedes
verification, and ordinary archived Work Items must pass `finalize` and
`finalize-verify` with a deleted head before structured `close`. Historical
shared-worktree or direct-merge receipts may use the documented low-assurance
retained exception after their Git facts are verified; retained never
authorizes a new Work Item close.

The Runtime rejects `finalize-plan` once the Work Item has reached
`finish_ready`; bind the resource context before verification so a late plan
cannot invalidate an already recorded verification cycle. A checkpointed item
may still bind a provisional context before verification, as an explicit
recovery/setup step. The sentinel form `pending:<stable-reference>` is provisional just like
`unknown`; it is not a provider-bound resource and must be replaced before `finish` or `archive`.

The Runtime-aware entrypoint also supports one bounded repair when a valid Work
Item was archived before its reviewed resource was bound. It appends a
digest-bound `.ai/decisions/<work-item>.resource-context.json` record after
validating the immutable Contract and archive manifest. The archive bytes are
not rewritten, replay with the same context is idempotent, and the record does
not authorize `finalize`, cleanup, or `close` by itself.

The acceptance receipt also records typed before/after manifests for every
isolated root. `HOME` and `XDG_CONFIG_HOME` have empty `allowedPrefixes` and
must remain unchanged; `TMPDIR` and `CARGO_HOME` are the only Runtime-write
roots, and their allowlists are explicitly limited to `<TMPDIR>/**` and
`<CARGO_HOME>/**`. Cleanup status is recorded in `cleanup.json` and the
`cleanupState`/`cleanupError` fields; cleanup failure is a failed acceptance,
not an unpublish or rewrite of Release truth.

`cockpit-final-replacement-acceptance --source <checkout> --repo <repository>`
records installed Runtime identity, conformance results, and the tracked-path
no-copy check in `acceptance.json` and `SHA256SUMS`. It does not configure an
external reference corpus.

## Activation continuity and present-baseline recovery

A journal-relevant native `not_ready` activation writes a typed prepared/committed transition for the exact A/B Contracts, owner, Runtime, journal and observations. Only `state`, `baseRevision` and `repositorySnapshotDigest` may change at this boundary. Amend other human plan fields first. Missing, partial, foreign or mismatched evidence fails closed even when the current Contract already has a review.

An eligible legacy gap has a separate explicit metadata route:

```sh
ai-cockpit work-item activation-recovery plan --repo <repository> --id <work-item>
ai-cockpit work-item activation-recovery record --repo <repository> --id <work-item> --input <decision.json>
```

Plan is read-only. Its deterministic request enumerates the finite differences (including only the exact legacy CSV split when applicable), current Contract/Summary/HEAD/owner/registration, native environment/source snapshot, raw evidence digests, checkpoint/start anchors and retained unknowns. A changed request must be reviewed again. Missing anchors, extra plan changes, post-checkpoint gaps and pending transactions do not receive a recovery permit.

Only after the actual authorized human supplies `accept_present_baseline` for that complete request, preserve the real response in a strict source JSON under `.ai/evidence/<work-item>/`. Its fields are `schemaVersion: 1`, `kind: "human_activation_recovery_response_source"`, `requestDigest`, `response`, `humanActor`, `respondedAt` and `provenance`. Provenance identifies the actual request/reply or transcript; never invent a reply or reuse a historical review. The decision input requires exactly `schemaVersion: 1`, `decisionId: "activation-present-baseline-review"`, `response: "accept_present_baseline"`, `requestDigest`, `humanActor`, `recorderActor`, `assurance: "self_declared"`, `authoritySourcePath`, `authoritySourceDigest`, `respondedAt` and `reason`. The source digest is SHA-256 of the exact file bytes; actor, response, request and timestamp must match. Unknown fields reject.

Record rechecks currentness under the native locks and appends separate present-time phase evidence. It does not rewrite an old receipt, authenticate historical A→B, grant business authority or approve current Contract C. `historicalTransitionAuthentication` stays `unknown`, `businessAuthorityGranted` stays `false`, and `freshContractReviewRequired` stays `true`. Only a fresh preflight and its separate current-Contract review can restore ordinary admission. Actor labels and the declared assurance are not identity authentication. Preserve source bytes and every partial or failed phase.

MCP uses the same services through `work_item_activation_recovery_plan` (`workItemId`) and `work_item_activation_recovery_record` (`workItemId`, strict `decision`). The two additions make the exact discovery count 35. Older unsupported surfaces and raw governance-controls calls do not supply recovery authority.


## Complete initial plans and explicit delegated development review

`start --scenario-coverage <json-file>` accepts an array of the existing typed
`ScenarioCoverageEntry` values. MCP `work_item_start.scenarioCoverage` uses the
same type and repository validator. Initial entries must be unverified with
empty evidence; invalid input creates no lifecycle records. Plans are saved
before the first preflight. Omitted options preserve the legacy shape.

`start --development-review <json-file>` and MCP `developmentReview` select an
explicit Work Item policy stored at `governanceProfile.developmentReview`.
Absence remains strict. The exact baseline containing this opt-in still needs
its formal native owner preflight review. Merely claiming an actor, source or
an arbitrary approval file does not establish delegation.

```json
{"schemaVersion":1,"reviewerActor":"agent:reviewer","authoritySource":"user:explicit-bounded-delegation","allowedChanges":["append_scenarios","fill_verification_plan","append_verification"],"preapprovedCommands":["cargo test --locked"]}
```

A typed amendment may supply optional `developmentReview` AuthorityEvidence:
explicit agent/source, `assurance=self_declared`, and the sole operation
`review_development_amendment`. The finite allowlist permits only adding a
required unverified scenario with empty evidence and an exact declared or
preapproved check, filling an empty existing verification plan with such a
check, or appending an exact owner-preapproved command. Existing order and
checks remain. Scope, permissions, risk, policy, acceptance and arbitrary
command changes remain on the normal human/deny path.

The Runtime captures a separate `delegatedReview` in the native prepared and
committed amendment chain under the lifecycle lock. It binds the owner
baseline/receipt, policy, repository/WI, request/change set, before/after
Contract, source snapshot and Runtime. Missing, renamed, altered, foreign or
partial records reject. The old owner receipt is immutable, and agent review
never becomes `decisionEvidence` or discharges close, findings, failed checks,
stronger explicit human/provider policies or host/GitHub approval.

This is local provenance, not external identity authentication or protection
against an actor rewriting all local writable records. Shared Runtime and
production configuration are unchanged. Production use requires separate
explicit owner opt-in and a fresh owner review; delegated technical judgment
can be wrong. Cross-WI goal expiry/revocation and external B remain outside
this slice. A reduced number of prompts in an isolated test is not measured
real-world benefit.


## Bounded task authorization

Opt in with a complete native `governanceProfile.taskAuthorization` policy; legacy and strict mode remain unchanged. Initial CLI `start --task-authorization <policy.json>` and MCP `work_item_start` with `taskAuthorization` save this typed policy. For a new owner decision, use staged start (`prepare:false` in MCP; omit CLI `--prepare`) so all declarations and source references are present before preflight, actual owner review and checkpoint. MCP's existing prepared default remains `true`.

The policy contains `schemaVersion:1`, an explicit `agentActor`, `authoritySource`, finite `allowedActions`, a subset `closeoutActions`, optional RFC3339 `expiresAt`, and an explicit `publicTarget` (`provider`, `repository`, `baseBranch`) when public actions are included. The native owner decision binds repository, Work Item, goal, paths, actions and verification standard. A caller file, actor string, or self-declared source is not human or external identity authentication. No host/provider approval is granted by this local mechanism.

For supported operations pass the actual typed caller (`schemaVersion`, `actor`, `authoritySource`, `assurance:"self_declared"`) using CLI `--task-caller <caller.json>` or MCP `taskCaller`. The Runtime repeats the current boundary checks under the Work Item lock, including at actual verification process spawn and cache-drift fallback. Calls without context do not inherit the configured actor. Unsupported Task-mode legacy closeout registration is refused explicitly. Resource targets currently require an exact GitHub PR URL matching the owner-bound repository and base; bind a new resource after archive without rewriting the owner Contract.

Resume with per-WI CLI `work-item status --json --authorization-request <request.json>` or MCP `work_item_status.authorizationRequest`. The strict request contains `schemaVersion:1`, `caller`, `action`, exact relative `paths`, and optional `publicTarget`. It is incompatible with all-WI queries. The response separates authority, evidence freshness, current action admission and `nextAction`: continue, reverify, resolve the current gate, check the native operation boundary (`check_operation_boundary`), check the host boundary, or stop. A query result is not a cached permit. Normal in-scope source commits preserve the grant; they can invalidate test evidence and require actual revalidation. New scope, permission, goal or acceptance/command changes still use the existing owner/mechanical-review rules.

Contract `scope` may contain exact paths, supported directory-prefix forms such as `src/**`, or `*` in a filename component beneath literal directories. `*` does not cross `/`; authorization requests still name exact relative paths. Runtime checks path membership separately from pattern overlap. Unsafe or unsupported membership is unknown and cannot authorize, while any matching or unknown `outOfScope` rule denies the path. A bounded filename pattern can cover digest-named receipts for one Work Item without adding one exact scope path per receipt.

Authority ends on delivery completion, withdrawal or the declared deadline, whichever happens first. To narrow the exact current grant, record `taskAuthorizationTermination` through controls with `schemaVersion:1`, current `grantId`, `decision:"withdrawn"` or `"completed"`, explicit `caller` and `reason`. The immutable bound record is idempotent and cannot restore authority or manufacture business success. Expiry is checked again at each boundary; a child is not started when the remaining time cannot fit its immutable declared budget. An already running effect is observed at its safe boundary, not blindly rolled back.

### Append-only batch authorization lifecycle

To record one local decision for several prepared Work Items, first run `work-item authorization-manifest initial-plan --repo <repo> --input <request.json>`. The request is `{"schemaVersion":1,"members":[{"checkout":"<worktree>","workItemId":"<id>"}]}`. Review the actual member goals, included and excluded scope, allowed actions, destinations and expiry. If the owner approves that exact plan, pass it unchanged to `work-item authorization-manifest initial-review --repo <repo> --input <review.json>`, as `{"schemaVersion":1,"plan":<plan>,"review":{"planDigest":"<digest>","decision":"confirm_review","recordedBy":"<local recorder>","reason":"<reason>"}}`.

The decision is locally attributable, not independent identity authentication. The result separates the decision receipt from each member’s application state. Resume any unresolved exact member with the same plan and decision; do not reuse old consent if its checkout or scope changed. A recorded member uses the ordinary native CLI and MCP lifecycle with the original matching caller. This does not replace separately required human, provider, or multiparty decisions. MCP does not record this initial local batch decision. Native Windows power-loss durability is not verified.

For an explicit same-repository member list, `work-item authorization-manifest plan --repo <repo> --input <request.json>` builds a deterministic read-only manifest. Review that exact manifest with `work-item authorization-manifest review --repo <repo> --manifest <manifest.json> --review <review.json>`; the immutable receipt binds the decision and creates a separate child grant for each listed Work Item. MCP exposes the same operations as `work_item_authorization_manifest_plan` and `work_item_authorization_manifest_review`.

Operate one member at a time with `work-item authorization-manifest start|check|outcome|inspect|terminate --repo <repo> --input <request.json>`. `start` and `check` append quota reservations before work; `outcome` records the result for that reserved attempt. An uncertain outcome must be inspected against process, operation receipt, and durable state before another attempt can be reserved. Retry budgets apply to the exact unchanged check and preserve earlier failures. `terminate` withdraws only that member's child grant. Read a member's append-only history with `work-item authorization-manifest ledger --repo <repo> --manifest-digest <digest> --work-item-id <id>`. MCP equivalents are `work_item_authorization_batch_start`, `_check`, `_outcome`, `_inspect`, `_terminate`, and `_ledger`.

Each request uses the corresponding strict `TaskAuthorizationBatch*` JSON schema. Members, budgets, actions, caller, target and expiry are bound to the manifest; a decision cannot add members or transfer authority. Member results remain independent, and an aggregate is successful only when every required member and check is actually satisfied. These self-declared caller fields are not human or host identity authentication.

Archived work permits only declared remaining delivery/resource actions. After a separately valid native human close, only explicitly preauthorized native closeout publication and auxiliary cleanup remain eligible; source work cannot reopen. Mark delivery completed when these duties finish, or stop at withdrawal/deadline. Human close remains separate. This feature is opt-in source functionality; this Work Item does not enable it for itself, replace the shared Runtime, enable external B, or activate production permissions.

### Explicit usage-source import

`ai-cockpit work-item usage import --repo <repository> --input <request.json>` and MCP `work_item_usage_import` consume the same strict `UsageImportRequest`. Supply `schemaVersion: 1`, repositoryId, workItemId, sourceFormat `openai-response-json-v1`, a safe repository-relative sourceRef and exact sourceDigest, role and phase; actor and configuredModel are optional. Token counts, reportedModel, sourceEventId and assurance cannot be supplied as overrides.

The bounded source is one completed Responses object. Its response ID identifies an invocation independently of the file name; input/output and optional cached/reasoning counters come from usage. Cached and reasoning counters are subsets, not extra totals. Replay is idempotent; conflicting or cross-WI response identity rejects. Source bytes and labels remain caller claims, not authenticated telemetry. Missing counts stay unknown. Cumulative Codex JSONL, absent host exports and unavailable historical usage are not estimated. No background API access, credentials or session-directory reads are introduced. Ordinary recording after close remains rejected; frozen earlier reports are preserved. Queries return safe metadata and refs, not raw source output by default.
