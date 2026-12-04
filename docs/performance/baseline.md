---
author: AI Cockpit maintainers
title: "Performance Measurement and Baseline Status"
description: "How to measure the current Runtime and distinguish local results from release evidence."
audience:
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Performance measurement and baseline status

This clean source copy includes no measured baseline for the current candidate.
Its performance targets have not been verified here. A successful build or
test suite is not a performance measurement.

## Measure the current candidate

Run the local status and repository observation fixtures:

```sh
cargo test --locked -p cockpit-cli --test performance -- --nocapture
```

For end-to-end process measurements, set `RUNTIME_BIN` to the exact executable,
`FIXTURE_REPO` to a local benchmark repository, and `REPORT_JSON` to the output
path, then run:

```sh
cargo run --locked -p cockpit-verification --bin cockpit-runtime-benchmark -- "$RUNTIME_BIN" "$FIXTURE_REPO" "$REPORT_JSON"
```

See [performance acceptance](../../tests/performance/README.md) for fixtures,
cold and warm sampling, paired comparisons, and the separate development-cycle
report. Preserve raw samples and record the candidate and executable identities,
source state, host, toolchain, and measurement settings. Report an unavailable
stage explicitly instead of assigning zero.

## Interpret results

Warm status below 50 ms and incremental observation below 100 ms on a cache hit
are targets, not results. Measure the first uncached observation separately.
Local measurements describe their recorded environment; they do not substitute
for measurements made with the immutable release candidate under the release
acceptance procedure.
