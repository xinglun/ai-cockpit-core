---
author: Ray
title: Repository workflow
description: The repository-scoped Work Item, review, archive, and cleanup workflow.
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_workflow
---

# Repository workflow

[English](repository-workflow.md) · [简体中文](repository-workflow.zh-CN.md) · [日本語](repository-workflow.ja.md)

AI Cockpit uses one Work Item, one dedicated branch/worktree, and one reviewed
Pull Request for a bounded change. The installed Runtime is shared by
machines, but Contract, evidence, and repository identity are request-scoped.

## Start to review

Agents may use `start --prepare --deliverable repository_work --source <reference>` to append source
references, persist preflight, and create exactly one before-edit checkpoint in
one operation when no blocker or human-confirmation boundary exists. A
review-required or blocked result stops before editing; yellow
verification-pending is not passed verification. MCP `work_item_start` has the
same behavior.

Declare the requested deliverable before starting: use `--deliverable repository_work` for a change in this repository, or `--deliverable project_operation:<id>` for a declared project operation. In MCP, use the same value in `deliverable`. If the operation is unavailable or cannot be confirmed, stop before creating the Work Item. Do not substitute a different deliverable. Source references provide context, not permission. A project operation needs a declared capability mapping for the current repository and source snapshot; a missing or stale declaration is unconfirmed, not an approval. Deliverable admission does not grant the actual operation: execution still needs whatever authority and host support that effect requires.

1. Use the development base admitted by the Runtime. A configured base takes
   precedence and must resolve to its exact local tracking commit; it does not
   fall back to another branch. If no base is configured, use the unambiguous
   discovered base. Only a repository with neither remotes nor remote-tracking
   refs can use the primary checkout's named, committed local branch. Start
   checks local Git refs without fetching. See [Work Item lifecycle
   closure](work-item-lifecycle-closure.md) for the supported routes.
2. Use a dedicated linked worktree and task branch at that exact revision,
   unless the local-only primary checkout is eligible to work in place.
3. Run `ai-cockpit start --repo <worktree> --deliverable repository_work --id <id> --intent <text> --goal <text>`
   with explicit scope, out-of-scope boundaries, authority, acceptance, and
   required evidence.
4. Run preflight and checkpoint. A yellow or red result is a visible review
   condition; it is not permission to edit or finish.
5. Change only the declared scope. Record verification with explicit argv and
   the same `--repo`, then run `finish` and `archive`.
6. When the delivery route uses hosted review, follow the team's PR or MR
   process for the bound target and wait for required checks. Do not substitute
   a local merge for required review.

### Finalization context is conditional

`resourceContext` is optional. `start` does not invent an external provider,
Pull Request, or release resource context. A Work Item with no such resource
can use the ordinary `finish → archive → close` lifecycle without provider
finalization evidence. When a provider, Pull Request, branch/worktree resource,
or other external resource applies, bind it with an explicit
`work-item finalize-plan` before verification/terminal steps. Both `pending`
and `pending:<stable-reference>` remain provisional sentinels and cannot
authorize `finish` or `archive`.

If an otherwise valid archive was created before that binding, the
Runtime-aware `finalize-plan` entrypoint may append one digest-bound resource
context handoff under `.ai/decisions/`. It validates the exact archived
Contract and archive manifest, leaves both immutable, and is idempotent for the
same context. It does not replace the Contract, create a successor, or
authorize provider cleanup; `finalize`, `finalize-verify`, and `close` remain
separate gates.

## Repository-wide serial boundary

Before writing a new Contract, the Runtime reads the active and archived
Contracts in the current checkout and picks up the pending worktree and branch
bindings recorded there. It also lists Git worktrees, but that list does not
mean Contracts in other checkouts are read. The new item is blocked when the
existing start check finds that the current worktree or branch conflicts with
a binding recorded for another Work Item. A recorded binding, including a
historical one, does not by itself prove that the resource is actually in use.
An active Work Item without such a binding is reported as a warning; in the
synthetic CLI runs behind this description it did not block an unrelated item.
Other existing start checks still apply. A replacement does not silently
terminate its predecessor; use an explicit recovery/supersede decision and
preserve the predecessor bytes. MCP, remote-backed repositories and stages
after checkpoint were not verified.

## Merge, close, and cleanup

The delivery order depends on whether the Contract declares an external
resource:

```text
resource-bound:
admitted base → task branch/worktree → start
→ finalize-plan → preflight → before-edit checkpoint → implement → verify → finish
→ reviewed PR → merge
→ any Contract-declared hosted, candidate, release, or public-artifact evidence
→ archive → synchronize the bound target → perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close
→ clean closure/control context

no external resource:
admitted base → task branch/worktree → start
→ preflight → before-edit checkpoint → implement → verify → finish → archive → close
→ reviewed PR/MR and merge, when applicable
→ synchronize the bound base and clean the exact task branch/worktree, when applicable
```

