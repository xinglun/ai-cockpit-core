---
author: Ray
title: "First Work Item"
description: "Run one authorized project change and show current evidence and next action."
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - cli_lifecycle
---

# Your first Work Item

**Goal:** Make one small, authorized change, run the project's agreed checks, and show a person the evidence and what should happen next. This local trial needs no separate backend, hosted CI, publication, or result approval. A local pass proves only what was checked.

- **Trying a first change?** Use an attached repository you may change and [have its owner confirm the exact project check](first-calibration.md). If you lack authorization, stop at inspection or leave a draft as described below.
- **Rolling out to the team?** Use the separate [adopter configuration](adopter-configuration.md) checklist for review policy, security and CI. Do not perform those operations as part of this trial.
- **Already holding a Work Item ID?** [Continue that Work Item](#continue-the-same-work-item). Do not open another just because the current one is paused or a command failed.

## 1. Agree on the work before editing

One Work Item is one change and its evidence. Write down why you are changing it, the smallest allowed paths, exclusions, how you will tell whether it worked, and the exact owner-approved check. The Runtime saves that agreement as a Contract; you do not have to write one by hand. Also agree who can make a decision if the Runtime asks. If the work is bound to a team development branch, use that actual tracked base and a dedicated task branch and worktree. Use the [checkout and base rules](../reference/work-item-lifecycle-closure.md) for remote and local-only repositories; never invent a remote. Pass the same worktree explicitly to every command below.

If you need to store a draft while deciding, use `ai-cockpit work-item new --repo "$repo" --id "$id" --mode code`. It creates a **not ready** scaffold, not permission. If there is no draft, skip this. When the required decisions and facts are available, supply the real declaration to `start --prepare` for **the same ID in the same checkout**. For an already prepared Work Item, follow the current continuation instead of submitting a different start declaration.

The shell variables below stand for your agreed values. In particular, `project_check` is the full command the project owner approved, including its arguments. `authority` records the actual authorization state; setting it does not grant permission.

```bash
ai-cockpit start --prepare --repo "$repo" --id "$id" --deliverable repository_work \
  --intent "$intent" --goal "$goal" --scope "$allowed_paths" \
  --out-of-scope "$excluded_paths" --risk "$risk" --authority "$authority" \
  --acceptance "$acceptance" --verification "$project_check" \
  --required-evidence verification
```

Confirm the recorded Contract, base and check. Add another `--verification` only for another approved check. Project calibration does not fill this declaration for you: omitting the flag can choose a Rust default or leave no check. **Edit only after the Runtime records the before-edit checkpoint and admits implementation.** If preflight requests a decision or reports missing evidence, use the next section; do not treat a successful exit as permission.

<a id="continue-the-same-work-item"></a>

## 2. Continue the same Work Item: wait, ask, repair or resume

Start with the Runtime's current result or query the same Work Item:

```bash
ai-cockpit work-item status --repo "$repo" --id "$id"
```

| What you see | What to do next |
| --- | --- |
| A prepared start is paused, with a continuation | Keep the same ID. Resolve exactly what the current review requests, then follow its preflight/checkpoint continuation. Do not repeat `start`. |
| `verification_pending`, with no human decision requested | Collect only the declared evidence that the Runtime currently admits. Do not manufacture an approval or declare completion. |
| Another Work Item still owns a conflicting slot or execution | Wait and observe the named holder. If stop or ownership evidence is unknown, review the retained evidence instead of retrying, releasing another lease, or asking for a blanket approval. Unrelated work is separate. |
| A human decision is requested | Show the actual question, the evidence and the resume condition. Only the authorized person can decide; a review prompt, status color or tool success is not approval. |
| The agreed scope or check no longer matches | Stop before the out-of-scope edit or unapproved command. Keep the current ID for a permitted amendment; if holding a slot, first follow the [pause and exact lease release rule](../reference/parallel-work-items.md). Record the current approved change through `work-item amend --request`, using the current Contract digest. Do not hand-edit lifecycle evidence. Run fresh preflight and the affected checks; use only the new admitted actions and reacquire a slot if required. [Amendment fields and authority](../reference/contract-fields.md). |
| A step failed, or its effect is unknown | Preserve the evidence and check the same Work Item's status or Outcome. Fix the root cause in scope. Resume the failed boundary only if admitted; when the Runtime calls for explicit lifecycle recovery, use the current bound [recovery decision](../reference/command-workflows.md), not a blind rerun. If the material scope, authority or base really changes, ask the responsible person how to proceed; do not create an unbound successor. |

Agents use the same facts: query MCP `work_item_status` or the CLI for the exact ID. Surface the single decision actually needed, not a dump of tool JSON. See the [Agent workflow](../reference/agent-workflow.md) and [command and MCP reference](../reference/commands.md).

## 3. Verify what was declared and deliver the Outcome

Make the admitted in-scope change and commit the intended source files locally. Material review reads the commit: staged, unstaged or untracked changes outside `.ai/` prevent it from forming a request. Leave the generated records under Runtime control. Read the material plan and refresh preflight for this commit:

```bash
ai-cockpit work-item material-review plan --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --contract "$repo/.ai/work-items/active/$id.contract.json"
```

Check the paths, findings and unknowns. If preflight admits `run_verification`, run the **declared** checks: omit `--command` and `--args`. Use `--plan-only` first if you need to inspect the resolved plan without starting checks. Follow the result before advancing to `finish`.

```bash
ai-cockpit verify --repo "$repo" --work-item "$id"
```

```bash
ai-cockpit finish --repo "$repo" --id "$id"
ai-cockpit work-item outcome --repo "$repo" --id "$id" --language en
```

Deliver the rendered `Outcome: 🟢` / `Outcome: 🟡` / `Outcome: 🔴` as a separate visible message (or render via MCP `work_item_outcome`); raw JSON or a folded tool result is not a handoff. Say what was checked, what is still unknown, whether a person needs to act, and the next action. If `finish` fails, preserve its original error and show any Outcome it recorded. A green Outcome can reach only the next admitted boundary: **reviewable is not mergeable; passing is not approval or Close.**

## 4. Close only through the applicable route

A trial can end with a visible Outcome and an explicit pending decision. If ordinary work is to be delivered, use `ai-cockpit archive --repo "$repo" --id "$id"` only when admitted. Commit the archive and the [actual authorized person's Close record](../reference/work-item-lifecycle-closure.md#record-authorized-close) before pushing through the team's reviewed PR or MR. Do not turn a sample command into an approval, and do not infer a merge or cleanup from local checks.

Use the [ordinary local route](../reference/work-item-lifecycle-closure.md#ordinary-local-route) if there is no remote, or the [resource-bound route](../reference/work-item-lifecycle-closure.md#resource-bound-route) if the Contract explicitly binds external resources. Those routes own the ordering and evidence. Keep the only copy of any evidence intact.

[Getting started](README.md) | [中文](first-work-item.zh-CN.md) | [日本語](first-work-item.ja.md)
