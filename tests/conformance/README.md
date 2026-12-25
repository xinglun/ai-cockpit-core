---
author: Ray
title: "Conformance harness"
description: "Explain how to run the shared conformance checks and interpret their evidence."
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Conformance harness

Committed offline semantic tests use synthetic fixtures and do not fetch or
execute an external reference runtime. They make no historical V1 parity claim.

```sh
cargo test -p cockpit-core --test conformance -- --test-threads=1
```

The external V1 executable comparison is retired in this source tree. The
conformance test above continues to compare current Rust results with the
committed offline expectations.

The historical source inventory and reference corpus are intentionally not
bundled in this clean source copy. Its manifest command explicitly allows an
**unavailable** result when the entire corpus configuration is absent. Required
mode, a partial configuration, and unreadable or invalid inputs fail. Even with
configuration files present, the underlying inventory gate remains blocked until
a permitted reference corpus and implementation are reviewed; placeholder files
do not make it pass. See [portable checks](../README.md) for the result boundary.
