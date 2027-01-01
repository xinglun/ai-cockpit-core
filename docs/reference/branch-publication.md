---
author: Ray
title: Publishing a Work Item branch
description: What the managed branch publication entry checks and what it cannot control.
audience: [maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Publishing a Work Item branch

**Current source boundary.** This describes the checked-in implementation, not your installed release or connected tools.

`ai-cockpit work-item publish-branch --repo <checkout> --id <work-item>` pushes the committed current branch once. The MCP tool `work_item_publish_branch` does the same and requires `apply=true`.

## What is checked at the push

- The Work Item is an ordinary (not delegated), active Work Item whose Contract is authorized and checkpointed, and no rule change is waiting for a decision.
- The current branch is not the development base, and every path changed since the merge base is inside the Contract scope.
- The current project rules at the development base allow publication to the configured destination. A repository whose development base never carried a rules file adds no restriction. If the file existed before and is gone, nothing is sent: turn rules off by publishing an empty rules file through the approved submission. The entry needs a recorded development base: first setup asks when the repository has several candidates, and `attach --development-base <remote>:<branch>` sets it otherwise. The remote must be a local path or canonical SSH; HTTPS is not supported by this entry. A shallow history that cannot settle this also sends nothing. This does not detect rewritten remote history or a changed development base or remote.
- The exact commit, rules and destination are observed again immediately before sending. The push is a lease-protected fast-forward to a local or canonical SSH remote, using no repository hooks or configuration.

The result is `refused` (nothing sent), `awaiting_approval`, `published`, or `unconfirmed`. The shipped entries have no synchronized session. An ordinary Contract uses the same current rules as managed branch publication. If the Contract changes, repeat preflight and checkpoint it again. After an unconfirmed send, read back the remote without resending. Running the command again can send if the remote tip differs and the checks pass.

Before sending, the entry records the intended publication under `.ai/evidence/publications/`; if it cannot, nothing is sent. The outcome of each attempt is added afterwards, and `ai-cockpit audit query` lists the attempts and recorded decisions. An attempt without an outcome may or may not have reached the remote. These are local records, not proof from the remote.

## When a rule requires review

The Agent stops and shows the request to the responsible person, who records `work-item branch-publication-decision` with `--request`, `--human-decision approve_branch_publication` or `reject_branch_publication`, `--actor`, `--authority-source` and `--reason`. MCP cannot record it. A decision covers one commit, destination and rule set; a new commit needs a new decision.

## Assurance

The check applies only to pushes made through this entry. Anyone holding the Git credentials, an Agent included, can push directly or record a decision: the report says `otherRemoteAccess:not_controlled`, `approval:self_declared` and `independentApprovalVerified:false`. Restricting the remote itself is the hosting service's job.

## Declaring publication as the deliverable

A Work Item started with `--deliverable project_operation:publish_branch`
needs the project capability declaration to list that operation. Its Contract
is then reviewed against the same current rules this entry enforces: a denying
rule refuses it at start and preflight, while a review requirement is decided
later on the exact commit.
