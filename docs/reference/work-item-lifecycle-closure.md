---
author: Ray
title: Work Item lifecycle closure
description: Safely close a reviewed Work Item after archive, merge, and exact cleanup.
audience: [adopter, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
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

The Runtime checks the current active Summary state when running checkpoint or
finish. The state alone grants no authority: each operation validates its
required authorization and evidence before writing the next state.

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
Runtime does not push, merge, or delete remote branches. A missing remote-tracking ref does
not prove the remote branch is deleted. `work-item ordinary-cleanup` can record
whether the bound local branch and worktree were removed. The receipt covers
those local observations only. After a separately approved cleanup, the
operator or its authorized runner can resume the same local binding with
`work-item ordinary-cleanup --repo <primary> --id <id> --apply-binding <digest>`.
Use the binding digest from the ordinary cleanup observation. The command
requires the exact archive and close evidence and the bound revision on the
primary development base. It checks whether the worktree still exists before
removing it without force, then deletes only the exact bound local branch
revision. A changed identity or a worktree with local files is kept and
reported. Resuming the same binding after interruption observes the remaining
resources instead of repeating completed operations. The command does not
delete remote branches or handle provider-bound Work Items. For a GitLab MR,
rely on the team's GitLab
records for review, merge and remote branch deletion.

During a successful prepared start, AI Cockpit can also record an already-absent ordinary
local branch and worktree. The original closed Work Item must still authorize recording,
its exact close must be on the development base, and Git must confirm that both bound
resources are absent. A busy, uncertain, or partial result neither writes a successful
receipt nor blocks the new Work Item. This observation never deletes resources. The
automatic receipt identifies its origin as `observed_already_absent`; older receipts
without that field are unchanged.

## Resource-bound route

Rule ID: `work-item.resource-finalization`

After a Work Item successfully reaches `checkpointed`, the shared CLI and MCP
start path checks unresolved cleanup from this repository's primary worktree.
This cleanup recheck is not triggered by draft or rejected starts. A successful
start without preparation or a successful explicit CLI checkpoint may schedule
a separate local discovery-index refresh. That refresh neither contacts a
remote nor deletes resources. Parallel starts in one
repository, including linked worktrees, share a nonblocking scan lock; work
continues if another scan is running or an old Work Item is busy. Each scan
selects one rotating page of up to eight archived items before evaluating
their status. An exhausted scan budget leaves remaining items for another
successful start. At most one read-only Git probe uses the remaining budget,
the verified configuration endpoint and the exact independently bound remote
ref. When the old Work Item requires a caller, CLI `--task-caller` or MCP
`taskCaller` must match that item's current policy; a new Work Item grants no
authority over an older one. The probe records its pending state before network
access and never grants deletion authority. Access uncertainty and
unadvertised refs remain unconfirmed until a trusted finalization receipt. The CLI and MCP status views can display
the previous observation as `lastRemoteCleanupObservation` if it still matches
the archived identity. Reading status never contacts a remote or retries cleanup.

In a prepared start, `cleanupRecheck.items[].localObservationReason` can report
`awaiting_retained_receipt` when the original Work Item's first exact `Retained`
receipt is missing, or `local_binding_blocked` when the local binding cannot be
verified. In either case, the Runtime has not checked that Work Item's remote
and does not automatically close it or delete resources. Read the original
Work Item's status and use only a native action it currently offers, subject
to that action's authorization checks.

`work-item finalize-verify` revalidates stored evidence without a network query by
default. With `--observe-remote`, it can additionally read the Git advertisement
for an independently bound remote branch. The observation does not authorize
or prove deletion. A server may hide an existing branch, so `not_advertised`
is not a completed cleanup. Older receipts that bind only one branch do not
provide an independent remote target.

```text
resource-bound:
verify → finish → push → reviewed PR and hosted checks → merge
→ declared acceptance evidence → archive → synchronize the bound target
→ perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close → clean closure/control context
```

After merge and declared acceptance, an authorized operator performs the exact
provider cleanup under the accepted plan. The Runtime does not delete the
branch or worktree: `finalize` records the observed identity-bound receipt,
then `finalize-verify` validates it before close. A missing receipt does not authorize a resource-bound close. Run the
repository-bound close command only after that verification succeeds. `close`
validates and records the terminal human decision; it does not delete the Work
Item branch or worktree. A provider must not auto-delete the branch to bypass
this proof. Synchronize the development base bound by the Contract before resource
finalization. Do not substitute the provider default if a different base is bound. Any cleanup after close is limited to the
closure/control context and readiness checks.

`ready_on_base` means the invoking checkout passes the readiness checks at the
synchronized base selected by Runtime. `closed_but_current_worktree_detached` means closure succeeded
but another verified worktree owns the base; continue from that printed base
worktree instead of treating the detached checkout as ready.


### Cleanup authority

An authorized operator checks the exact merged PR, head, dirty state and protections before removing resources under the accepted plan. Silent branch deletion is forbidden. `finalize-plan` binds the exact branch, worktree, provider review, merged head, remote, target and intended cleanup without modifying resources. `finalize` records cleanup evidence; `finalize-verify` revalidates the bound evidence and local postconditions. Provider facts are delegated evidence; bound-target synchronization and clean-worktree readiness are checked separately. Missing, foreign or incomplete evidence remains `unknown`, not permission.

### Human decision when only cleanup remains

`retained` is not cleanup success. When verification returns the supported exact retained route (review merged, branch still present and a verified head digest), the Runtime may request a separate human `approved` or `confirmed` close with a recorded reason and the exact decision path cited as `decisionPath@headDigest`. An explicit retention decision records the owner, reason, scope and review/expiry condition. Existing supported historical retained routes are separate. This exception does not waive verification, merge or authorization, does not grant deletion authority, and never automatically closes the Work Item. A verified `abandoned` unmerged delivery remains a terminal failure, not a merge success.

### Finalization receipt chain

Finalization evidence is append-only. The canonical `<id>.finalize.json` is the immutable chain root; later provider observations use `<id>.finalize.<digest>.json` and bind the predecessor digest and sequence. The archived Contract freezes its `baseRevision`. A provider PR receipt keeps `pullRequest.baseRevision` as the actual comparison base; legacy receipts without `contractBaseRevision` must still equal the Contract base, while new receipts may carry `contractBaseRevision` and must bind it to that immutable value. Rebase before archive requires a fresh active Contract binding and review; rebase after archive is prohibited and requires fail-closed recovery instead of rewriting either record. `finalize-verify` and `close` require one unique linear head. Stale predecessors, forks, malformed records, symlinks, missing or wrong Contract-base binding, and identity drift fail closed. A pre-merge blocked root advances through continuous merge-observation (`retained`) and cleanup (`deleted`) transitions. If committing the canonical governance receipt advances the PR head, only the first unmerged-to-merged observation may declare `governanceAppendRevision`: all PR, branch, and worktree heads must move together, and Git must prove the old head is its ancestor. That append range may add regular same-Work-Item finalization receipts and may carry an optional historical post-finalize evidence pair from the earlier route format at exactly `.ai/evidence/<id>/quality-route-post-finalize.json` and `.ai/evidence/<id>/repository-gates-post-finalize.json`. Every accepted path is an `A`-only Git change whose tree entry is a `100644` regular blob. The evidence files must have their fixed schemas and bind the archived Contract, PR base and bounded head, route receipt digest, manifest digest, the historical profile field, and passing required gates. The current route does not write this pair; current CI receipts stay on the [CI evidence path](ci-release-evidence.md). The historical pair is an observation, not authority, and the range must still contain a finalization receipt addition. An incomplete pair, another Work Item or filename, malformed or duplicate-key JSON, mismatched bindings, deletion, modification, rename, symlink, unrelated change, non-merge drift, or later head drift is rejected. Archive bytes are never rewritten. Cleanup retains the accepted head.

### Resume a hosted handoff after a restart

Rule ID: `work-item.hosted-handoff`

For a verified, finished Work Item with an explicit hosted resource context, register the reviewed head in the original worktree before using the team's normal PR or MR merge flow:

```text
ai-cockpit work-item hosted-handoff-register --repo <original-worktree> --id <work-item>
```

MCP uses `work_item_hosted_handoff_register` with the same Work Item. The Runtime checks that the open review matches the verified source revision and configured target. This writes a private local hint, not a merge receipt or permission to merge. After a later prepared Work Item start, it can find the registered original item even before archive. It suggests resuming at the existing archive gate only when the platform reports the exact review merged and Git confirms its landing on the tracked target. If the latest host probe is unavailable, keep any previously confirmed landing for the same binding and check it again against the exact Git tracking ref. `latestProbe` reports the probe result separately. An unsynchronized or rewritten target stays unconfirmed, and a rejected provider response cannot establish landing. The check never merges, closes, or deletes resources, and source-only publication does not close a private Work Item.

### Explicit lifecycle layout evidence

Rule ID: `work-item.lifecycle-layout`

Schema-v3 resource finalization uses `postMergeSync.lifecycleLayout` (`separate` or `combined`) and `postMergeSync.documentation` (`projected` or `absent`). Schema-v1 and schema-v2 retain their original rules. `combined` binds one real parent-to-commit finish/archive transition; it never invents an intermediate commit. The Runtime validates the canonical Summary, Outcome, reports, events, archive manifest and verification bindings together. Frozen reports may retain historical active paths. Existing verification and failed attempts keep their original bytes and Runtime identity; newly added attempts require execution bindings.

The source PR identity remains immutable. The sync PR binds its actual base, head and merge; its base must contain the source merge. Runtime proves the conflict-free Git merge result, rejecting conflicts and additional merge content instead of assuming the merge tree equals the sync head tree. Only this Work Item's lifecycle artifacts and required documentation may change on the sync branch.

`absent` is explicit evidence, not a documentation waiver: the source head, lifecycle parent, archive, sync base/head and merge must have no Work Item page, parity entry or active documentation reference, and the Contract must permit that absence. Historical evidence and report references remain valid. Provider identity, freshness and ambiguity checks, a surviving control checkout in the same Git common directory, Retained → Deleted is required for a cleanup-success claim; the human retention boundary above remains separate.

### Managed release-tag transition ordering

Rule ID: `work-item.managed-release-tag`

Create the managed release tag only after merge and after committing the identity-bound pre-merge finalization receipt. Git must prove the recorded PR head is an ancestor of the tagged commit before source quality accepts `awaiting_merge_close`. Ordinary branches, unproven tags and malformed receipts are rejected. The tag does not close the Work Item or waive cleanup. After publication, use the published Runtime to continue the resource-bound route above.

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

### Record resource evidence and the actual Close decision

For a resource-bound Work Item, after the required merge, archive and synchronization, record the approved provider observation from a surviving checkout. Check the resulting receipt before proceeding to Close. This does not perform the external cleanup.

```bash
ai-cockpit work-item finalize --repo "$repo" --id "$id" --input "$provider_receipt"
ai-cockpit work-item finalize-verify --repo "$repo" --id "$id"
```

<a id="record-authorized-close"></a>

For either route, use the following only when the Runtime admits Close and the authorized person has actually made the decision. Set the variables from the real response, current evidence and applicable policy; never fill them from an example or a previous Work Item.

```bash
ai-cockpit close --repo "$repo" --id "$id" --human-decision "$actual_decision" \
  --actor "$actual_human_actor" --authority-source "$authority_source" \
  --reason "$actual_reason" --evidence-ref "$current_evidence" --policy-ref "$policy" \
  --decided-at "$actual_decision_time" --resume-condition "$resume_condition"
```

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
means the invoking checkout is ready at the synchronized base selected by Runtime;
`closed_but_current_worktree_detached` means closure succeeded elsewhere and
the printed base worktree must be used for the next Work Item.

## Maintainer contracts

Read this section in [Maintainer contracts](work-item-lifecycle-maintainer-contracts.md#maintainer-contracts).

### cockpit-cli / main

Read this section in [cockpit-cli / main](work-item-lifecycle-maintainer-contracts.md#cockpit-cli--main).

### cockpit-protocol / usage

Read this section in [cockpit-protocol / usage](work-item-lifecycle-maintainer-contracts.md#cockpit-protocol--usage).

### cockpit-repository / archived_reopen

Read this section in [cockpit-repository / archived_reopen](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--archived_reopen).

### cockpit-repository / audit_query

Read this section in [cockpit-repository / audit_query](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--audit_query).

### cockpit-repository / contract_amendment

Read this section in [cockpit-repository / contract_amendment](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--contract_amendment).

### cockpit-repository / historical_compatibility

Read this section in [cockpit-repository / historical_compatibility](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--historical_compatibility).

### cockpit-repository / legacy_closeout_source

Read this section in [cockpit-repository / legacy_closeout_source](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--legacy_closeout_source).

### cockpit-repository / lifecycle

Read this section in [cockpit-repository / lifecycle](work-item-lifecycle-transitions.md#cockpit-repository--lifecycle).

### cockpit-repository / observation_ledger

Read this section in [cockpit-repository / observation_ledger](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--observation_ledger).

### cockpit-repository / resource_lifecycle

Read this section in [cockpit-repository / resource_lifecycle](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--resource_lifecycle).

### cockpit-repository / usage

Read this section in [cockpit-repository / usage](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--usage).

### cockpit-repository / usage_import

Read this section in [cockpit-repository / usage_import](work-item-lifecycle-maintainer-contracts.md#cockpit-repository--usage_import).

### Reopen and prepared verification

Read this section in [Reopen and prepared verification](work-item-lifecycle-maintainer-contracts.md#reopen-and-prepared-verification).
