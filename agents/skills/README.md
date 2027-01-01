---
author: Ray
title: "AI Cockpit task guide index"
description: "Help an agent select the guide that matches the work and its authorization."
audience: [agent, maintainer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# AI Cockpit task guide index

Read `ai-cockpit status --repo <repository>` first. Follow its current
`guideId`, blockers, freshness, safe actions and human-decision requirement.

| Guide ID | Load only for | Check with status |
| --- | --- | --- |
| [`ordinary-work-item`](ordinary-work-item.md) | Routine work, verification, archive, local cleanup, amendments or drift | Contract and snapshot |
| [`verification-failure-recovery`](verification-failure-recovery.md) | Failed, timed-out, stale or invalid verification | Failed check and evidence identity |
| [`provider-resource-finalization`](provider-resource-finalization.md) | Contract-bound external resource | Resource identity and action explanation |
| [`release-upgrade-acceptance`](release-upgrade-acceptance.md) | Explicit Contract authorization for acceptance | Immutable artifact identity |

## Selection rules

Re-query after Contract or snapshot changes. Guides explain admitted actions.
Neither the index nor the guides determine repository state, grant authority
or maintain an independent action allow-list.
Missing or localized text cannot change admission. Runtime, schema, CLI and
capability metadata define the protocol. See [reference](../../docs/reference/README.md).
