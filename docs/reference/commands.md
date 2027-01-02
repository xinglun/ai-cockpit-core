---
author: Ray
title: "Command Reference"
description: "The current CLI command surface and its mutation or evidence boundary."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - cli_commands
---

# Command reference

For agents, `ai-cockpit help --format json` lists the public CLI; append a command path, for example `work-item status`, to look up only that command. This prints one JSON object with `schemaVersion: 1` and does not need a repository or network access. It describes arguments, not what the current caller is authorized to do.

<!-- AI_COCKPIT_PUBLIC_CLI:BEGIN -->
## Complete CLI inventory

Generated from the current Clap command tree, including inherited global arguments and built-in help/version arguments. Names only; use each command's --help for semantics. The built-in help [COMMAND]... uses these same public command paths.

<details>
<summary>Complete CLI inventory</summary>

| Command | Argument names | Visible command aliases |
| --- | --- | --- |
| `ai-cockpit` | `--task-caller`, `-V / --version`, `-h / --help` |  |
| `ai-cockpit inspect` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit submit-project-rule` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit preflight` | `--contract`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit observe` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit isolation-manifest` | `--check-containment-of`, `--mask-ancestors-of`, `--output`, `--paths-file`, `--root`, `--source-checkout-output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit attach` | `--development-base`, `--list-development-bases`, `--non-interactive`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit status` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit compatibility` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate plan` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate apply` | `--approved`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit start` | `--acceptance`, `--authority`, `--deliverable`, `--development-review`, `--goal`, `--id`, `--intent`, `--out-of-scope`, `--prepare`, `--repo`, `--required-evidence`, `--risk`, `--scenario-coverage`, `--scope`, `--source`, `--task-authorization`, `--task-caller`, `--verification`, `-h / --help` |  |
| `ai-cockpit checkpoint` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit finish` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive-historical` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit close` | `--actor`, `--authority-source`, `--decided-at`, `--evidence-ref`, `--human-decision`, `--id`, `--json`, `--language`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit verify` | `--archived-recovery`, `--args`, `--base-revision`, `--command`, `--fresh`, `--node`, `--plan-only`, `--record-existing-attempt`, `--repo`, `--stage`, `--task-caller`, `--timeout-seconds`, `--work-item`, `--workers`, `-h / --help` |  |
| `ai-cockpit gate` | `--base-revision`, `--contract`, `--repo`, `--report`, `--runner`, `--stage`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-report` | `--repo`, `--report`, `--route-receipt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-plan` | `--base`, `--contract`, `--head`, `--hosted-verification-orchestration`, `--hosted-verification-repository`, `--manifest`, `--receipt`, `--repo`, `--risk`, `--stage`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit local-gates` | `--base`, `--contract-gate-report`, `--contract`, `--expected-head`, `--final-candidate`, `--impact-receipt`, `--manifest`, `--repo`, `--report`, `--result`, `--risk`, `--route-receipt`, `--stage`, `--task-caller`, `--timeout-seconds`, `-h / --help` |  |
| `ai-cockpit impact-plan` | `--final-candidate`, `--manifest`, `--receipt`, `--repo`, `--route-receipt`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit release-plan` | `--input`, `--output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence bundle` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence bundle plan` | `--input`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence import` | `--metadata`, `--raw`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence observe` | `--metadata`, `--raw`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence list` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence list-observations` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence policy` | `--classification`, `--disposal-action`, `--expires-at`, `--persistence`, `--repo`, `--retention-days`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence purge-plan` | `--now-epoch-seconds`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit cognitive-benefit` | `--binary`, `--check`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit export` | `--actor`, `--cursor`, `--display-timezone`, `--event-type`, `--from`, `--limit`, `--output`, `--repo`, `--reported-model`, `--task-caller`, `--to`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit audit query` | `--actor`, `--cursor`, `--display-timezone`, `--event-type`, `--from`, `--limit`, `--repo`, `--reported-model`, `--task-caller`, `--to`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item publish-branch` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item branch-publication-decision` | `--actor`, `--authority-source`, `--human-decision`, `--id`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item rule-change-decision` | `--actor`, `--authority-source`, `--human-decision`, `--id`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item new` | `--id`, `--mode`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item revalidate-amendment` | `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item amend` | `--id`, `--input`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item amendments` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item revalidate-archived` | `--actor`, `--authority-source`, `--evidence-ref`, `--id`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--successor`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item approach` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item outcome` | `--delivery`, `--display-timezone`, `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `--view`, `-h / --help` |  |
| `ai-cockpit work-item usage` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item usage import` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item usage record` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review preserve` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review freeze` | `--apply`, `--id`, `--message`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest initial-plan` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest initial-review` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest plan` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest review` | `--manifest`, `--repo`, `--review`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest start` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest check` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest outcome` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest inspect` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest terminate` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest ledger` | `--manifest-digest`, `--repo`, `--task-caller`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item settle-archive` | `--apply`, `--id`, `--repo`, `--settlement-binding-digest`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reconcile-artifacts` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item retire` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item hosted-handoff-register` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item superseded-review-plan` | `--close`, `--id`, `--observe`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item withdrawn-review` | `--apply`, `--confirm-url`, `--expected-head`, `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-plan` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-verify` | `--id`, `--observe-remote`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item ordinary-cleanup` | `--apply-binding`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item process-cleanup` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-recovery` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-recovery-plan` | `--id`, `--merge-commit`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item legacy-closeout-source-plan` | `--id`, `--input`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item legacy-closeout-source-record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item closeout-recovery-plan` | `--id`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item closeout-recover` | `--id`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item status` | `--all`, `--authorization-request`, `--id`, `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item inspect` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item declare` | `--conflicts-with`, `--depends-on`, `--id`, `--parallelizable`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item validate` | `--id`, `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item controls` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item recover` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reopen` | `--delegated`, `--id`, `--input`, `--prepare-delegated`, `--repo`, `--resume-prepared`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item scope-review` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reopen-delegate` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item recover-selected-successor-lineage` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item boundary` | `--file`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot acquire` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot release` | `--id`, `--lease-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot list` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination inspect` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination register` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination report-impact` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination publish-outcome` | `--generation`, `--id`, `--outcome-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination request-pause` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination pause-unknown-composition` | `--attempt`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination track-unknown-composition` | `--attempt`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination acknowledge` | `--repo`, `--request-id`, `--state`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination resume` | `--generation`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination recover` | `--consumer-generation`, `--consumer-work-item-id`, `--event-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination check-environment-drift` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination record-environment-drift` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item composition` | `--generation`, `--id`, `--input`, `--repo`, `--retry-attempt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit capability` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit capability show` | `--format`, `--language`, `--repo`, `--surface`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit diagnose` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit knowledge` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit knowledge query` | `--component`, `--context-work-item`, `--experience`, `--repo`, `--state`, `--task-caller`, `--topic`, `--v2`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit profile` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit profile confirm` | `--args`, `--program`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit profile propose` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit mcp` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit doctor` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent first-start` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent gitlab-observe` | `--merge-request-iid`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent list` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent install` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent doctor` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent repair` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent detach` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit verify-managed` | `--base-revision`, `--plan-only`, `--repo`, `--runtime`, `--stage`, `--task-caller`, `--timeout-seconds`, `--work-item`, `--workers`, `-h / --help` |  |

</details>
<!-- AI_COCKPIT_PUBLIC_CLI:END -->

`work-item process-cleanup --repo <checkout> --id <wi>` reads only that WI's
Summary process entries. The supervising execution records an actual start
with its execution ID and numeric PID; an observed direct-child exit is
recorded separately. On macOS, if an unreaped direct child remains, its
short-lived supervisor may hold the `Child` for up to 30 seconds after the
verification result and accept one WI-bound file request. The separate command
asks that owner to terminate and reap its own child within a bounded wait.
Normal reaped commands leave no waiting owner. A lost owner, expired request,
failed termination, or unconfirmed identity remains Unknown. The mailbox name
and numeric PID are correlation facts, not credentials or permission to signal
from the separate CLI. Linux and Windows use the same WI record and Unknown
result contract; this retained-owner path has not been established on those
platforms. An absent or damaged entry is not proof of cleanup, and a reaped
direct child does not prove that descendants exited. The ordinary
`work-item ordinary-cleanup` command concerns branch/worktree resources and
has a separate meaning. The command does not manage external `git` or `rm`.
On macOS, formal command success covers registered processes owned by this WI
after their direct Child has been reaped. The receipt records
`unmanagedDescendantsUnproved`; Outcome states that unregistered escaped
descendants were not proved to exit. An unknown managed identity or reaping
result remains Unknown and cannot become a successful receipt or reusable node.

