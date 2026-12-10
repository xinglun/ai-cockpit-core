---
author: AI Cockpit maintainers
title: "First Work Item"
description: "A complete Runtime-native walkthrough from authorized Contract to reviewed close."
audience:
  - adopter
  - contributor
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - cli_lifecycle
---

# First Work Item

Use one Work Item for one bounded change. For a team repository with a remote,
choose an actual tracked development branch when attaching the primary
checkout, for example `origin:main`, `origin:master`, or `origin:develop`.
Use `ai-cockpit attach --repo <clone> --list-development-bases` to see the
choices and `ai-cockpit attach --repo <clone> --development-base origin:develop`
to select one. Synchronize that tracking ref and start on a dedicated task
branch and worktree at its exact commit. See [Work Item lifecycle closure](../reference/work-item-lifecycle-closure.md)
for attachment defaults and the no-remote route. Give every repository command
an explicit `--repo`.

This walkthrough uses the ordinary route. If the Contract explicitly binds an
external resource, use the [resource-bound route](../reference/work-item-lifecycle-closure.md#resource-bound-route)
for the order of merge, acceptance, archive and close.

## Prepare the Contract and verify the change

Start with the actual human authorization, scope and acceptance criteria.
`start --prepare` records the Contract, runs preflight and creates the
checkpoint when no human decision is needed.

```bash
repo=/path/to/task-worktree
id=WI-990001-example
ai-cockpit start --prepare --repo "$repo" --id "$id" \
  --intent "Make the bounded example change." \
  --goal "Deliver the reviewed example." --scope 'docs/**' --out-of-scope 'src/**' \
  --risk normal --authority authorized \
  --acceptance "The example and declared checks pass." --required-evidence verification
```

Review the generated Contract and its source, scope, exclusions, acceptance
criteria, verification and authority. Check the recorded base revision and,
for a tracked development branch, the pinned remote and refs. Leave generated
Summary, evidence, Outcome, archive and decision records under Runtime control.

After the checkpoint, make the in-scope change and commit the intended source files locally. The material review uses committed files. Any staged, unstaged, or untracked changes outside `.ai/` prevent it from constructing the request. Leave generated Work Item records under Runtime control. To inspect the material and refresh preflight for this commit, run:

```bash
ai-cockpit work-item material-review plan --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --contract "$repo/.ai/work-items/active/$id.contract.json"
```

Check the paths, findings and unknowns in the read-only plan. Continue with the declared verification only when the current preflight admits `run_verification`. If it requires a decision, stop and follow the Runtime guidance.

```bash
ai-cockpit verify --repo "$repo" --work-item "$id" --command cargo --args test,--workspace --workers 1
ai-cockpit finish --repo "$repo" --id "$id"
```

Use the Contract's project command. Cargo is only an example. A Work Item is
**reviewable** when scope, a real change and basic checks are present. It is
**mergeable** only when the required verification, authorization and current
evidence pass. A draft PR or MR opens review. Verification, merge approval and
the Runtime's close decision each require their own evidence.

If preflight requires a human decision, show the Runtime review and ask only for
that decision. If it is `verification_pending`, collect the declared evidence;
the Runtime will preserve the remaining unknowns.

## Deliver the visible Outcome

Render the person-facing handoff as a separate visible message:

```bash
ai-cockpit work-item outcome --repo "$repo" --id "$id"
```

The delivered text begins with `Outcome: 🟢`, `Outcome: 🟡`, or `Outcome: 🔴`
and includes status, unknowns, evidence, human decision, and next action. Only a
current green Outcome can proceed. A JSON lookup or folded tool result is not
the handoff.

## Archive and deliver an ordinary change

```bash
ai-cockpit archive --repo "$repo" --id "$id"
```

1. Commit the archive bundle locally. When the Runtime admits close and the
   authorized person has made an explicit decision, [record it](#record-the-human-close-decision)
   and commit the resulting close record before pushing.
2. For team delivery with a remote, push the task branch and use the team's
   existing reviewed PR or MR to merge into the selected development branch. Follow the team's required checks.
   Declared hosted evidence must be collected through the applicable hosted
   check. For a repository with no remote, see the
   [ordinary local route](../reference/work-item-lifecycle-closure.md#ordinary-local-route).
3. Confirm that the exact task head was merged into the intended target and
   that the archive and close records reached it. Use the team's confirmed
   merge record for squash or rebase merges. After synchronizing the target,
   use the team's Git process to remove only the intended task worktree and
   local and remote task branches. Keep the worktree if it holds the only
   evidence or the merge is still unverified. Use a surviving checkout for
   repository commands after cleanup.

## Close work with an explicitly bound external resource

Follow the [resource-bound ordering and evidence requirements](../reference/work-item-lifecycle-closure.md#resource-bound-route).
After the required merge and acceptance, follow that route to archive,
synchronize the required base and complete the exact provider cleanup under the
accepted plan. Protect the branch until the required cleanup evidence can be
collected. From the surviving checkout, record the identity-bound observation
and verify the terminal receipt before recording the close decision.

```bash
repo=/path/to/synchronized-surviving-checkout
ai-cockpit work-item finalize --repo "$repo" --id "$id" --input /path/to/provider-receipt.json
ai-cockpit work-item finalize-verify --repo "$repo" --id "$id"
```

## Record the human close decision

Use the applicable route above to determine when to record close. Fill in the
actual person, policy, reason, current evidence and decision time. The example
shows an explicit approval.

```bash
decision_time=$(date -u +%Y-%m-%dT%H:%M:%SZ)
ai-cockpit close --repo "$repo" --id "$id" --human-decision approved --actor human:repository-owner --authority-source repository-review-policy --reason "Reviewed scope and current evidence support the close decision." --evidence-ref ".ai/evidence/WI-990001-example.verification.json" --policy-ref "repository-review-policy" --decided-at "$decision_time" --resume-condition none
```

## Interpreting completion evidence

Review verification and the human close decision as separate records. For
resource-bound work, also check the provider finalization record. Keep failed
or unknown transitions open with their evidence and recovery condition. Leave
existing records intact and keep undeclared user-visible benefits unknown.

[Standard adoption guide](standard-adoption-guide.md) | [中文](first-work-item.zh-CN.md) | [日本語](first-work-item.ja.md)
