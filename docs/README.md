---
author: Ray
title: "AI Cockpit Documentation"
description: "Reader-first documentation home for understanding, adopting, and operating AI Cockpit."
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - documentation_architecture
---

# AI Cockpit documentation

[日本語](README.ja.md) | [简体中文](README.zh-CN.md)

Choose the outcome you need. You do not need to read the documentation in order.

## Start here

Follow the [getting-started guide](getting-started/README.md) to set up the Runtime and one repository. If the Runtime is already installed, use the [short repository setup](getting-started/30-second-start.md).

## Canonical reader routes

The sections below are independent: [Capabilities](features/README.md) · [Operations](operations/README.md) · [Reference](reference/README.md)

The reference is a lookup, not a prerequisite.

## Choose a reader goal

| Task | What you will find |
| --- | --- |
| [Read the result and decide whether to act](reference/how-to-read-cockpit-status.md) | See what stopped, what is known, and who needs to act. |
| [Fix a blocked step](reference/troubleshooting.md) | Match the symptom to the next safe action. |
| [Share an Outcome](reference/outcome-report.md) | Explain the result, evidence, uncertainty, and next action. |
| [Start a governed task](getting-started/first-work-item.md) | Use the task walkthrough, not the capability summary. |
| [Coordinate parallel Work Items](reference/parallel-work-items.md) | Find scope, slot, and composition handoff boundaries. |
| [Find earlier implementation knowledge](reference/implementation-knowledge.md) | Query evidence-bound records and distinguish them from authorization. |
| [Connect an MCP client](capabilities.md#use-mcp) | Find the repository-bound start command and what the result means. |
| [Look up a setting](reference/configuration.md) | Check exact fields and defaults without rereading onboarding. |
| [Install a public release](getting-started/installation.md) | Use the install instructions for your platform. |
| [Verify a public download](getting-started/security-release-verification.md) | Check identity and integrity before trusting the artifact. |

## Technical references

- [Design philosophy](philosophy.md)
- [Architecture](architecture.md)
- [Repository Protocol v1](protocol/v1/specification.md)
- [Security and threat model](security/threat-model.md)
- [Report a vulnerability](security/vulnerability-reporting.md)