For ordinary WI verification, `declaredCoverage.complete` describes selection
of the canonical execution-node inventory, not completeness of dependencies or
physical effects. An execution record's `passed` describes the command result.
Neither value certifies authority over all operations performed by a process.
`partialExecutionObservation` records observed explicit input references and
executable digests; it does not enumerate every dependency or write. An empty
`effects` list means no separate effect was recorded, not that no effect
occurred. `unmanagedDescendantsUnproved` concerns process reaping; its absence
does not establish physical isolation on any platform. Current WI evidence
freshness is separate: missing or stale evidence is not current verification.


Historical compatibility is explicit and low assurance. Legacy shared-primary
worktree records may use `historical.kind=shared_worktree_retained` with
`assurance=historical_low`; they identify the primary worktree and still need a
human close decision. A pre-PR local merge may use
`historical.kind=direct_merge_no_pr`, `pullRequest.number=0`, and a
`historical://direct-merge/<mergeCommit>` URL, but must bind the real merge
commit, both parents, base revision, repository identity, and authority.
Runtime verifies those facts against Git and never invents a PR. Readiness
reports `historicalDebt` and recovery actions while keeping pending-close
fail-closed.

For a legacy receipt that predates the `historical` field, the Runtime may
derive the same `shared_worktree_retained` projection without rewriting the
receipt, but only when `provider=local`, the Contract and receipt agree, and
both worktree paths canonicalize to the Git primary checkout with the branch
and clean worktree still retained. This is reported as
`historical_low`; an external provider, linked worktree, missing context, or
ambiguous topology remains fail-closed. Use `finalize-recovery-plan` and the
explicit recovery receipt when those facts cannot be derived.

New Work Items still require the current finalization head to have disposition
`deleted` for a successful merged delivery. An explicitly closed, unmerged
failed delivery may instead use `abandoned`, but only when the receipt proves
the branch and worktree were removed, carries exactly
`unmerged_pull_request`, and has no merge commit. `abandoned` is a terminal
failure record, not a successful or merged governance projection. A retained,
blocked, or unknown head stops the operation before a close decision is
written. A verified historical `shared_worktree_retained` or
`direct_merge_no_pr` receipt is the narrow compatibility exception: it may keep
the primary worktree and close only with `assurance=historical_low`, explicit
human authority, and repository-bound Git facts. This exception never applies
to new Work Items and never upgrades historical evidence to provider assurance.
For immutable records produced by an older Runtime, `work-item finalize` accepts
one strictly bound deleted transition after close as a legacy reconciliation.
The transition must bind the closed root path and digest and is verified as an
append-only cleanup observation; it never rewrites the close receipt.

`work-item finalize` stores the first receipt at `.ai/decisions/<id>.finalize.json`. For an ordinary PR receipt, `pullRequest.baseRevision` remains the provider's actual comparison base. A legacy receipt without `contractBaseRevision` must still equal the archived Contract's immutable `baseRevision`; a new receipt may carry `contractBaseRevision`, which must equal that Contract base and allows the provider comparison base to differ. Recording and `finalize-verify` reject a missing, wrong, or contradictory binding. The narrow historical `direct_merge_no_pr` exception instead binds `pullRequest.baseRevision` to the real merge commit's first parent and records the immutable Contract base as `historical.contractBaseRevision`; it never uses provider `contractBaseRevision` or upgrades historical assurance. The receipt's `contractDigest` still binds the exact archived Contract. `finalize-recovery-plan --merge-commit <sha>` derives both historical values, so a bundled historical merge can be recorded without changing either fact or inventing a PR. Rebase before archive requires a renewed active Contract binding; rebase after archive requires recovery and never permits receipt or archive rewriting. If that immutable root exists, a typed transition envelope must bind the unique head's predecessor digest and next sequence; Runtime appends `.finalize.<digest>.json`. `finalize-verify` reports `headPath`, `headDigest`, and `sequence`, which `close` binds. A sequence-1 merge observation may additionally bind `governanceAppendRevision` when the receipt commit advanced all aligned heads. Runtime requires an ancestor range of additions only. Besides regular same-Work-Item finalization receipts, the only permitted evidence additions are the complete fixed-schema pair `.ai/evidence/<id>/quality-route-post-finalize.json` and `.ai/evidence/<id>/repository-gates-post-finalize.json`; every path must be an `A`-only `100644` regular blob, and their archived Contract, PR revision, route digest, manifest, profile, and passing gate bindings must agree. The pair is evidence, not authority, and does not replace the required finalization receipt addition. This does not permit arbitrary evidence paths or archive mutation.

All repository commands accept an explicit `--repo <path>`. Commands that
produce records or decisions keep JSON on stdout. `finish`, `archive`, and
`close` additionally emit the localized human handoff on stderr by default;
their `--json` option suppresses only that handoff. `work-item outcome` emits
the localized human handoff on stdout by default. Adapters should pass
`--language en|zh|zh-CN|ja` for the active conversation language; omitted
language uses the locale fallback. Add `--json` for the stable machine-readable
`OutcomeV2`. A failed or unknown decision is not a pass.

| Group | Commands | Boundary |
| --- | --- | --- |
| Read-only | `inspect`, `observe`, `status`, `compatibility`, `migrate plan`, `capability show`, `diagnose`, `doctor` | Read repository state or derived evidence; no silent repair. |
| Derived projection | `knowledge query` | Index queries materialize or reuse a repository-local `.ai/knowledge/` projection and report `projection.writeBoundary=repository-local-derived`. Use `--experience` to read verified archive facts without writing the index. Neither changes governance authority. |
| Setup | `attach`, `profile confirm`, `profile propose` | Create/update protocol state, confirm a profile, or emit a read-only candidate. |
| Migration | `migrate apply --approved` | Apply only the reviewed repository-schema migration and write a runtime-bound migration receipt. |
| Governance write entry | `preflight` | Evaluate a Contract and persist its explicit preflight projection. Repeating an unchanged preflight is idempotent and returns `changedPaths`; incomplete or uncertain Contracts are human-review yellow and cannot cross checkpoint. |
| Work Item | `work-item new`, `start`, `status`, `checkpoint`, `finish`, `archive`, `close`, `validate`, `controls`, `amend`, `amendments`, `activation-recovery`, `revalidate-amendment`, `recover`, `revalidate-archived`, `finalize-plan`, `finalize`, `finalize-verify`, `finalize-recovery`, `finalize-recovery-plan`, `closeout-recovery-plan`, `closeout-recover`, `legacy-closeout-source-plan`, `legacy-closeout-source-record` | `amend --request` applies reasoned schema-aware changes against the current digest; `--input --reason` remains the legacy additive adapter. History is read-only. Accepted amendments invalidate affected evidence; query `work-item status` and follow Runtime's currently admitted next action (`run_preflight` is common, not unconditional). `revalidate-amendment` is only for direct Contract edits. Cross-checkout plan is read-only; recovery is a separate explicit write. |
| Explicit usage | `work-item usage record --repo <path> --input <request.json>` | Append one strict `UsageRecordRequest` only when the current Runtime admits `record_usage`; replay is idempotent. A provider/host source label is a caller claim, not verified telemetry. `capability show --surface work-item-usage-record` describes CLI and MCP parameters without writing state. |
| Material review | `work-item material-review plan --repo <path> --id <id>` / `work-item material-review record --repo <path> --id <id> --input <decision.json>` | `plan` is read-only and emits the canonical request for a committed, clean non-`.ai` source snapshot, including raw scanner Unknowns. On a validated successor chain it may also show exact predecessor-reviewed Unknown members as reference-only context; it never discharges them or satisfies the current request, and any changed identity remains unresolved. `record` accepts a strict typed decision only when Contract opt-in and fresh Runtime admission allow it, then binds an immutable sidecar and Summary pointer. The decision's reviewer identity is self-declared; it is not human, provider, or release approval and does not turn Unknown into machine Clean. Stage 1 has no opt-in, so Unknown discharge stays disabled. `capability show --surface work-item-material-review-plan` and `--surface work-item-material-review-record` describe both transports. |
| Parallel Work Item | `work-item boundary`, `work-item declare`, `work-item slot acquire|release|list` | Bind Contract-owned concurrency paths and reserve repository-local slots; unknown boundaries serialize. |
| Cross-Work-Item coordination | `work-item coordination inspect|register|report-impact|publish-outcome|request-pause|acknowledge|resume|recover|check-environment-drift|record-environment-drift` | Inspection and drift check are read-only; recording drift is an explicit persistent write before affected actions. |
| Verification | `verify` | Execute bounded commands, record evidence, and optionally bind it to a Work Item. |
| External evidence | `evidence import`, `evidence list`, `evidence policy`, `evidence purge-plan` | Bind exact provider bytes, declare bounded persistence, or produce a deterministic non-destructive disposal plan. |
| Audit | `audit query`, `audit export`, `audit cognitive-benefit` | Query or export repository-bound events, or run the fixed Rust cognitive-benefit evaluation; none grants release authority. |
| Adapter | `agent first-start/list/install/doctor/repair/detach`, `mcp` | Print the mandatory first-start gate, manage an explicitly selected repository-local Agent adapter, or serve JSON-RPC over stdio; every repository operation binds `--repo`. |

