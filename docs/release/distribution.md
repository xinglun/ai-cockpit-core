---
author: Ray
title: "Release and Distribution"
description: "Choose, verify and install an existing public package for your operating system and CPU."
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# Release and Distribution

Use [the installation guide](../getting-started/installation.md) to check whether a verified public package is available for your system. If none is available, stop; there is nothing to install yet.

## Version-matched installation examples

Read this section in [Version-matched installation examples](installation-examples.md#version-matched-installation-examples).

### Linux GNU installation (ARM64 and x86_64)

Read this section in [Linux GNU installation (ARM64 and x86_64)](installation-examples.md#linux-gnu-installation-arm64-and-x86_64).

### Windows x86_64 installation

Read this section in [Windows x86_64 installation](installation-examples.md#windows-x86_64-installation).

### Primary macOS installation

[Install on macOS](installation-examples.md#macos-installation-apple-silicon-and-intel).

### Verify a Release asset

A platform needs its own tested public installation before an instruction can be shown to users. Neither an uploaded asset nor a tag by itself proves installation.

### Rollback

For rollback, download a named prior Release archive and verify its manifest and
digest before replacing the installed binary manually. The unversioned Homebrew
Formula tracks the current release; it is not a rollback selector.

### MCP and repository attachment

Start the local MCP adapter from the installed runtime with an explicit repository:

```bash
ai-cockpit mcp --repo /path/to/attached-repository
```

Installation and repository attachment are separate operations. Attach only
after reviewing the target Work Item:

```bash
ai-cockpit attach --repo /path/to/repository
```

For a person-facing MCP result, call `work_item_outcome` with an explicit
`workItemId` and optional `language`. Its text content is the same human
handoff as the CLI; `work_item_get` remains a raw machine lookup.

An illustrative MCP client configuration is:

```json
{
  "mcpServers": {
    "ai-cockpit": {
      "command": "ai-cockpit",
      "args": ["mcp", "--repo", "/path/to/attached-repository"]
    }
  }
}
```

Client configuration keys vary; the important contract is the installed binary,
the `mcp` subcommand, and an explicit repository path. Installation itself
does not attach or mutate a repository.

<details>
<summary>Moved release reference</summary>

<a name="maintainer-procedures"></a>
<a name="publishing-a-candidate"></a>
<a name="source-only-publication"></a>
<a name="artifact-bound-sbom-policy-for-later-candidates"></a>
<a name="work-item-governed-dispatch"></a>
<a name="candidate-preflight-before-the-tag"></a>
<a name="post-release-adopter-acceptance"></a>
<a name="n-1-schema-migration-acceptance"></a>

[Publication maintenance moved to a separate guide.](maintainer-publication.md#source-only-publication)

</details>
