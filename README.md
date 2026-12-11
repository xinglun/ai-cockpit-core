---
author: Ray
title: "AI Cockpit"
description: "Repository governance for AI coding agents: explicit scope, verification evidence, and auditable human decisions. Built in Rust with CLI and Model Context Protocol (MCP) interfaces."
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[中文](README.zh-CN.md) | [日本語](README.ja.md)


AI Cockpit helps you review work done by an AI coding agent: what it was allowed to change, which checks actually ran, and whether someone still needs to decide. It records those separately so “done” doesn't have to mean “take the agent's word for it.”

**What does it take to start?** Local use needs no server and no team CI. Install a package for your platform when one is available; otherwise, build from source with Rust. You can inspect a repository without changing it before deciding to attach.

**New here?** [Try it in a repository you control](docs/getting-started/README.md). You don't need to set up team CI or install an agent adapter first. [Already looking at a result? See how to tell whether to step in](docs/reference/how-to-read-cockpit-status.md).

## When an agent says “done”

Say you ask an agent to edit one documentation page, not the code. Before it starts, you agree on the file it may edit and the check you expect. That agreement is the **Work Item Contract**. Afterward you can compare the actual change and check results with the agreement. If a check is missing or no longer applies to this version, the result should tell you what is unknown and what to do next. Passing a check never substitutes for a person's approval.

You can use the existing command-line interface or connect through a local MCP adapter. Each repository keeps its own records in `.ai/`.

## Build and install from source

The Cargo version identifies this source checkout; it does not establish repository visibility or whether a release or installer is available. From a checkout with Rust installed, run:

~~~bash
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
export PATH="$HOME/.local/bin:$PATH"
ai-cockpit --version
~~~

On Windows PowerShell, run cargo install --path crates/cockpit-cli --locked --bin ai-cockpit; Cargo installs the executable in your user Cargo bin directory.

## First use

[Follow the first-use guide](docs/getting-started/README.md) to check the target repository, attach it explicitly, and try a small change. Start with a repository you are allowed to use. Inspect it before attaching; attachment creates local `.ai/` state but does not authorize edits or modify global agent settings.

For the full command and evidence sequence, follow the [first Work Item walkthrough](docs/getting-started/first-work-item.md): `start --prepare` and its preflight/checkpoint, then `verify`, `finish`, `archive`, and the applicable human `close` route. Follow the result for your own Work Item rather than copying a later step out of context.

## Boundaries

AI Cockpit records scope, declared verification, evidence freshness, and human decisions. It does not provide a production sandbox, configure branch protection, prove external provider identity, or replace human review and security policy. A recorded check is evidence about that check and repository state, not a claim of universal safety or improved performance.

## Continue

- [Documentation home](docs/README.md): choose a route by what you want to do.
- [Capabilities and boundaries](docs/capabilities.md): what the tool can establish, and what it cannot.
- [Install and verify](docs/getting-started/installation.md): choose a public package or check the source-only installation path.
- [Agent workflow reference](docs/reference/agent-workflow.md): detailed command and evidence rules.
- [Contributing](CONTRIBUTING.md): work on the project itself.