Do not delete a resource-bound branch before its PR is merged, and do not let
provider-side auto-delete bypass finalization. For resource-bound work, an
authorized operator performs the exact planned provider cleanup after merge
and required acceptance; `finalize` records that observed identity-bound
receipt, and the Runtime does not delete branches or worktrees.
`finalize-verify` validates the receipt before `close`, which records the
terminal decision without deleting resources.
After `close`, clean only the closure/control context. The no-resource route
closes first. When applicable, confirm reviewed delivery and synchronize
the bound base before removing its exact implementation branch/worktree. Then record the result with
`ai-cockpit work-item ordinary-cleanup --repo <repository> --id <work-item>`.
To declare `ready_on_base`, require a
structured human decision, archived evidence, a synchronized bound base
where applicable, and clean worktrees. `finish` establishes source-verification
readiness; when the Contract declares later hosted, candidate, release, or
public-artifact evidence, those stages must complete before `archive` evaluates
its strict completion boundary. A resource-bound Work Item additionally
requires the merged PR identity and a deleted finalization receipt. A verified
historical shared-worktree or direct-merge receipt may use the narrow retained
exception with historical_low assurance and explicit repository-bound Git
facts; it never applies to new Work Items or upgrades historical evidence. Any
failed postcondition remains visible and fail-closed.

Immediately after close, synchronize the documentation projection:

```sh
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repository> --check-all
```

If the check reports stale documentation, create a narrow documentation-
promotion Work Item, run the helper, and rerun the check before claiming
`ready_on_base`. The helper updates reader-facing status/parity only; it does
not rewrite Contract, evidence, archive, or decision history.

A documentation-promotion Work Item that declares an exact docs-only scope,
including its own three language pages and the three parity ledgers, is a
bounded self-projection boundary. After that Work Item is closed, `--check-all`
still validates its immutable terminal evidence but accepts its own
pre-archive `In progress → Implemented after verified close` projection; it
must not create another successor just to rewrite itself. Mixed, wildcard, or
malformed scopes do not receive this exception and remain fail-closed.

## Recovery and adoption

Recovery is append-only and identity-bound. A changed snapshot, stale receipt,
or provider conflict must be recorded as a retry, successor, or supersede
decision; old evidence is not edited to make a later state green. Installation,
upgrade, adapter setup, and historical finalization recovery are separate
repository operations and use an immutable public Release where applicable.
`work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>` is
the only compatibility path for an immutable legacy finalization: it binds the
predecessor digest, repository/Work Item/Contract base, current Runtime, actor,
authority, reason, and timestamp without editing the predecessor. No command
selects a process-wide current project, and no provider-global Agent or MCP
configuration is modified.

New Runtime-created successors must carry the exact predecessor Work Item,
Contract digest, recovery path, and repository bindings. For a historical
successor created before those Contract fields existed, Runtime permits a
narrow compatibility path only when the recovery receipt itself binds the
predecessor and successor and the successor has a verified archive, strict
verification evidence, and a confirmed close decision. The resulting
append-only recovery receipt is marked `successorBindingMode:
legacy_terminal_evidence`; missing, foreign, stale, malformed, symlinked, or
incomplete evidence remains `recovery_decision_invalid` and cannot authorize a
transition. This compatibility projection never turns an unfinished successor
green and never rewrites predecessor bytes.

The entry gate has one narrow recovery exception: an active successor whose
Contract names a predecessor is eligible only after the Runtime validates the
unique repository-bound recovery receipt. That receipt may authorize the
successor's relation to its predecessor, and a separately manifest-verified
historical scope may be skipped only when a deterministic filename-suffix
proof establishes disjointness. Ordinary Work Items still fail closed on an
unknown scope relation. Missing, malformed, foreign, stale, symlinked, or
digest-mismatched evidence never qualifies for this exception.

A predecessor has one selected successor lineage. After a valid `successor`
receipt exists, another `successor` decision for a different Work Item is
rejected with the stable `recovery_decision_invalid:competing_successor`
boundary. Continue or explicitly `supersede` the selected lineage instead;
never leave competing successors for a human to resolve from filenames. This
rule makes recovery graphs deterministic and keeps every predecessor's
terminal decision auditable without rewriting its historical bytes.

When a reviewed repair legitimately changes an archived Contract, use
`work-item revalidate-archived` to record a
`contract_amendment_revalidation` successor decision. It binds the current
archive manifest and Contract digest while retaining the historical Contract
and verification-evidence digests, creates a `not_ready` successor scaffold,
and keeps the predecessor pending until that successor reaches a verified,
finalized, human-closed terminal record. Predecessor bytes are never rewritten,
and invalid historical evidence cannot create the successor.

When an archived predecessor contains an older successor attempt whose target
was never bound, or whose `legacy_terminal_evidence` marker conflicts with a
newer strictly predecessor-bound successor Contract, a newer valid `supersede`
receipt may resolve that historical residue. Runtime only treats the older
record as historical when the newer receipt is valid and wins by its recorded
decision time. This exception recognizes only the deterministic legacy-marker
compatibility error; malformed, foreign, tampered, or newer-invalid records
remain fail-closed. No Contract, Summary, Outcome, Events, Evidence, or
recovery receipt bytes are rewritten.

Repository readiness applies the same boundary to the entry gate. An archived
predecessor remains `pending close` until its recovery receipt is valid and its
selected successor has an archived, manifest-verified terminal record with
repository-bound Contract, Summary, verified Outcome, and confirmed close
decision. A missing, stale, foreign, malformed, symlinked, or still-open
successor does not suppress the blocker. This prevents one completed recovery
lineage from globally deadlocking the repository while ensuring an unproven
successor cannot make historical debt disappear.

This is a semantic Rust-native workflow. The reference source's `make`
commands, Python modules, and generated history are comparison material, not
commands or Runtime authority in this repository.
