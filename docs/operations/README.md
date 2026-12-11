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
