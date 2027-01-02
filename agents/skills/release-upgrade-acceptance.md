---
author: Ray
title: "Release and upgrade acceptance"
description: "Guide authorized release and upgrade acceptance without substituting local or historical results."
audience: [agent, maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Release and upgrade acceptance

## Applicability

Require explicit release or upgrade acceptance in the Contract.
A background tag or release mention is insufficient.

## Authoritative inputs

Check Runtime status and action explanation, Contract target and declared
checks, immutable published tag, downloaded asset identity, manifests,
checksums, SBOM and receipt. Never substitute a checkout, moving branch
or workspace binary.

## Operations

Confirm Runtime, Contract, artifact and target. Run only declared isolated
checks. Bind source, repository, root manifests, metadata, digests and cleaned
run root in the receipt. Re-query at each acceptance boundary.

## Success conditions

Require matching artifact and target, current bound receipt, clean temporary
root and fresh admission. Report accepted scope and exclusions, separating
implementation, release evidence, projection and host visibility.

## Failure evidence

Keep tag, asset digest, target, manifests, checksums, SBOM, failed downloads,
replay and command output, isolation root, cleanup result and Runtime rejection.

## Continue or stop

Require all immutable inputs and current admission. Stop on unpublished or
mutable artifacts, missing receipt, stale evidence, failed cleanup, required
human decisions or out-of-scope requests. Resume ordinary work only when
both Contract and Runtime confirm the change.

## Reference

See [installed lifecycle](../../docs/reference/installed-lifecycle.md), [CI
release evidence](../../docs/reference/ci-release-evidence.md), and the
[command reference](../../docs/reference/commands.md).
