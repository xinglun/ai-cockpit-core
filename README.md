---
author: AI Cockpit maintainers
title: "AI Cockpit"
description: "Repository governance for AI coding agents: explicit scope, verification evidence, and auditable human decisions. Built in Rust with CLI and Model Context Protocol (MCP) interfaces."
audience:
  - adopter
  - contributor
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[中文](README.zh-CN.md) | [日本語](README.ja.md)

Repository governance for AI coding agents. AI Cockpit makes scope explicit, keeps verification evidence reviewable, and records human decisions separately. Built in Rust with a command-line interface and a local Model Context Protocol (MCP) adapter.

The sole current North Star is human-computer interaction (HCI): make the system understandable, controllable, explainable, and recoverable for the person using it. This does not promise zero errors. Calibrated human-agent trust is an outcome of those interactions, supported by evidence and explicit decisions.

## When an agent says “done”

Did the change stay within scope? Were required checks run against the current repository? Is approval still valid for the change being reviewed?

Before work begins, a human records a [Work Item Contract](docs/getting-started/first-work-item.md). It states the task, what the agent may change, how success is checked, and who can approve the result. Verification records evidence for those checks and the repository state. The human decision stays explicit and auditable; passing checks does not approve the work.

Each repository stores its own governance state in its `.ai/` directory.

For an ordinary repository-only change, `start --prepare` records the Contract and runs preflight, a readiness check for the repository and requested work. When no human decision is required, it saves a checkpoint: a repository snapshot taken before editing.

After implementation, `verify` records evidence for the Contract's declared checks. `finish` checks that the evidence matches the current repository snapshot, then records the Work Item Outcome. `archive` preserves the Work Item record.

Keep the verification and audit evidence and follow the active Work Item's Runtime next action. An ordinary team change commits the archive and human close decision and goes through the team's existing reviewed PR or MR. Confirm the merge before branch and worktree cleanup. A Contract that explicitly binds external resources follows the provider evidence and cleanup requirements before close. Preserve any worktree that holds the only copy of the evidence. See [Work Item lifecycle closure](docs/reference/work-item-lifecycle-closure.md).

## Build and install from source

This clean source snapshot is prepared for a private repository and has no associated published GitHub Release or downloadable installer assets yet. The Cargo version describes source metadata; it does not claim a provider release. From a checkout with Rust installed, run:

~~~bash
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
export PATH="$HOME/.local/bin:$PATH"
ai-cockpit --version
~~~

On Windows PowerShell, run cargo install --path crates/cockpit-cli --locked --bin ai-cockpit; Cargo installs the executable in your user Cargo bin directory. Once the private repository is created, a GitHub account with access will be needed to clone it.

## First use

Choose a repository you are authorized to operate and inspect it before attaching:

~~~bash
repo=/path/to/repository
ai-cockpit inspect --repo "$repo"
ai-cockpit attach --repo "$repo"
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
~~~

In Windows PowerShell, set the repository path and run the same first-use steps:

~~~powershell
$repo = "C:\path\to\repository"
ai-cockpit inspect --repo $repo
ai-cockpit attach --repo $repo
ai-cockpit status --repo $repo
ai-cockpit doctor --repo $repo
~~~

inspect reads repository facts. attach initializes the repository-local .ai/ directory for governance state; it does not install Agent instructions or change global MCP settings. status summarizes repository state and Runtime compatibility. doctor checks repository attachment, protocol version, and Runtime compatibility. Review the output: installation or attachment alone does not mean work is approved or verified. See the first Work Item walkthrough at docs/getting-started/first-work-item.md.

The release tooling remains in source, but release assets and checksums should be linked only after a real release has been created and verified in this repository.

## Boundaries

AI Cockpit records scope, declared verification, evidence freshness, and human decisions. It does not provide a production sandbox, configure branch protection, prove external provider identity, or replace human review and security policy. A recorded check is evidence about that check and repository state, not a claim of universal safety or improved performance.

## Continue

- [Getting started](docs/getting-started/README.md)
- [Capabilities and boundaries](docs/capabilities.md)
- [Release and distribution](docs/release/distribution.md)
- [Agent workflow reference](docs/reference/agent-workflow.md)
- [Contributing](CONTRIBUTING.md)
