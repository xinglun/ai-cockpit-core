---
author: AI Cockpit maintainers
title: "Final replacement acceptance"
description: "The reproducible acceptance boundary proving the Rust Runtime replaces the reference runtime."
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - final_replacement_acceptance
---

From a source checkout, build the acceptance helper without building the Runtime
under test, then point it at the source checkout and target repository:

```sh
cargo build --locked --offline -p cockpit-verification --bin cockpit-final-replacement-acceptance
target/debug/cockpit-final-replacement-acceptance --source . --repo <repository>
```

This produces an auditable acceptance directory (by default
`target/final-replacement-acceptance` under the source checkout).
Use `--runtime <binary>` to select an installed Runtime explicitly. The harness
records the installed Runtime version and binary digest, the bound repository identity,
each gate result, `acceptance.json`, and a `SHA256SUMS` manifest.

The gates cover committed offline semantic conformance, the adversarial
negative corpus, performance regression, release workflow policy, human-facing
Outcome output, a synthetic local-source policy test, and a tracked-path check
for copied runtime implementations.

The harness fails closed. It does not call `cargo build`, `cargo run`, a
workspace binary, or a local `target/` fallback. A green receipt proves this
acceptance boundary only; it does not authorize merge or publication. No
external source corpus or comparison oracle is configured in this clean copy,
so this acceptance makes no historical source-parity claim.