## Contract amendments and environment drift

Use `work-item amend --request <request.json>` for the current typed,
digest-bound amendment, and `work-item amendments` for read-only history.
Consult the current CLI help and MCP `tools/list` schemas for their respective
accepted inputs; do not infer that one transport accepts another's fields.
Declared caller metadata is not host-authenticated proof and does not record
a human `confirm_review` decision.

When a sensitive amendment makes the previous preflight stale, run a fresh
`preflight` only when Runtime admits it. That preflight may create a pending
review request bound to the current repository, Work Item, Contract digest,
and repository snapshot. This request-generating route also applies when a
valid recovery retry remains pending and the amendment has reset preflight to
`not_run`; the retry does not substitute for amendment review. Generating the
request records no human decision and is not `confirm_review`; verification
and execution remain blocked until a matching identity-bound human decision
is recorded.

`work-item amend --repo <repo> --id <id> --request <request.json>` accepts a
`ContractAmendmentRequest` with `schemaVersion`, unique `changeId`, current
`expectedContractDigest`, non-empty `reason`, and ordered `changes`. Operations
are `add`, `set`, `clear`, `remove`, `replace`, and `reorder`; unknown or
protected paths fail closed, the prospective Contract is fully validated, and
a digest mismatch conflicts rather than rebasing. Replaying the same request
and `changeId` returns its original receipt. `work-item amendments` is a
read-only append-only history query. An amended Contract carries the protected
`requiredRuntimeCapabilities` marker. Preflight rejects a Runtime that does not support the required capability before admitting the action.

For coordination, `check-environment-drift` only observes and reports pending
Runtime-derived drift. `record-environment-drift` explicitly persists the
observed event to shared repository state; its input names the Work Item and
expected generation, not a caller-supplied digest. Refresh admission before
the dependent action. Unrelated actions can continue only with their own fresh
admission. Recovery appends a resolution; it never deletes the event. The
request-scoped observation ledger is not cross-process event storage.

MCP exposes equivalent `work_item_amend`, `work_item_amendments`, and
`work_item_environment_drift` tools. The drift tool separates read-only
`action=check` from explicit `action=record`. Discover exact schemas through
`tools/list`; an older Runtime must not silently ignore unsupported constraints.

## Cross-checkout Work Item closeout recovery

`work-item closeout-recovery-plan --repo <destination> --source-repo <source>
--id <work-item>` is read-only. It validates that the source and destination
are distinct checkouts with the same Runtime repository identity, then checks
the archived Contract, verification evidence, close decision, and any
provider-finalization binding before listing the exact files and digests.
Provider context may be bound by the archived Runtime resource-context record
even when the archived Contract's `resourceContext` is null; that binding must
still be validated and reported.

`work-item closeout-recover` accepts the same arguments and is the explicit
write operation. It revalidates source and destination state, imports only the
validated Work Item files, preserves source bytes, rejects conflicting
destination files, and installs the close decision last. A detected race or write failure preserves every published canonical path
for inspection and same-byte retry; no published file is unlinked as rollback.
A postcommit failure reports committed or uncertain state and requires a fresh
status read. A process interruption before the close decision may
leave exact immutable files for recovery, but the item remains unclosed and a
retry is idempotent. This is not a multi-file filesystem transaction.
Neither `allowed: true` nor a successful plan grants write authority; require
fresh Runtime admission and authorization for the exact destination.

New recovery writes `.ai/decisions/<id>.cross-checkout-closeout-origin.json`
(schemaVersion1), then `.ai/decisions/<id>.cross-checkout-closeout-recovery.json`
(schemaVersion2). Origin requires that exact receipt path/version and binds
repository/WI, canonical Contract, source snapshot, provider/Runtime, original
close and the complete raw payload inventory. The receipt binds the persisted
origin digest without a cyclic hash or time-based expiry. Missing, malformed,
mismatched or non-regular required proof projects `archived`, blocking and
`close_decision_invalid`; status exit0 alone does not prove closure. Supported
same-source retry restores missing proof without changing historical bytes.
A validated recovered checkout can be a later source; the destination creates
its own proof from its validated facts.

Ordinary closes and existing v1 recovery receipts without origin retain prior
validation and immutable retry semantics, without migration. An already removed
old sole receipt is not inferable. Removing all new provenance also leaves no
independent trusted anchor; arbitrary evidence-loss detection is not claimed.
Historical `not_ready` and `historical_evidence_not_revalidated` remain visible;
recovery does not rerun or promote historical verification.

The exact historical provider head named by the immutable close remains bound.
After an older Retained close, only the existing post-close reconciliation lane
may add the next Deleted transition: full chain, predecessor, sequence,
repository/WI/provider/resource/Contract, historical Runtime and actual cleanup
postconditions must validate. Its exact resolved path is the only extra
applicable decision allowed beyond the original inventory. If cleanup already
existed when a later source was captured, that source's new origin must include
it in its complete inventory. Missing/changed original evidence, forks,
unrelated additions or unsupported heads still reject closed.

MCP provides the matching `work_item_closeout_recovery_plan` (read-only) and
`work_item_closeout_recover` (explicit write) tools. Both require
`workItemId` and an absolute `sourceRepo`; the repository-bound MCP server's
repository is the destination. Discover exact schemas through `tools/list`.

Before an Agent performs any repository operation, run
`ai-cockpit agent first-start --repo <path>`. The command is read-only and
prints the canonical English procedure also projected into installed adapter
managed sections. Use `ai-cockpit --help`, the relevant group help, and
`capability show --repo <path>` to discover exact command schemas; a listed
capability is not authorization or readiness.

For the read-only interface facts used by the Outcome trial, add
`--surface work-item-outcome` to `capability show`. The generated facts below
come from the Runtime protocol projection; they describe parsing and wire
shape, not permission or lifecycle readiness.

Build `ai-cockpit` from this checkout before refreshing references. Run
`cargo run --locked --offline -p cockpit-cli --bin cockpit-interface-references -- --repo <path> --write`
to refresh both the public CLI inventory and the interface facts in all three
languages. Set `AI_COCKPIT_INTERFACE_DESCRIPTION_BIN` to that same-source binary
if it is outside the default build directories. The documentation gate uses the
same inputs with the side-effect-free `--check` mode.

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-outcome -->
### Interface facts: `work-item-outcome`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `delivery` | `boolean` | `no` | `false` | `—` | `—` |
| `json` | `boolean` | `no` | `false` | `—` | `—` |
| `view` | `enum` | `no` | `summary` | `summary | full` | `—` |
| `language` | `enum` | `no` | `—` | `en | zh | zh-CN | ja` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `id` |
| `language` | `enum` | `no` | `—` | `en | zh | zh-CN | ja` | `—` |
| `view` | `enum` | `no` | `summary` | `summary | full` | `—` |
| `displayTimezone` | `string` | `no` | `—` | `—` | `—` |
| `delivery` | `boolean` | `no` | `false` | `—` | `—` |
| `deliveryProgress` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-outcome -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-freeze -->
### Interface facts: `work-item-material-review-freeze`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `message` | `string` | `no` | `—` | `—` | `—` |
| `apply` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |
| `message` | `string` | `no` | `—` | `—` | `—` |
| `apply` | `object` | `no` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-freeze -->

To check cleanup for a candidate commit already published on the local branch, use the same Work Item and checkout, the Runtime that matches the saved plan, and `ai-cockpit work-item material-review freeze --repo <path> --id <id> --apply <saved-plan>`. When the original checkpoint still matches, an exact replay returns the proved commit with `nextAction: run_preflight`. After verification or finish has advanced the checkpoint, replay can settle only the owned reservation and returns `nextAction: refresh_status` only if the prepared record and current Git state prove that same local publication; use `ai-cockpit work-item status --repo <path> --id <id>`, not another preflight. A proved commit remains successful even if `reservationCleanup` is `foreign_lock_preserved` (a separate Git lock), `ownership_unverified` (ownership could not be proved), or `pending` (cleanup could not finish safely). If the Runtime or exact proof is unavailable, including a legacy record without native custody after checkpoint advancement, leave the source and locks untouched and continue independent work while separately authorized recovery is arranged. Do not regenerate the plan or retry automatically.

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-preserve -->
### Interface facts: `work-item-material-review-preserve`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-preserve -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-record -->
### Interface facts: `work-item-usage-record`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `request` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-usage-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-import -->
### Interface facts: `work-item-usage-import`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `request` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-usage-import -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-plan -->
### Interface facts: `work-item-material-review-plan`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-plan -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-record -->
### Interface facts: `work-item-material-review-record`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |
| `decision` | `object` | `yes` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-query -->
### Interface facts: `audit-query`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `work-item-id` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reported-model` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `event-type` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `—` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reportedModel` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `eventType` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `50` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `displayTimezone` | `string` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END audit-query -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-export -->
### Interface facts: `audit-export`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `work-item-id` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reported-model` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `event-type` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `—` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |
| `output` | `string` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END audit-export -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN evidence-bundle-plan -->
### Interface facts: `evidence-bundle-plan`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority.

