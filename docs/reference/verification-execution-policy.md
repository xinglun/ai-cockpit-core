---
author: Ray
title: Verification execution cache policy
description: Keep Cargo verification caches bounded and reusable across Work Items.
audience: [adopter, contributor, maintainer]
status: current
authority: explicit-user-authorization
verificationGate: docs_acceptance
---

# Verification execution cache policy

When the Runtime launches a Cargo verification command, it resolves the
execution environment before starting the child process:

- `CARGO_INCREMENTAL=0` disables incremental artifacts that have little value
  for bounded verification runs.
- `CARGO_TARGET_DIR` is preserved when the caller supplies an explicit target
  (release/adopter acceptance uses a target below its isolated `CARGO_HOME`).
  Otherwise the target is a checkout-specific child of
  `$HOME/.cache/ai-cockpit-verify-target` (or the platform equivalent). Repeated
  runs in the same canonical checkout can reuse compiled artifacts; linked
  worktrees share the cache parent, not the compiled artifacts.
- Non-Cargo commands keep their declared environment unchanged.

The policy is part of Runtime execution, not a shell convention. The effective
environment is included in the verification observation identity, so changing
the policy or toolchain cannot silently reuse an unrelated receipt. Planning
still completes before any child process is started.

A repository-local `target` is not the default verification target. Before
cleaning any build cache, confirm the effective target directory and check that
no `cargo` or `rustc` process is using it. Do not use `cargo clean` as routine
verification cleanup.

This policy controls cache placement and does not grant verification,
authorization, merge, release, or human-approval status.

## Programs reached through a link

The verification identity records the file that would actually run, not only
the name used to reach it, so retargeting a link requires fresh verification.

A link may not carry a program across the repository boundary:

- a name outside the repository that leads into repository content is refused;
- a repository path that leads outside is accepted only when your own `PATH`
  (ignoring entries inside the repository) already offers that same file, as
  with a virtual environment interpreter.

A linked program whose identity cannot be confirmed is refused with
`verification_executable_link_unconfirmed` or
`verification_executable_identity_unavailable` rather than run by name. Declare
the program by its installed name, or by a path on the same side of the
boundary as the file it runs.
