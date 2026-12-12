---
author: Ray
title: Governance profile and cost separation
description: How profile intensity, verification strength, assurance, and operation-specific escalation remain distinct.
audience:
  - contributor
  - maintainer
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Governance profile and cost separation

The impact plan determines which development CI checks execute; it is not an assurance claim or a cost target. The Release workflow independently reruns every required check. See [CI and Release evidence](ci-release-evidence.md).

Keep these dimensions separate:

- `VerificationTier` (`T0`–`T3`) describes verification strength.
- `EvidenceAssurance` (`SelfDeclared`, `RepositoryVerified`,
  `ProviderVerified`, `EnterpriseVerified`) describes evidence provenance.
- Cost observations describe measured work and are advisory only.

Requirements for verification strength and evidence provenance come from policy or a protected gate. If policy requires provider-verified evidence, a local run cannot stand in for it. Timing or caching cannot lower the required evidence or grant authority. Each adopter keeps its own repository context.