#### `cli` · Transport: `argv`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |
| `work-item` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · Transport: `json-rpc`

| Parameters | Type | Required | Default | Enum | Aliases |
| --- | --- | --- | --- | --- | --- |
| `input` | `string` | `yes` | `—` | `—` | `—` |
| `workItemId` | `string` | `no` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END evidence-bundle-plan -->


## Explicit present-day registration of legacy v1 source

Use this separate opt-in only for a complete, still-readable old v1 closeout. It adds a current registrar's `explicit_attestation`; it does not authenticate the old producer, alter original timestamps or bytes, rerun historical verification, or migrate ordinary/v2/unregistered-v1 records.

```text
ai-cockpit work-item legacy-closeout-source-plan --repo <destination> --source-repo <absolute-independent-source> --id <id> --input <request.json>
ai-cockpit work-item legacy-closeout-source-record --repo <destination> --id <id> --input <exact-plan.json>
```

Plan is read-only. Register requires a separate Git common directory, matching logical repository identity, complete source bytes committed at the full `sourceRevision`, and schemaVersion `1` with `operation: "register"`, `actor`, `authoritySource`, `reason` and explicit `sourceAccepted: true`. Record is a separate authorized write and rechecks the observation, pinned directory identities and source. A fresh Register or Extend plan must still match the executing Runtime and be at most 300 seconds old; constrained resumes and exact committed replay have no such TTL. `recordedAt` is the read-only template observation time; `publicationObservedAt`, when returned, is the publication observation time. Save the exact original plan, embedded record bytes and digests independently of both checkouts before recording; a newly reconstructed self-consistent digest is not an original binding.

| Operation | Input and effect |
| --- | --- |
| `register` | Complete pinned source plus current attestation; prepares immutable root requirement R and registration G. R deterministically contains the exact G bytes and is published first. |
| `resume` | `originalRegistrationBytes` and `originalRequirementRawDigest`; validates original history and a surviving root or valid extension anchor, then restores only exact missing R/G bytes. No fresh source acceptance or online original source is required. |
| `extend` | Exact serialized typed `transitionBytes`, current `actor`, `authoritySource`, `reason`; freezes extension E before the one lawful Retained→Deleted transition T. A Deleted transition already present before root registration belongs in its original inventory instead. |
| `resume_extension` | `originalExtensionBytes` and `originalExtensionRawDigest`; restores only the frozen E/T pair after validating original root, history and append conditions. It does not regenerate time, actor or Runtime metadata. |

All four requests reject fields belonging to another operation. Exact committed retries return the original result before evaluating a next sequence. Normal finalize and explicit record share one guarded writer and the same Work Item lock. Canonical files are no-replace: different bytes, nonregular files, missing dependencies, forks, wrong identity or resources still present fail closed. ASCII case aliases retain proof obligations; missing, unreadable or conflicting canonical proof fails closed, while an extra alias alone does not invalidate otherwise complete canonical proof. Raw and canonical digests are separate obligations.

A repaired root may return `state: "pending"` with `rootState: "committed"` when extension proof is incomplete. Closed and scope release remain blocked until the independently bound extension is repaired. A post-publication confirmation error reports `commit_state_unknown`; preserve every canonical path, query status, and retry only the exact original bytes. Never delete a published proof as rollback.

MCP exposes `work_item_legacy_closeout_source_plan` with `workItemId`, optional absolute `sourceRepo`, strict `request`, and `work_item_legacy_closeout_source_record` with `workItemId` and strict `plan`. Both use the repository service used by CLI; discover the nested schemas through `tools/list`. See the native [repository inventory limits](../../crates/cockpit-repository/src/legacy_closeout_source.rs) and [MCP transport limit](../../crates/cockpit-mcp/src/lib.rs). Inventory, dependency traversal, file and directory reads are bounded; exceeding a limit is an error, not partial acceptance.

After complete registration the original source checkout can be offline; explicitly referenced external dependencies still have their original availability requirements. Malformed canonical names and ASCII case aliases retain proof obligations. Losing or rolling back every local anchor for a registration generation together cannot be detected without an independent trusted registry. This includes removing both E and T for a later extension while the earlier R/G remain: that root does not remember the extension. Independently saved E can supply its history only when explicitly presented; status does not discover that external copy. Historical `not_ready` remains historical.

## Release recovery identity binding

The release workflow accepts a governance identity (`work_item_id` or
`contract_path`) and, when recovery changes were delivered by a different Work
Item, an independent source-verification identity (`source_work_item_id` or
`source_contract_path`). The shared resolver reads and validates both from one
request-scoped active-Contract index. Omitting the source selector means a
same-Work-Item technical retry and reuses the governance Contract for source
quality. Supplying both source selectors is allowed only when they identify the
same Contract; missing, partial, stale, foreign, or mismatched bindings fail in
the cheap input-preflight stage before Rust compilation. The release evidence
retains the governance binding separately from the source-quality route, so a
later recovery Contract does not widen an immutable Release acceptance
Contract.

## Important options

## MCP tool usage

For ordinary local cleanup after close, use `work_item_ordinary_cleanup` from the development base with the original Work Item and its exact cleanup binding. Use the schema returned by `tools/list` for the arguments. The tool applies only cleanup that is already authorized; if it is held, it returns the reason in a receipt with `isError: true`. This does not confirm remote cleanup, and reading status does not run cleanup.

If an already committed protected archive is waiting only for its private journal to be cleared, use `ai-cockpit work-item settle-archive` with the original caller. The default is a read-only plan. Pass its exact digest with `--apply --settlement-binding-digest` to remove only that journal. MCP uses `work_item_settle_archive` with `taskCaller`, then explicit `action: "apply"` and `settlementBindingDigest`. This does not archive again or send an Outcome. A legacy journal without a recorded original grant, an incompatible Runtime, or a withdrawn grant stays preserved.


Agents should discover the surface in this order: start the repository-bound
stdio server, call `initialize`, call `tools/list`, then call one tool with the
schema-described arguments. Every `tools/call` is repository-bound and rejects
unknown fields, wrong types, missing required fields, and conflicting aliases
before any repository operation runs.

