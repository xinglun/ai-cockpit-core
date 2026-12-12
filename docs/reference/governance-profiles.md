---
author: Ray
title: Governance profiles
description: Work Item checkpoint policy and the boundary between verification, evidence, and authority.
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Governance profiles

[English](governance-profiles.md) · [简体中文](governance-profiles.zh-CN.md) · [日本語](governance-profiles.ja.md)

A Work Item can specify when checkpoint verification is required and which checks it must include. See [Contract fields](contract-fields.md) for the supported values of `checkpointPolicy`. This setting belongs to the Work Item. It does not select a development CI tier or trigger Release.

## Verification, evidence, and authority

- `VerificationTier` describes how strong verification must be. `EvidenceAssurance` describes who or what can vouch for the evidence. Neither grants permission to merge, publish, or change scope.
- Development CI selects checks by impact. Release independently runs all required checks on fresh evidence. See [CI and Release evidence](ci-release-evidence.md).
- The operation-time evaluator uses declared impact facts. It does not infer all callers or external consumers. If a delete, rename, or deprecation requires that evidence, add it to the Contract or leave the impact unknown for review. See [Reference parity](reference-parity.md).

Read [How to read Cockpit status](how-to-read-cockpit-status.md) to see when a person needs to act.
