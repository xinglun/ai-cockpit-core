---
author: Ray
title: "Reference"
description: "User-facing command, configuration, and recovery references."
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - reference_index
---

# Reference

Look up an exact command, rule, or evidence boundary here. If you are not sure what to look up, start at the task map.

## Commands and configuration

- [Command reference](commands.md) — command groups, required bindings, and output behavior.
- [Configuration reference](configuration.md) — `.ai/cockpit.toml`, profiles, and generated records.
- [Governance profiles](governance-profiles.md) — proportional Light/Standard/Strict routing and its assurance boundary.
- [Work Item style guide](work-item-style-guide.md) — human-owned intent, scope, acceptance, and executable verification guidance.
- [Agent workflow and review boundaries](agent-workflow.md) — inherited Work Item, Outcome, release, and safety rules.

## Results, troubleshooting, and evidence

- [How to read Cockpit status](how-to-read-cockpit-status.md) — a person-facing reading order for colors, evidence, and next actions.
- [Troubleshooting and recovery](troubleshooting.md) — stop states and the next safe action.
- [Human-facing Outcome](outcome-report.md) — the readable result, risks, evidence, and next action.
- [Work Item lifecycle closure](work-item-lifecycle-closure.md) — reviewed merge, archive, exact cleanup, and recovery.
- [Verification route](verification-route.md) — typed stages, orthogonal tier/assurance, planning, receipts, and CI boundary.
- [Implementation knowledge](implementation-knowledge.md) — deterministic, evidence-bound records and query limits.
- [Verification evidence reuse runtime](verification-evidence-reuse-runtime.md) — bounded planning, protected nodes, and identity-bound receipts.
- [Verification evidence reuse decision](verification-evidence-reuse.md) — freshness bindings, invalidation, and measurable call-count reduction.
- [Verification fixture boundary](verification-fixture-boundary.md) — isolated local fixtures and their evidence limits.
- [Parallel Work Items: scope, slots, and handoff](parallel-work-items.md)
- [Cross-WI coordination: commands and write boundaries](cross-wi-coordination.md)

## Supported project examples

- [C# stack adaptation](csharp-adaptation.md) — Rust-native C#/.NET adopter mapping with an explicit installation boundary.
- [Android fixture adaptation](android-fixture-adaptation.md) — file-by-file Rust-native Android fixture mapping with an explicit installation boundary.
- [Flutter fixture adaptation](flutter-fixture-adaptation.md) — file-by-file Rust-native Flutter fixture mapping with an explicit installation boundary.
- [iOS Swift Package fixture adaptation](ios-swift-fixture-adaptation.md) — file-by-file Rust-native Swift Package mapping with an explicit installation boundary.
- [Python fixture adaptation](python-fixture-adaptation.md) — file-by-file Rust-native Python fixture mapping with an explicit installation boundary.
- [TypeScript web fixture adaptation](typescript-fixture-adaptation.md) — file-by-file Rust-native TypeScript/web fixture mapping with an explicit installation boundary.
- [Mixed-monorepo fixture adaptation](mixed-monorepo-fixture-adaptation.md) — file-by-file Rust-native boundary for a mixed Python/Node sample without copying its toolchains.

## Maintainer and audit references

This section is for maintainers and auditors, not a prerequisite for using the Runtime or installing a public release.

- [Release maintenance and distribution policy](../release/distribution.md)
- [CI and Release evidence](ci-release-evidence.md)
- [Collaboration invariant coverage](collaboration-invariant-coverage.md) — maps the ten collaboration-language invariants to existing automated test coverage, citing exact tests and stating remaining boundaries.
- [Collaboration language contract](collaboration-language-contract.md) — a cross-cutting map of communication moments (start, authorization, verification, block/recovery, merge, Outcome, hand-off) to existing Runtime facts.
- [Collaboration scenario matrix](collaboration-scenario-matrix.md) — a state/transition-derived matrix of collaboration scenarios, with observed, documented, and designed cases distinguished.
- [Input trust data flow](input-trust-dataflow.md) — provenance classification and fail-closed input handling.
- [Installed Runtime lifecycle](installed-lifecycle.md) — shared Runtime installation, attachment, upgrade, and rollback boundaries.
- [Instruction traceability](instruction-traceability.md) — source-path, Work Item, evidence, and closure links.
- [Work Item Intelligence integration boundary](wiii-v2-integration-audit.md) — read-only Rust projection and non-wire-compatibility boundary.
- [Performance measurement and baseline status](../performance/baseline.md) — how to measure the current Runtime and distinguish local observations from release evidence.
- [Japanese capability assessment boundary](japanese-capability-assessment.md) — evidence-bound multilingual coverage without a general fluency claim.
- [Final replacement acceptance](final-replacement-acceptance.md) — the reproducible conformance and no-copy boundary.
- [Repository Protocol v1](../protocol/v1/specification.md) — normative storage and receipt contract.
- [Reference parity record (maintainer comparison, not current instructions)](reference-parity.md)

[Documentation home](../README.md) | [日本語](README.ja.md) | [简体中文](README.zh-CN.md)