| Tool | Arguments | Typical call |
| --- | --- | --- |
| `status`, `work_item_list`, `repository_observe`, `capability_show` | `{}`; `capability_show` also accepts optional `surface`, `format`, and `language` for a read-only interface description. | Read repository facts or the capability registry. |
| `project_rule_submit` | `workItemId`, `apply: true` | Review and apply the exact staged rule for an ordinary Work Item to its configured local or canonical SSH Git destination. This writes Git state. |
| `gitlab_merge_observe` | `mergeRequestIid` (positive integer) | Read the host-bound GitLab merge observation. An unconfigured host returns `unknown`. After both bound MRs and their landing history are verified, the host can report the synchronization source ref as present or absent at the time of observation. Absence requires complete visibility of the exact ref under the same authenticated identity and does not establish deletion or grant finalization. |
| `work_item_get`, `work_item_validate` | Exactly one `workItemId` (or legacy `id`). | `{"workItemId":"WI-990003-example"}` |
| `work_item_outcome` | Exactly one `workItemId` (or legacy `id`). The generated `work-item-outcome` facts list the options for language, view, and lifecycle timezone. For immutable archive delivery, set `delivery: true` without `displayTimezone`. Supplied `deliveryProgress` does not authorize sending. Use the full local handoff if host acceptance is unknown; do not resend. | `{"workItemId":"WI-990003-example","view":"full","displayTimezone":"Asia/Tokyo"}` |
| `work_item_start` | Required `workItemId`, human-supplied `intent` and `goal`, and non-empty `scope`; optional `outOfScope`, `risk`, `authority`, `acceptanceCriteria`, `requiredEvidenceClasses`, and `sources`. It persists preflight and creates exactly one before-edit checkpoint only when no blocker or human-confirmation boundary is present. | `{"workItemId":"WI-990003-example","intent":"reduce repeated setup","goal":"prepare before implementation","scope":["src/**"],"authority":"authorized","sources":["issue:123"]}` |
| `work_item_status` | `{"all":true}` or exactly one Work Item id. | `{"all":true}` |
| `preflight` | Required repository-relative `contract`. | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `blockers`, `safe_actions` | Optional repository-relative `contract`. | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `knowledge_query` | Index queries accept optional `topic`, `component`, `state`, and `workItemId`. For read-only verified archive facts, set `view: "experience"`; only `workItemId` and `contextWorkItemId` are available as filters. The latter matches archive scope to the active Work Item’s current effective scope. | `{"view":"experience","contextWorkItemId":"WI-990003-example"}` |
| `evidence_get` | Exactly one of `path`, `evidencePath`, or `id`. | `{"id":"WI-990003-example"}` |
| `delegated_evidence_list` | Required `workItemId`. | `{"workItemId":"WI-990003-example"}` |
| `work_item_controls`, `work_item_recover` | Exactly one Work Item id plus exactly one object: `controls`/`input`, or `receipt`/`input`. | `{"workItemId":"WI-990003-example","controls":{...}}` |
| `work_item_reopen` | For `action: prepare`, pass `workItemId`, `targetIntent`, and `taskCaller`. For `action: resume`, also pass the exact UTF-8 `decisionBytes` returned by prepare. The trusted host configures the observer independently of this input. | `prepare` / `resume` |
| `work_item_usage_record` | Required strict `request` object with repository and Work Item identity, source event, source label, unit, nullable token counts, and evidence ref/digest. It uses the same admitted Rust service as CLI. | `{"request":{"schemaVersion":1,"repositoryId":"sha256:<digest>","workItemId":"WI-990003-example","sourceEventId":"turn-1","sourceKind":"agent-declared","role":"implementer","phase":"implementation","unit":"turn","evidenceRef":".ai/evidence/source.json","evidenceDigest":"sha256:<digest>"}}` |
| `work_item_material_review_plan` | Read-only canonical request for an active Work Item with committed, clean non-`.ai` source. Raw scanner Unknowns remain explicit. | `{"workItemId":"WI-990003-example"}` |
| `work_item_material_review_record` | Required `workItemId` and strict typed `decision`; the same Rust repository service enforces Contract opt-in and fresh Runtime admission. `reviewerActor` is self-declared and does not authenticate a person or grant human/provider/release approval. Stage 1 has no opt-in. | `{"workItemId":"WI-990003-example","decision":{"schemaVersion":1,"decision":"accept_permitted_unknowns","requestDigest":"sha256:<digest>","reviewerActor":"agent:Raydot","authoritySource":"user-delegation:<source>","assurance":"self_declared","evidenceRefs":[{"path":"docs/review.md","digest":"sha256:<digest>"}],"rationale":"Reviewed exact bounded syntax material.","residualRisk":"The bounded scanner remains incomplete."}}` |
| `audit_query` | Read-only query using exact Work Item/model/actor/event filters, an inclusive `from` and exclusive `to` on Runtime `recordedAt`, limit 1–100, cursor, and optional IANA `displayTimezone`. The page preserves unknown timestamps and page-only usage subtotals. | `{"workItemId":"WI-990003-example","eventType":"work_item_started","limit":50,"displayTimezone":"Asia/Tokyo"}` |
| `work_item_closeout_recovery_plan`, `work_item_closeout_recover` | Both require `workItemId` and absolute `sourceRepo`; the first is read-only and the second explicitly writes validated evidence to the MCP-bound destination checkout. | `{"workItemId":"WI-990003-example","sourceRepo":"/absolute/path/to/source"}` |
| `verify` | Optional `workItemId`, `command`, string-array `args`, finite `timeoutSeconds`, and boolean `planOnly`; command is allowlisted. `nodeId` selects the Work Item’s sole typed local check without workspace expansion; it requires `workItemId` and `planOnly: true` and cannot be combined with `command`, `args`, or `timeoutSeconds`. | `{"workItemId":"WI-990003-example","command":"cargo","args":["test","--locked","--workspace"],"timeoutSeconds":600,"planOnly":true}` |
| `work_item_parallel` | `action`: `inspect`/`acquire`/`release`/`list`; inspect/acquire/release require an id, release also requires `leaseId`. | `{"action":"inspect","workItemId":"WI-990003-example"}` |
| `work_item_amend`, `work_item_amendments` | `work_item_amend` requires `workItemId` and a strict typed `request`; `work_item_amendments` requires only `workItemId` and is read-only. | `{"workItemId":"WI-990003-example","request":{"schemaVersion":1,"changeId":"change-1","expectedContractDigest":"sha256:<current-digest>","reason":"Correct the plan","changes":[{"path":"/goal","operation":"replace","value":"updated goal"}]}}` |
| `work_item_environment_drift` | `action=check|record`, `workItemId`, and `generation`; check is read-only, record persists observed drift. | `{"action":"check","workItemId":"WI-990003-example","generation":2}` |

For a person-facing result, call `work_item_outcome` and surface its text
content without folding it away. Use `--json` only for automation; raw
`work_item_get` data is not a human handoff. A tool result with `isError: true`
is a stop, not a successful empty result. MCP does not configure a host Agent,
post into a chat window, or invent missing intent, authority, acceptance, or a
human decision; the Agent/host owns that presentation and must stop for human
review when the returned state is yellow, red, unknown, or not ready.

- `verify --command <program> --args <comma-separated>` runs an explicit command
  and is always fresh. `--work-item <id>` records the receipt for that Work Item;
  its detected Cargo/npm command uses the dynamic profile-authorized path, while
  an explicit custom command remains fresh.
  A Contract with declared verification commands admits only that complete
  inventory in its declared order. A Contract that declares none admits the
  explicit command and records its receipt.
- `verify --timeout-seconds <n>` uses a finite timeout in the inclusive range
  `1..=900` seconds. With no override, a Cargo test node with a package
  selector uses 600 seconds. Package selectors such as `-p name`, `-pname`,
  `-p=name`, `--package name` and `--package=name` are equivalent before Cargo’s
  `--` separator. Other commands retain the 300-second default.
  Every explicit value is an override and requires a finite Contract or
  repository policy ceiling. Values above the Runtime cap are rejected before
  spawn. The effective timeout is included in the plan, receipt, command
  digest, and reuse identity; a deadline fails closed and terminates the
  process tree. Without an explicit `CARGO_TARGET_DIR`, Cargo verification uses
  a target directory derived from the canonical checkout path, so linked
  worktrees do not share test binaries. An explicit target remains authoritative.
For an interrupted, attempt-bound recording, use `verify --work-item <WI> --record-existing-attempt <attemptId>` (MCP `verify` with `workItemId` and `recordExistingAttempt`). Use the exact ID of the retained original attempt, not a later attempt or a guessed latest result. This only records its retained receipt under current authorization, never runs the checks again, and cannot be combined with planning or execution options. If the original attempt or publication binding is unavailable, preserve the records and continue independent work.

- `verify --plan-only` resolves the route and emits the deterministic plan without
  spawning project verification commands. For a Cargo workspace, the plan runs
  one metadata query and partitions `cargo test --locked --workspace` into
  identity-bound package nodes; the formal receipt retains the source command,
  workspace members, metadata digest, exit status, bounded logs, and elapsed time.
- Executed CLI and MCP `verify` results include a presentation-only
  `diagnosticSummary` grouped by severity, lint code, and root message, with the
  occurrence count and affected node IDs. It is derived from bounded stderr
  bytes using lossy UTF-8 for display; per-node results and raw output bytes
  remain unchanged in `executionRecords`, and the summary is excluded from the
  persisted typed verification receipt.
- MCP `verify` with `planOnly: true` uses the same per-node identity preparation
  and reports the planned action, state, reason, and binding mismatches with
  `processesSpawned: 0`; a subsequent execution must resolve the same actions
  unless a bound input changes.
- `verify --archived-recovery --work-item <id> --stage pull_request` is the
  append-only recovery path for an archived Work Item whose source evidence
  projection became stale after a reviewed integration change. It runs one
  fresh, typed, coverage-bound Runtime verification and records which exact
  `evidence_class_projection` judgment it replaces. The archived Contract,
  Summary, Outcome, Events, and historical verification bytes are never
  overwritten; preconditions fail before the project command when recovery is
  already valid or contradictory. This is not a Contract-amendment successor;
  use `work-item revalidate-archived` when the archived Contract itself changed.
- `work-item recover-selected-successor-lineage --repo <path> --id <root>
  --input <receipt.json>` is the append-only close-recovery path for an already
  selected multi-hop successor lineage. The receipt enumerates every adjacent
  predecessor/successor edge and binds each node's archived Contract, Summary,
  Outcome, Events, verification, archive manifest, close, finalization head,
  provider PR identity, and explicit human decision to exact bytes and the
  current Runtime. It never creates a successor or rewrites historical
  records. Missing, malformed, foreign, stale, digest-mismatched, forked, or
  ambiguous lineage fails closed; a valid receipt may satisfy only the covered
  archived nodes' pending-close projection.
- `verify` without `--command` detects Cargo or npm and may use a confirmed
  profile for cross-process reuse. Reuse is admitted only when the current
  repository, snapshot, profile, runtime, command, scope, stage, runner, base,
  toolchain, dependency, and policy identities match exactly. Otherwise the
  declared command executes and the result reports the denial/escalation reason.
  Required and protected nodes are never skipped by timing or cache state.
