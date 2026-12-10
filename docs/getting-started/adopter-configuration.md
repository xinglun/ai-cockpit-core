---
author: AI Cockpit maintainers
title: "Adopter configuration"
description: "Repository-owned review, security, recovery, profile, and CI decisions required for adoption."
audience:
  - adopter
  - security
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - adopter_onboarding
---

# Adopter configuration

AI Cockpit provides repository-local governance mechanics. It does not choose
the people, provider identities, security contacts, or organization policy for
an adopter. Complete this checklist in a separate, reviewed Work Item:

- protect the team's selected development branch and apply the repository's
  approved review policy to that target. See
  [development branch selection](../reference/work-item-lifecycle-closure.md#existing-remote-with-a-development-branch)
  for the attachment choice and the default when no selection is recorded.
- configure CODEOWNERS or an equivalent provider rule with the real owner;
- publish the repository's private vulnerability-reporting route, supported
  versions, response expectations, and disclosure policy in `SECURITY.md`;
- name the recovery and incident owner, including a safe stop/resume route;
- confirm the project quality command and its coverage boundary;
- configure hosted CI to run the repository-owned gates and retain provider
  evidence without placing secrets in Work Item records;
- document which identity, approval, signing, provenance, and retention claims
  remain external.

Use Runtime facts to inspect the repository, but do not treat them as provider
proof:

```bash
repo=/path/to/repository
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
ai-cockpit agent doctor --repo "$repo" --json
```

A green local result does not prove that branch protection or required reviews
are enabled. Missing or contradictory external evidence remains Unknown and
requires the responsible person or provider to resolve it.

[Standard adoption guide](standard-adoption-guide.md) | [中文](adopter-configuration.zh-CN.md) | [日本語](adopter-configuration.ja.md)

## Optional file-size policy
The repository owner can add this section to the primary checkout's `.ai/cockpit.toml` after attachment. Leave the section absent to disable the check. Limits are inclusive at the upper end of yellow: a file is red only above `red_bytes`.

```toml
[file_size]
red_action = "report_only"

[file_size.source]
yellow_bytes = 131072
red_bytes = 163840

[file_size.documentation]
yellow_bytes = 26215
red_bytes = 32768
```

Set `red_action = "block"` for a hard gate. Optionally set `debt_baseline` under `[file_size]` to the full object ID of the accepted baseline commit. An existing red file may remain only if its size does not increase at the same path and the comparison base still contains it as red. Do not move the baseline forward just to clear findings. A hard red lists the file, size, limit and green target; fix it and rerun verification in the same work item.
