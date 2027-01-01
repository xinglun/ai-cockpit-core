---
author: Ray
title: "Provider resource finalization"
description: "Route finalization when a work item has an explicitly bound external resource."
audience: [agent, maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Provider resource finalization

## Applicability

Use only for an external resource explicitly bound by the active Contract.

## Authoritative inputs

Match repository, Work Item, Contract, reviewed change, resource and Runtime
identities against status, action explanation, manifests, receipts and
declared acceptance and cleanup evidence. Provider state grants no authority.

## Operations

Follow the [close order](../../docs/reference/work-item-lifecycle-closure.md).
Perform only admitted cleanup or acceptance. Record the bound result through
Runtime and revalidate its receipt before close.

For a reviewed PR bound after archive, use Runtime `work-item finalize-plan`
with exact Contract, archive manifest, branch, worktree, provider and PR
identities. Runtime adds one digest-bound `.ai/decisions/*resource-context.json`
record and leaves the archived Contract and manifest unchanged. Repeating
the same handoff is idempotent. Runtime rejects a different identity.
This repair neither creates another Work Item nor authorizes cleanup.

## Success conditions

Require current accepted evidence for the exact resource. The Runtime's
finalization gate must accept the receipt and no provider cleanup may remain.
Report implementation, cleanup, projection and host visibility
separately, including any display limitation.

## Failure evidence

Retain response, URL or immutable ID, retry checkout, manifests, receipt
digest and Runtime rejection. Never hand-edit receipts or archives. Never
delete a branch, worktree, receipt or provider resource to clear a blocker.

## Continue or stop

Require fresh identity-bound admission. Stop on missing provider state,
failed delivery, stale or contradictory evidence or a required human decision.

## Reference

See [derived artifacts](../../docs/reference/derived-artifacts.md), [CI release
evidence](../../docs/reference/ci-release-evidence.md), and the [command
reference](../../docs/reference/commands.md).