- `verify --workers <n>` requires a positive worker count and defaults to one.
  Work Item-bound verification is serial by default (`--workers 1`); explicit `--workers >1`
  fails closed until Runtime can prove per-node dependency readiness and
  isolated outputs. Independent CI jobs may still run in parallel when they
  share one immutable route/source identity, have no dependency edge, use
  isolated outputs, and stay within resource limits. Receipt producers and
  consumers remain ordered.
- `work-item boundary --repo <path> --id <id> --file <boundary.json>` binds an
  additive Contract `concurrencyBoundary`. Its four path classes and
  `maxWorkers` are validated; `maxWorkers` is a slot capacity and is distinct
  from `verify --workers`.
- `work-item slot acquire|release|list` manages exclusive leases under
  the Git common directory’s AI Cockpit slot store. Leases carry repository and Work Item identity. A
  missing, malformed, ambiguous, unsafe, or stale lease/boundary fails closed;
  there is no implicit expiry or global current Work Item.
- `start` requires `--id`, `--intent`, and `--goal`; `--authority authorized`
  is needed for a green governed flow.
- `start --prepare --source <reference>` appends each supplied source before
  preflight, persists that preflight, and creates one before-edit checkpoint
  only when no blocker or human-confirmation boundary is present. A yellow
  verification-pending result is not a passed verification; review-required or
  blocked results do not create a checkpoint. MCP `work_item_start` applies
  the same prepared-start behavior and defaults omitted authority to `missing`.
- `start --required-evidence <class>[,<class>...]` accepts the built-in forms
  `verification`, `verification_receipt`, `verification-receipt`,
  `delegated:<provider>`, `delegated_evidence`, `external_evidence`, and
  non-empty custom labels whose evidence is later digest-bound.
  Stage labels such as `public-install` are rejected before verification;
  inspect the command help for the same vocabulary. Existing historical
  Contracts remain readable, but an active legacy declaration must be repaired
  through an append-only Contract amendment or an explicitly bounded successor
  before it can cross preflight.
- Before `start` or `work-item new`, Runtime checks for non-governance edits,
  detached HEAD, and exact scope and resource conflicts. It uses the configured
  development base first and does not silently fall back if that base cannot
  be verified. With no configuration, it resolves the applicable default or
  local base. A new ordinary work branch must start at the admitted revision.
- A pending archive still needs valid close or explicit recovery, but does not
  block unrelated work by itself. Overlap requires an exact repository-bound
  recovery decision; untrusted scope or a bound resource conflict remains
  blocked. A `work-item recover` successor continues the recovery chain and
  still goes through preflight; no archive bytes are rewritten.
- For ordinary work, use a dedicated linked worktree on a separate branch when
  the primary checkout is reserved for the admitted base. An unresolved or
  ambiguous base does not make a linked worktree ready. See the
  [no-remote workflow](work-item-lifecycle-closure.md) for the local-only case.
- `work-item new --repo <path> --id <id> --mode <mode>` creates a `not_ready`
  skeleton. It fills only snapshot-derived facts and leaves human-owned fields
  empty or `unknown`; `start` remains a compatibility path over the same writer.
  A repository-local exclusive reservation makes duplicate races fail closed:
  one same-ID request succeeds, the other fails, while different repositories
  remain independent.
- When `start` activates a scaffold, the default Cargo verification command is
  selected from repository facts: repositories with `Cargo.lock` use
  `cargo test --locked --workspace`; lockfile-less Cargo repositories use
  `cargo test --workspace`; non-Cargo repositories receive no invented command
  and require an owner-approved check. This selection is deterministic and is
  not a substitute for human-owned intent or acceptance.
- `work-item outcome --repo <path> --id <id>` shows the human summary by
  default. Use `--view full` for the complete report or `--json` for automation.
  See [Human-facing
  Outcome](outcome-report.md) for status-marker and localization rules. A
  completed Work Item also binds a typed `*.task-report.json`, a human-readable
  `*.task-report.md`, and an append-only `*.events.jsonl` stream; these are
  evidence-bound projections, not extra authority or a replacement for the
  Contract and verification receipt.
- `work-item outcome --display-timezone Asia/Tokyo` adds a labeled IANA
  lifecycle view to the human handoff. Start, finish, archive, and close remain
  separate UTC evidence facts. The display uses the recorded time for each
  transition. Missing transitions and unreliable wall elapsed remain unknown.
  Wall elapsed includes waiting; process `elapsedMs` uses a monotonic clock.
  Default output and immutable `--delivery` bytes are unchanged.
- `work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>`
  records one append-only, Runtime-bound classification for an immutable
  legacy finalization receipt. The input must bind the exact predecessor
  digest, repository/Work Item/Contract base, current Runtime, actor,
  authority, reason, and timestamp. Use `historicalKind=shared_worktree_retained`
  for an older primary-worktree receipt. For a legacy direct merge with no PR,
  use a complete `historicalKind=direct_merge_no_pr` finalization receipt. If
  no canonical predecessor exists, this command accepts that direct-merge
  receipt as the first canonical record and applies the same archive, Contract,
  Git-parent, repository, and current-Runtime checks as `finalize`; it does not
  create a recovery classification or rewrite any historical bytes. A
  provisional legacy Contract context may be resolved only when the receipt
  remains bound to the same primary worktree and repository/base facts. Any
  other mismatch fails closed and identifies the binding category (for
  example `resourceContext.worktree` or `resourceContext.baseRevision`).
  A direct-merge receipt may preserve the archived Contract's original local
  `resourceContext` verbatim; the Runtime treats that as the historical
  declaration and still requires the receipt's branch, worktree, base, real
  merge parents, repository identity, and `historical_low` assurance to bind.
  The plan also emits an identity-consistent `resourceContext` using the
  explicit historical provider/URL, so Agents do not need to guess which form
  to submit.
  The predecessor is never rewritten, and the recovery record cannot by itself
  make a Work Item green.
- `work-item finalize-recovery-plan --repo <path> --id <id>` is the read-only
  discovery boundary for that recovery. It reports the immutable predecessor
  path/digest, producer Runtime identity, inferred shared-primary disposition,
  and the exact human fields still required. When a Work Item has no canonical
  predecessor, pass the real `--merge-commit <sha>`; the plan verifies its
  parents and emits the deterministic identity facts (`repositoryId`, current
  Runtime, merge commit, parents, base revision, and the zero-PR URL) plus a
  complete typed `pullRequest.number=0`/`historical://direct-merge/<sha>` receipt
  skeleton. `pullRequest.baseRevision` is the real merge first parent;
  `historical.contractBaseRevision` is the archived Contract base. Both are
  deterministic facts and must be preserved. When the archived Contract has a
  non-provisional resource context, the plan also fills receipt/operation IDs,
  branch/worktree identity, base branch/remote, merged before/after PR states,
  and a conservative `retained` result with
  `historical_resource_state_unknown`; it never asks an Agent to reconstruct
  those protocol fields. Only `actor`, `authoritySource`, `reason`, and
  `timestamp` remain human-owned (an incomplete context is listed explicitly
  in `humanInputRequired`). It never writes `.ai/decisions` and never invents
  a PR number, authority, or human decision.
- For a first-record direct merge, the emitted `suggestedReceipt` is complete
  protocol input. After adding only the fields listed in `humanInputRequired`,
  pass it unchanged to either `work-item finalize-recovery` (the explicit
  historical entry point) or `work-item finalize` (the ordinary recorder).
  Both entry points must accept the same identity-bound bytes. If a Runtime
  rejects its own plan output, preserve the failed input outside `.ai/` and
  report the Runtime defect; do not reconstruct the receipt or invent a PR.
- `migrate plan --repo <path>` remains schema-compatible when the repository is
  current, but now also reports `historicalFinalization`. A stale receipt with
  a valid bound close is `historical_verified`/`historical_low`; a pending or
  unreadable receipt is `recovery_required` or `invalid` with safe actions.
  Historical discovery is separate from schema migration and does not rewrite
  predecessor bytes.
- `finish`, `archive`, and `close` preserve their lifecycle JSON on stdout and,
  by default, render the same validated human Outcome on stderr. Add `--json`
  for machine-only output. When `finish` is blocked, the CLI first renders the
  persisted red or yellow Outcome and then returns the original nonzero error;
  it never turns a failed gate into success. The CLI cannot force an embedding
  Agent or UI to open or expand a conversation panel. A host must surface the
  stderr handoff, or replay it deterministically with `work-item outcome`.
