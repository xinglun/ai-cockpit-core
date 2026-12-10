---
author: AI Cockpit maintainers
title: "Repository setup and Agent connection"
description: "Inspect, attach, migrate or connect an Agent to a repository."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Repository setup and Agent connection

[Capabilities and Boundaries](capabilities.md) · [日本語](capabilities-setup.ja.md) · [简体中文](capabilities-setup.zh-CN.md)

## Setup procedures

### Inspect a repository

**Ask:** “Show me the repository state without changing anything.”

```bash
ai-cockpit inspect --repo /path/to/repository
```

The command reports the repository root, Git head, changed paths, tree and diff
digests, dependency fingerprint, read/hash counters, and runtime identity. If
discovery or Git fails, stop and repair the repository path before continuing.

### Attach and observe a repository

**Ask:** “Prepare this repository for governed Work Items.”

```bash
ai-cockpit attach --repo /path/to/repository
ai-cockpit observe --repo /path/to/repository
```

Attachment creates the minimum repository-owned scaffold:

```text
.ai/
├── cockpit.toml
├── project.json
├── agent-interface.json
├── work-items/active/
├── work-items/archive/
├── evidence/
├── decisions/
└── knowledge/
```

It does not copy Runtime implementation or provider configuration into the target.
The first profile is `calibration_required` until a person
confirms a quality command:

```bash
ai-cockpit profile confirm --repo /path/to/repository \
  --program cargo --args test,--workspace
```

`agent-interface.json` is a repository-local discovery fact. It records the
stable repository identity and available Runtime capabilities; it is not an
Agent prompt, provider installation, authorization, or global MCP setting.

The `capabilities` array is a complete, stable command-surface registry for
this Runtime. It advertises what can be discovered—not what is currently
verified or authorized. The registry covers attachment and inspection,
compatibility and migration planning/application, profile confirmation and
proposal, preflight/gate/verification, Work Item scaffolding/lifecycle/
Outcome/recovery/finalization/parallel slots, evidence/audit, capability
lookup, knowledge, Agent adapter, MCP, and diagnostics. An Agent should use
the manifest as its first discovery step, then query exact schemas with
`ai-cockpit --help` (and each relevant subcommand's `--help`) or MCP
`initialize` → `tools/list`. A listed capability never bypasses `--repo`,
preflight, human review, evidence requirements, or lifecycle gates.

### Upgrade a Runtime or migrate a repository

Runtime upgrades and repository migrations are separate operations. A compatible
Runtime upgrade does not rewrite `.ai/` and does not create a global current
repository. Check the installed Runtime against the explicit repository first:

```bash
ai-cockpit compatibility --repo /path/to/repository
ai-cockpit migrate plan --repo /path/to/repository
```

If the result is `MIGRATION_REQUIRED`, review the plan and explicitly approve it:

```bash
ai-cockpit migrate apply --repo /path/to/repository --approved
```

The migration receipt records the source and target schema, before/after
digests, Runtime version, and Runtime digest. It changes only the versioned
protocol files and migration record; archived Work Items, evidence, decisions,
and knowledge remain byte-for-byte historical records. `INCOMPATIBLE` stops
without a write and requires a Runtime that understands the stored schema.

When a repository is opened with a newer Runtime, `migrate plan` and
`status` also expose a `historicalFinalization` inventory. A valid close-bound
old receipt is projected as `historical_verified` with `historical_low`
assurance; a pending or unreadable predecessor remains `recovery_required` or
`invalid`. Use the read-only `work-item finalize-recovery-plan` command to
inspect the facts before the explicit recovery or complete direct-merge
`finalize` path. Historical bytes are never rewritten and historical status
does not authorize a new Work Item.

When the attached protocol files are present, stateful governance operations
(`preflight`, Work Item creation/lifecycle, `verify`, knowledge/profile writes,
Agent adapter writes, and governed MCP calls) require `COMPATIBLE`. A
`MIGRATION_REQUIRED` or `INCOMPATIBLE` result stops before creating a new
record or evidence. Read-only compatibility, migration planning, observation,
status, and diagnostics remain available so an operator can review the next
safe action.

For a reviewed Contract repair after archive, `work-item revalidate-archived`
creates an append-only `contract_amendment_revalidation` successor. It binds
the current archive/Contract while preserving the historical evidence bytes;
the predecessor stays pending until the successor is independently verified,
finalized, and human-closed. Invalid historical evidence cannot be promoted.

### Connect an Agent explicitly

`attach` creates the repository facts but does not modify `AGENTS.md`,
`CLAUDE.md`, `GEMINI.md`, `.cursor/`, or any home-directory configuration.
Choose a provider explicitly when you want an Agent host to discover the
repository:

```bash
ai-cockpit agent list --repo /path/to/repository
ai-cockpit agent install --repo /path/to/repository --provider codex
ai-cockpit agent doctor --repo /path/to/repository --json
```

The adapter writes only a marked section in the selected repository surface and
`.ai/adapters/<provider>.json`. It preserves unrelated bytes. `doctor` derives
`UNATTACHED`, `DISCOVERY_AVAILABLE`, `VERIFIED`, `DEGRADED`, or `CONFLICT` from
current facts; it never treats a prompt as governance authority. `repair` and
`detach` refuse modified or ambiguous sections rather than overwriting them:

```bash
ai-cockpit agent repair --repo /path/to/repository --provider codex
ai-cockpit agent detach --repo /path/to/repository --provider codex
```

Discovery, adapter installation, connection, verification, and compliance are
separate states. MCP is optional; the CLI remains usable without it, and no
provider-global configuration is changed by these commands.

The managed section points the Agent to `.ai/README.md`, the canonical
repository-local usage handoff. It requires an explicit `--repo` on every
repository-bound command and names the governed lifecycle; it does not grant
provider authorization or configure a global MCP endpoint.

### Diagnose readiness

```bash
ai-cockpit doctor --repo /path/to/repository
```

Doctor reports runtime version/digest, protocol state, repository identity, and
actionable problems. It is not a generic security scanner and does not claim that
external identity, provider, branch, or production controls are satisfied.

Enterprise adopters should also read [Enterprise governance boundary](security/enterprise-governance.md)
for assurance levels, policy precedence, delegated evidence, sensitive-data persistence, retention, and
external audit export boundaries.
