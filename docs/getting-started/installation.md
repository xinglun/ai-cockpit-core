---
author: Ray
title: "Install AI Cockpit"
description: "Install and verify the shared Runtime without attaching a repository implicitly."
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
---

# Install AI Cockpit

AI Cockpit is installed once as a shared Runtime, not copied into each project.

Check the installation status for [macOS](../release/installation-examples.md#macos-installation-apple-silicon-and-intel), [Linux](../release/installation-examples.md#linux-gnu-installation-arm64-and-x86_64), or [Windows](../release/installation-examples.md#windows-x86_64-installation). If the installation is not available for your platform yet, wait; do not continue to repository setup.

Confirm the installed executable separately:

```bash
ai-cockpit --version
```

Installation alone does not create `.ai/`, choose project quality commands,
install an Agent adapter, prove hosted CI, or make a repository production
ready. Those are separate, reviewable repository actions.

Set up the repository separately after installing. Use `inspect`, `attach`, and `doctor` to check and connect that repository. Installation does not approve any work.

After installation, use the read-only-first route:

```bash
repo=/path/to/repository
ai-cockpit inspect --repo "$repo"
ai-cockpit attach --repo "$repo"
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
```

Review all reported facts. Then continue with [First calibration](first-calibration.md)
and [Adopter configuration](adopter-configuration.md). A private mirror or
local source checkout is not public Release evidence; see
[Strict installation security](installation-security.md).

[Getting started](README.md) | [中文](installation.zh-CN.md) | [日本語](installation.ja.md)