- `archive` and `archive-historical` prepare the full local Outcome handoff.
  When the archived delivery is bound to a managed publication and
  `AI_COCKPIT_OUTCOME_HOST_PROGRAM` names an executable adapter, the CLI sends
  segments as JSON `assistant_message` requests and requires an actual receipt
  for each message. Without the adapter it reports `full_handoff_only`; a
  historical archive without an exact delivery record also returns only the
  local handoff, even with an adapter. Use `work-item outcome --delivery` to
  reconcile identity-bound progress. A segment whose acceptance is unknown is
  not resent; use the local handoff if acceptance cannot be confirmed. This
  does not rerun archive or verification.
- `work-item status --repo <path> --id <id>` is read-only and reports lifecycle,
  governance, activity health, fact counts, blockers, unknowns, evidence, and
  source digests. It never schedules work or invents a percentage.
- `work-item inspect --repo <path> --id <id>` is a read-only projection of
  compatibility, implementation approach, and parallel slots. It computes the
  approach without creating or refreshing `.ai/work-items/active/<id>.approach.json`.
  The explicit `work-item approach` command remains the write boundary when a
  repository-local approach artifact is required.
- An archived Work Item without a valid close decision is a lifecycle blocker,
  not a completed item. Its `safeActions` explicitly identify the remaining
  handoff: resource-bound items require `finalize_resources` or
  `cleanup_resources`, `record_finalization`, `finalize_verify`, and then
  `close_after_cleanup` (or `close` after a verified Deleted receipt); items
  without external resources require `close_after_review`. Follow the
  predecessor's reported exit for any still-dependent work. A separate
  Work Item must pass its own entry checks.
- Top-level `status` reports repository `readiness`, not Work Item admission.
  `readyOnBase` checks the named checkout against the applicable base
  revision, with no non-governance changes or other readiness blockers. A
  configured base takes precedence; a configured or local-only base also
  requires its branch. Unresolved base evidence is not ready.
  `unclosedArchivedWorkItems` reports pending close or recovery separately;
  those entries are not readiness blockers by themselves.
- `work-item status --repo <path> --all --json` aggregates active and archived
  items in stable ID order. It reports fixed green/yellow/red/unknown counts,
  member diagnostics and digests, the current repository snapshot digest, and
  a deterministic index digest. A malformed or foreign member becomes an
  explicit unknown entry while the other members remain visible. This dynamic
  counterpart does not write `.ai/cockpit/work-items/index.json` or per-item
  status files. MCP clients use `work_item_status` with `{"all": true}`.
- `capability show --repo <path>` emits a Runtime- and repository-bound registry.
  Observed technical capability, profile confirmation, repository binding,
  adopter acceptance, and external ownership are distinct states. File
  presence alone never proves `adopter_accepted`; missing, malformed, stale, or
  foreign input remains unknown. MCP clients use `capability_show`.
- Repeated `observe`, `capability show`, top-level `status`, and single/all Work
  Item status calls do not write tracked repository bytes or observer caches.
- `work-item validate --repo <path> --id <id> [--json]` is a read-only unified
  Contract/Summary check for scenario coverage, stable acceptance evidence,
  intent alignment, and an optional final-dimensions receipt. `work-item
  controls --repo <path> --id <id> --input <json>` records only the explicitly
  supplied projection fields, including `evidenceClasses` and the
  identity-bound `decisionEvidence` review receipt; it cannot change lifecycle
  state, Contract facts, or verification receipts. `evidenceClasses` is the
  explicit mapping for each non-built-in Contract evidence class. Every class
  must name a regular, non-symlink repository file, its locator, verification
  state, and the file SHA-256, all bound to the current Contract digest. Missing,
  changed, malformed, or foreign evidence is rejected or reported stale; a
  scenario marked verified alone never satisfies a custom evidence class.
  An explicit `governanceProfile.evidenceClassStages` policy uses
  `{"schemaVersion":1,"classes":[{"class":"adopter","requiredFrom":"finish"}]}`
  to defer only named, declared custom classes; `requiredFrom:"verification"`
  and every unlisted class retain the execution prerequisite. Typed amendment
  adds the protected `evidence-class-stages` capability, so an older Runtime
  must reject this Contract. In `implementation_active` or `checkpointed`,
  omit unavailable finish-only members from `evidenceClasses`; do not supply
  empty evidence or `unverified` placeholders. Every supplied member still
  requires valid passed evidence and all original identity/file checks.
  Unknown states, terminal markers, `finish_ready`, finish, archive and close
  retain the complete requirement. Unverified scenarios remain visible and
  are not promoted by this declaration or by source verification.
  `record_governance_controls` is a Runtime-admitted write action for an active
  Work Item. If verified work still lacks required controls, status withholds
  `finish` and recommends recording the missing evidence; refresh status after
  the write to obtain the next action.
- `work-item recover --repo <path> --id <id> --input <receipt.json>` records an
  identity-bound `retry`, `successor`, or `supersede` decision. `supersede`
  requires an already-bound successor Work Item and archives the predecessor
  as an explicit historical `superseded` state without rewriting its original
  bytes. The receipt must bind the
  predecessor Contract, Summary, Outcome, and event digests when those records
  exist, plus the current Runtime identity. Existing receipts are preserved;
  later decisions use digest-suffixed files. A recovery receipt does not make
  verification green or silently rewrite the predecessor. A superseded
  predecessor is neither a current pass nor a current failure; its successor
  owns follow-up. Outcome and archive consumers revalidate every current
  candidate's regular-file/filename boundary, repository and current Runtime
  identity, predecessor digests, timestamp, decision shape, and successor
  Contract binding. Invalid or ambiguous candidates fail closed as
  `recovery_decision_invalid`; historical archive bytes and projections remain
  immutable.
  A retry whose predecessor digest no longer matches the fresh archived
  Contract/Summary/Outcome/Events is consumed history, so the static gate
  projects the real finalization path instead of inventing a recovered
  terminal state; matching blocked retries remain fail-closed recovery.
- `work-item reopen --repo <path> --id <id> --input <decision.json>` returns an archived Work Item that has not reached the default branch and has no provider Release to a correctable `checkpointed` state, then applies the audited `retry` recovery. The human decision binds the archive manifest digest, failure evidence (https URL or repository file), a `releaseTag`. The Runtime itself queries GitHub read-only (`gh api`) for the real default branch and its commit (which must equal the local `origin/<default>`), the Release for that tag (only HTTP 404 counts as absent) and the remote tag; the tag must peel to this Work Item's finish commit locally and on GitHub. A network, permission or any other query failure is unknown and stops the reopen, actor, authority, reason, resume condition and the executing Runtime. The archived bytes are copied verbatim to `.ai/work-items/archive-history/<id>/<sequence>/` and never overwritten; a receipt `.ai/decisions/<id>.reopen.<digest>.json` is added. Closed, retired, finalized, superseded or default-branch-merged archives are refused, no tag is touched, and prior verification stays stale until re-run. The trigger `required_runtime_repair` covers a newly found requirement or Runtime defect that must be repaired before the unreleased candidate ships: it needs a repository evidence file under `.ai/evidence/<id>` (at least 80 bytes) stating the requirement and its source, a URL alone is refused, and no delegation ever covers it.
- `work-item reopen-delegate --repo <path> --id <id> --input <delegation.json>` records one human delegation (actor, authority, reason, decidedAt, `releaseTag`, `triggers: [hosted_ci_failure]`, `maxReopens` 1-5, `expiresAt` within 14 days) as an immutable `<id>.reopen-delegation.<digest>.json`. It never covers scope amendments, tags, a Release or authority changes. `work-item reopen --repo <path> --id <id> --delegated` then decides under it without a hand-written file. The Runtime requires exactly one valid, unexpired delegation with an unused count, hosted CI executions for the HEAD commit that are all completed with at least one failure (a missing, unknown, in-progress or only-passing answer stops it), the archive committed at HEAD, and the same GitHub observations as a human decision. The receipt records the actor `runtime:delegated-reopen`, the delegation path and digest, the human delegator and the failing CI addresses. Without a valid delegation a human decision is still required.
- Only in a trusted host embedding a read-only CI observer (not the stock binary), call `work-item reopen --repo <path> --id <id> --task-caller <caller.json> --prepare-delegated <prepare.json>` with `targetIntent`. The approved target binds the provider instance and project, base branch, exact release tag, and required CI selector. Submit the returned `approvalPlan` through existing controls. Then call `--resume-prepared <resume.json>` with the same `targetIntent` and the exact UTF-8 `decisionBytes` returned by prepare. The same unchanged plan can be retried; an approval withdrawal or changed evidence blocks migration. An unconfigured or temporarily unavailable observer is not a CI failure. Neither case falls back to GitHub.
- `work-item scope-review --repo <path> --id <id>` records the plan review for an ordinary, additive scope amendment under the standing delegation, so the review no longer needs a hand-filled file. The delegation (`work-item reopen-delegate`) may carry a `scopeReview` grant: `allowedScopePatterns` (1-20 patterns; never `**`, `.ai/**`, `.github/**` or unsafe paths), `maxPathsPerAmendment` (1-20) and `maxReviews` (1-10); `triggers` may then be empty. The Runtime reviews only an amendment whose every change adds concrete paths inside the granted patterns (plus the capability declarations the Runtime itself adds), with a current non-red preflight and an unused count. Any other field, a glob, a path outside the grant or an out-of-scope overlap stays with a human. The review is recorded with the origin `runtime:delegated-scope-review`, the delegation path and digest and the human delegator; it is a review of the plan, never evidence that a check passed.
- `work-item revalidate-archived --repo <path> --id <predecessor> --successor <id>
  --reason <text> --actor <id> --authority-source <source>
  --resume-condition <text> [--evidence-ref <ref>] [--policy-ref <ref>]` is the
  first-class append-only path for a reviewed Contract amendment after archive.
  It verifies the current archive manifest, preserves and digest-binds the
  historical verification evidence, and creates a `not_ready` successor while
  the predecessor remains pending close. The successor must complete its own
  start, verification, archive, finalization, and explicit close before the
  predecessor can close. It never rewrites predecessor Contract, archive,
  Outcome, Events, or verification evidence; malformed, foreign, stale, or
  contradictory history fails closed.
