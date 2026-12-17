---
author: Ray
title: "Operations"
description: "Operate, verify, recover, upgrade, and accept an AI Cockpit repository."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_operations
---

# Operations

## Find the next safe action

- [Read the current status](../reference/how-to-read-cockpit-status.md) to see what can continue.
- [Read the latest Outcome](../reference/outcome-report.md) to see whether a person needs to act.
- [Find a recovery step](../reference/troubleshooting.md) if you see a warning or a failed operation.
- Follow [Capabilities and boundaries](../capabilities.md) for the governed Work Item sequence and stop conditions.
- Use [Reference](../reference/README.md) for exact command and recovery details.
- To upgrade or roll back, use [Runtime upgrade](../reference/upgrade.md#runtime-upgrade). To check your installation, see [Verify a published package](../release/distribution.md).
- Use [Versioning](../architecture/versioning.md) to distinguish a shared Runtime upgrade from an explicit repository migration.
- Use [Performance acceptance](../../tests/performance/README.md) and [Adversarial validation](../security/adversarial-validation.md) for measured or negative evidence.
- If a report says an earlier resource is quarantined and its holder has not been shown to have stopped, see [who needs to act and what can continue](../reference/cross-wi-coordination.md#quarantined-legacy-resource-reservations).

Use a receipt for the exact public package and your platform to confirm public installation acceptance. Otherwise, acceptance is pending; a source build or smoke test is not the same check.

In MCP, use `work_item_outcome` to see what a person needs to do next. Use `work_item_get` only for raw Work Item data.

[Current route](../current/README.md) | [Getting started](../getting-started/README.md) |
[中文](README.zh-CN.md) | [日本語](README.ja.md)


## Single-case verification CI

After the workflow is present on main, the repository owner can run **Single-case verification (diagnostic only)** from Actions on main. Enter the complete commit SHA of a same-repository branch, then choose one native platform and one registered case. The job denies unregistered combinations and never substitutes another test or platform. Use it to investigate a red item without starting ordinary CI or Release. The verification artifact is diagnostic only and explicitly incomplete. A green case does not requalify the branch for merge or publication.

Linux cross-WI, Windows capacity/summary and macOS cache or RSS are individual test choices. Release-labeled checks verify a ZIP fixture, formula, source archive or predecessor logic; they do not build or upload an official installer or prove installation or upgrade. Use the unchanged independent Release procedure to publish.
