---
author: Ray
title: Upgrade
description: Upgrade an installed shared Runtime and repository attachment without confusing it with project readiness.
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - runtime_upgrade
---

# Upgrade

[English](upgrade.md) · [简体中文](upgrade.zh-CN.md) · [日本語](upgrade.ja.md)

An installed Runtime upgrade and a repository schema migration are different
operations. Runtime-only upgrade normally changes the machine's shared binary
and leaves repository `.ai/` bytes unchanged. A migration is an explicit,
reviewed repository Work Item with a plan, backup/rollback evidence, and human
decision.

## Runtime upgrade

Rule ID: `runtime.upgrade`

Keeping the preceding Runtime is an operator-managed fallback: choose and restore the previously verified binary if needed. A repository migration can be reverted only under its separately reviewed backup and recovery plan. This does not promise an automatic rollback or general recovery for every failed upgrade.

Use an immutable public Release archive and verify its manifest, SHA-256, and
runtime identity before installation. Keep the current Runtime available for
rollback until the new binary passes its local doctor and release acceptance.
After installation, every repository still requires explicit attachment and
request-scoped commands:

```sh
ai-cockpit inspect --repo /path/to/project
ai-cockpit compatibility --repo /path/to/project
ai-cockpit doctor --repo /path/to/project
```

The Runtime does not commit, push, open/merge a PR, or edit global Agent/MCP
configuration. Managed adapter changes, if any, are a separate explicit
`agent install` Work Item in the target repository.

Before a repository migration or managed-file replacement, check that no
active Work Item is being changed unintentionally. A migration plan must list
the affected paths, schema/version transition, backup location, rollback
condition, and human decision. A missing, malformed, conflicting, or stale
plan stops the write; Runtime upgrade alone never activates a new project
profile or declares a repository ready.

If an upgrade detects a project-owned or diverged governance file, preserve the
current bytes and emit a conflict report for review. Do not overwrite the file
or edit generated evidence by hand. Managed Agent adapters (including a Cursor
rule) are explicit repository-local installations with ownership and detach
paths; they are not silently injected by a Runtime upgrade.

Use a maintenance window for repository migration: finish active Work Items and stop all old and new
Runtime, CLI, and MCP sessions for this checkout first. Linked worktrees or unconfirmed active state
stop migration before writes. If interrupted and `compatibility` reports `MIGRATION_PENDING`, keep
the checkout quiescent and observe the recorded stage with `compatibility`. The current Runtime tries
to finish the exact approved transaction on the next managed attach/start or `migrate apply`; no new
approval is needed for that exact continuation. Different files, unsupported intent, or uncertain
custody are preserved and reported rather than overwritten. There is no generic rollback.

CLI `status` and `observe`, and the corresponding tools on an already connected
MCP session, display the same pending state without resuming it. A new MCP
server does not start against a pending checkout. Use the new Runtime's managed
`attach` or `migrate apply` to reconcile the recorded transaction before
reconnecting; a managed `start` must also pass deliverable admission before it
can resume a migration.

For a same-schema Runtime update, leave repository configuration and existing Work Item records in
place. Let running commands finish, then restart or reconnect any long-lived MCP client to the new
binary. An existing session keeps the Runtime identity it started with. Compare the new version and
binary digest from `compatibility` before writing. For MCP, compare both values with the reconnected session’s `initialize` response under `serverInfo`. If current verification is stale, retain the old
receipt and use the Work Item status to choose fresh verification; do not treat matching version
strings alone as permission to finish. A prepared operation bound to the old Runtime may require
its supported recovery route rather than replay under the new executable.

## Repository migration

Run `ai-cockpit migrate plan --repo <path>` first. Apply only the reviewed plan
with the explicit approval required by the command. Migration must preserve
Contract, evidence, decision, knowledge, and archive history; it must never
rewrite old evidence merely because the Runtime version changed. If a migration
is incomplete or incompatible, read-only diagnostics remain available while
stateful lifecycle writes fail closed.

The reference source's installer, `Makefile.ai`, Python modules, and provider
marker files are not copied into this Rust repository. The semantic boundary is
the shared external Runtime plus an isolated repository Protocol.

The source guide's installer/Make command examples are therefore explanatory
reference material. Use the installed binary, its immutable Release evidence,
and the target repository's explicit `--repo` commands instead.