- When the predecessor already has a valid provider PR finalization receipt
  from an older Runtime, a terminal Contract-amendment successor is also the
  supported cross-version close path. After the successor's current
  verification, finalization, and human close are bound, predecessor `close`
  records `historicalRevalidation` with `assurance=historical_low` and binds
  the old receipt's exact path, digest, and sequence. The old receipt bytes
  remain immutable and keep their provider/PR identity; they are never
  reclassified as `direct_merge_no_pr`. Without a resolved successor, or when
  any archive, Contract, evidence, receipt, or lineage binding is malformed,
  foreign, stale, or contradictory, the current Runtime identity check still
  fails closed.
- `profile propose --repo <path>` is read-only and reports a `candidate`/
  `proposed` amendment. It never applies a profile baseline change.
- `agent list --repo <path>` is read-only. `agent install` is the only normal
  adapter write and requires `--provider`; `auto` is accepted only when one
  unambiguous safe surface exists (an `AGENTS.md` surface selects Codex by
  default). `agent doctor --repo <path> --json` returns the strict
  state report and uses exit codes 0 (verified), 1 (degraded), 2 (configuration
  error), and 3 (human intervention). `repair` and `detach` fail closed when
  the managed section or ownership record changed. No command writes global
  Agent or MCP configuration.
- `preflight --contract` normally points to
  `.ai/work-items/active/<id>.contract.json` generated by `start`.
- `inspect`, `status`, `doctor`, and `work-item outcome` are read-only queries.
  `preflight` is an explicit governance write entry: it persists the evaluated
  decision/projection, reports paths it changed as `changedPaths`, and reports
  an empty list when identical inputs produce no write. It does not run
  verification or repair work.
- `work-item new` creates a `not_ready` skeleton. Running `preflight` on it is
  intentionally yellow with `reviewState: needs_human_confirmation`; fill the
  human fields and rerun preflight before checkpoint.
- `close --human-decision approved|confirmed|rejected` is a human decision
  record, not verification evidence. The Runtime accepts only the canonical
  tokens `approved`, `confirmed`, `rejected`, `superseded`, and
  `superseded_failed_delivery`; free-form explanation belongs in `--reason`.
  `approved` and an explicit `confirmed` decision are positive terminal
  choices; `rejected` never promotes a Work Item to Implemented, while the two
  superseded tokens are reserved for explicit historical or abandoned-delivery
  close paths.
- `evidence import --repo <path> --work-item <id> --metadata <metadata.json>
  --raw <provider-output>` verifies the strict `DelegatedEvidence` metadata
  against the exact raw-byte digest and writes a repository/Work Item-bound
  receipt under `.ai/evidence/external/`. `evidence list` revalidates those
  receipts; it does not turn expired or revoked provider claims into authority.
- `evidence policy --repo <path> --work-item <id> --classification <value>
  --persistence <value> --retention-days <n>|--expires-at <timestamp>
  --disposal-action <action>` binds a strict retention policy. `secret_prohibited`
  rejects `full_capture` and `redacted_capture`; `digest_only` omits raw command
  output; `no_persistence` fails closed when completion evidence would otherwise
  be written. `evidence purge-plan --repo <path>` emits a stable plan and never
  deletes evidence by itself.
- `audit export --repo <path>`: Displays the existing audit manifest or filtered page on stdout. This is not a managed transfer.
- `audit query --repo <path> [--work-item-id <id>] [--from <RFC3339>] [--to <RFC3339>]
  [--reported-model <model>] [--actor <actor>] [--event-type <type>]
  [--limit <1..100>] [--cursor <cursor>] [--display-timezone <IANA>]` emits a
  read-only typed page. Time bounds apply only to Runtime `recordedAt` (`from`
  inclusive, `to` exclusive); missing timestamps remain unknown. The defaults are 50 entries and UTC.
  For the next page, keep the same normalized filters, limit, and display time
  zone. A changed source snapshot returns `stale_cursor`; changed parameters
  on the same snapshot or a malformed cursor return `invalid_cursor`.
  `capability show --surface audit-query` describes the CLI/MCP parameters.
- Adding any query filter to `audit export` selects the same typed page and
  pagination behavior; no-filter export retains its schema-v1 manifest.
  Legacy `--output` requests are refused before reading audit data or writing a file because no verified destination is available. They never fall back to stdout.
  `capability show --surface audit-export`
- `audit cognitive-benefit --repo <path> [--binary <path>] [--check]` runs the
  fixed seven-case evaluation in Rust. `--check` is read-only with respect to
  evaluation artifacts; without it, the command writes the JSON report under
  `.ai/evidence/` and Markdown under `.ai/evidence/external/` in the selected
  repository. An explicit `--binary` must name an existing executable file;
  an invalid selection fails without falling back to another Runtime, building
  with Cargo, or writing evaluation artifacts. Missing files and Unix files
  without execute permission are rejected before evaluation; other launch
  failures are reported when the selected file is invoked. This is an
  intentional safety difference from the former Python evaluator's fallback;
  valid explicit binaries retain output parity. Python remains an oracle for
  parity tests, not the repository gate. No participant study or measured
  cognitive benefit is implied.
- Task Outcome reports are strict typed JSON projections. Every claim carries
  evidence references when available; an explicitly marked inference is not a
  verified fact. The event stream is append-only for a Work Item finish and is
  validated for repository/Work Item identity, ordering, safe detail content,
  and evidence-reference boundaries. Archive manifests bind the event stream
  and report JSON/Markdown digests; close receipts include the final report and
  its digest.
- For an auditable decision, add `--actor`, `--authority-source`, `--reason`,
  `--decided-at`, and optional repeated `--evidence-ref`, `--policy-ref`, and
  `--resume-condition`. The resulting `structuredDecision` is stored under
  `.ai/decisions/<id>.close.json`; the legacy flag remains explicit and is
  recorded with visible `legacy-cli` provenance.
- `compatibility --repo <path>` reports `COMPATIBLE`, `MIGRATION_REQUIRED`, or
  `INCOMPATIBLE` for the installed Runtime and attached repository schema.
  `migrate plan` is read-only. `migrate apply` refuses to write unless
  `--approved` is present and never rewrites Work Items, evidence, decisions,
  knowledge, or archive history.
- Once all attached protocol files exist, stateful governance commands require
  `COMPATIBLE`; `MIGRATION_REQUIRED` and `INCOMPATIBLE` fail closed before a
  new Work Item, lifecycle record, verification evidence, profile/adapter
  write, or governed MCP operation is created. Read-only diagnostics remain
  available for migration review.

## Pre-verification projection and failure recovery

[Read the workflow](command-workflows.md#pre-verification-projection-and-failure-recovery).

## Post-close documentation promotion

[Read the workflow](command-workflows.md#post-close-documentation-promotion).

## Contract/Summary control validation

[Read the workflow](command-workflows.md#contractsummary-control-validation).

## Runtime identity

[Read the workflow](command-workflows.md#runtime-identity).

## Release acceptance boundary

[Read the workflow](command-workflows.md#release-acceptance-boundary).

## Activation continuity and present-baseline recovery

[Read the workflow](command-workflows.md#activation-continuity-and-present-baseline-recovery).

## Complete initial plans and explicit delegated development review

[Read the rule](command-workflows.md#complete-initial-plans-and-explicit-delegated-development-review)

## Bounded task authorization

[Read the rule](agent-workflow-authorized-verification.md#bounded-task-authorization)

### Append-only batch authorization lifecycle

[Read the rule](command-workflows.md#append-only-batch-authorization-lifecycle)

### Explicit usage-source import

[Read the workflow (`work_item_usage_import`)](command-workflows.md#explicit-usage-source-import).
