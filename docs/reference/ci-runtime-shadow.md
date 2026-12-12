---
author: Ray
title: CI Runtime verification shadow
description: Typed repository quality routing plus an route build Runtime execution shadow.
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# CI Runtime verification shadow

> When the shadow is required, it uses the Runtime built by the same route job and its SHA-256 digest.

The repository gate manifest and the verified Git change determine which
checks development CI runs. The typed route receipt binds the base, tested
head, changed paths, Contract identity when present, manifest digest, and
ordered gate IDs. The runner validates the receipt before executing checks.
Linux pull requests and pushes use the Rust runner. Contract-bound routes
require a validated Contract gate report. Release and tag recovery use the
same runner when the selected source carries the current gate manifest.

CI runs and uploads the shadow when the verified route binds a Contract.
An archived, no-resource pull request
runs its ordinary repository gates without this shadow. An archived,
resource-bound pull request uses a read-only Contract check: it validates the
exact archived Contract, archive manifest, identity, and scope. A mismatch
fails closed, rather than falling back to the ordinary no-Contract route.
Hosted Work Item verification is separate and requires the active lane and a
successful trusted-caller bootstrap.

Development CI widens the check set when it cannot establish the impact.
Release independently runs every registered check afresh; it does not reuse
development results.

The route job builds the shared planner and writes a single typed route
receipt. The quality job binds that receipt to the source head and tested Git
revision before the shadow; the repository gate runner validates the same
receipt before executing its selected gates once. The separate
`ci_runtime_shadow_regression` gate checks the harness policy. In hosted CI it
uses the shared prebuilt Rust checker only after SHA-256 verification.

During pull-request review, the runner reports closed Work Item documentation
promotion and status consistency as `not_applicable` with the reason
`deferred_until_synchronized_main`. Those checks need synchronized post-merge
records. The deferral is not a pass, and it does not defer the other selected
gates. Workspace package coverage is recorded for the selected package checks.
A check that is out of scope is not recorded as passing.

When required, the shadow checks the Runtime built by the same route job against
its SHA-256 and workspace version before running `verify --command git --args version`.
The runner executes the selected checks once. Missing build
evidence, mismatches, and invalid execution reports fail the check.

This is a repository CI/release policy. It does not claim Runtime-global T0–T3
route selection, affected-graph completeness, cross-Work-Item physical
execution, or generic CLI `verify --command` semantics. The shadow is an
execution identity check, not a substitute for the selected manifest gates or
provider/enterprise assurance.
