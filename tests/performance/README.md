---
author: Ray
title: "Performance acceptance fixtures"
description: "Choose representative workloads and interpret diagnostic results without claiming release acceptance."
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Performance acceptance fixtures

These benchmarks are intentionally reproducible and architecture-oriented. Run
`cargo test -p cockpit-cli --test performance -- --nocapture` to measure warm
`status` startup and a medium repository observation. The test output records
sample count, median startup, files read, and elapsed observation time.

The knowledge crate also contains the 10,000-record unrelated-dependency query:
it asserts `historical records accessed = 0`. The bounded verification receipt
records `nodesPlanned`, `nodesExecuted`, `nodesReused`, `gitCalls`, `filesRead`,
`filesHashed`, `processesSpawned`, and `elapsedMs`.

The <50 ms status and <100 ms incremental-observation numbers are release
targets, not prose claims. A release gate must attach the captured benchmark
output to its evidence bundle on the target platform.

The runtime exposes identity-bound `PerformanceBaseline` records for local
fixtures. Each record requires `runtimeVersion`, `runtimeDigest`,
`repositoryId`, capture time, samples, and explicit budgets. Run the Rust
`cockpit-performance-regression-gate` binary with baseline and candidate JSON
for legacy schema 1 fixtures; it rejects missing samples, zero-iteration
samples, identity mismatches, and budget regressions. The gate consumes captured
evidence only; it never builds a source fallback. Schema 2 is the P0 evidence contract and is
checked separately by `cockpit-performance-regression-gate --p0`: baseline and candidate Runtime
versions/digests may differ, but repository identity, repository snapshot,
evidence completeness, and a comparable environment must bind. A budget must
name an explicit metric (`warm.p50Ms`, `warm.p95Ms`, or `warm.p99Ms`); an
unreliable percentile is a gate failure and cannot fall back to `elapsedMs` or
another percentile.

Schema-2 release-grade collection and comparison require at least 100 valid
warm samples for every percentile used by a budget (`p50`, `p95`, and `p99`).
Fewer samples remain available through `cockpit_verification::benchmark_stats::summarize` as a
diagnostic-only result, but cannot satisfy the P0 gate. The paired comparator
`cockpit-paired-performance-report` compares raw warm samples per scenario, emits
p50/p95/p99 deltas and the configured noise budget, and reports `unknown` when a
budget or identity binding is unavailable; it never treats missing data as
zero or as an improvement.
Run `cargo run --locked -p cockpit-verification --bin cockpit-paired-performance-report -- --baseline BASELINE.json --candidate CANDIDATE.json --output REPORT.json`.

For an interactive summary, run `cargo run --locked -p cockpit-verification --bin cockpit-runtime-benchmark -- --summarize status '[120,20,22,21]'`. Supply a second JSON array to select valid warm samples. The Rust API is `cockpit_verification::benchmark_stats::summarize(name, raw, valid_warm, release_grade)`. Diagnostic p50, p95 and p99 require 5, 20 and 100 valid warm samples respectively. The collector uses GNU stat on Linux and BSD stat plus diskutil on macOS to identify the filesystem.

Run `cargo run --locked -p cockpit-verification --bin cockpit-coordination-cost -- --repo REPO --binary RUNTIME` to record three read-only coordination inspections. Without a Runtime (argument or `AI_COCKPIT_BIN`), samples report `unavailable`.

`cargo run --locked -p cockpit-verification --bin cockpit-concurrent-verification-benchmark -- RUNTIME REPO OUTPUT [ROUNDS] [CONCURRENCY]`

The concurrent benchmark invokes its own native Rust workloads for quick, distinct, failing, cancelled, and slow requests. It schedules verification subprocesses, handles timeouts, and writes the report. Compare runs with matching workload command identities.

Verification scheduling also supports per-command resource weights and an
explicit resource budget. A command whose weight is zero or exceeds the budget
fails closed, while dependency order, protected nodes, and receipt reuse keep
their existing semantics. Repository contexts and runtime sessions are
request-scoped; they do not create a process-global current repository.

For a Work Item, the detected Cargo/npm command is dynamically eligible for
the same profile-authorized receipt reuse as standalone auto-detected
verification. The Runtime compares the complete identity context before every
reuse decision. Changed or unknown impact executes the declared command and
records the reason, while explicit custom commands remain fresh. Adopter
acceptance must run the identical cold/warm sequence with the published binary
and retain both repository and Runtime identities; local source builds are not
valid acceptance evidence.

Status and observation optimizations are request-scoped and identity-bound;
they do not create a global repository cache or copy the reference install flow.

The portable `cockpit-runtime-benchmark <binary> <repo> <output.json> [iterations]
[work-item-id] [budgets.json]` harness emits schema 2 evidence for end-to-end
wall-clock process latency. It preserves the acquisition order, records the
first measured process separately from independent CLI processes after a
bounded OS-cache warmup, and explicitly marks resident MCP as not measured.
When a Work Item id is supplied, the same 100-warm batch additionally measures
machine-readable Work Item status, Outcome, and verification planning; these
are separate operation samples and are never substituted for execution or
reuse measurements. Contract-to-reviewable, verification-to-finish, and
post-merge cleanup cycle costs remain a separate report with unavailable
provider steps stated explicitly.
Run the Rust report tool with `cargo run --locked -p cockpit-verification --bin cockpit-development-cycle-cost -- INPUT.json OUTPUT.json`. It consumes those separate lifecycle captures and
reports raw samples, p50/p95, agent-operation counts, and preflight rejects for
Contract-to-reviewable, verification-to-finish, and post-merge cleanup. Missing
provider stages are unavailable, never zero.
Set `AI_COCKPIT_BENCHMARK_DIAGNOSTICS=on` together with
`AI_COCKPIT_BENCHMARK_CAPTURE_DIAGNOSIS=1` to bind a read-only Runtime
diagnosis to every measured sample. The diagnosis is a separate sequential
CLI boundary and its elapsed cost is retained; use otherwise identical `on`
and `off` captures to measure that overhead. If the Runtime does not expose a
counter, the record contains an explicit unavailable reason.
Each record retains raw samples, warmup count, sample count, quantile method,
Runtime/repository identity, repository state, data scale, scenario-matrix
status, phase boundaries, cache-invalidation reasons, and resource metrics.
It also records the resolved `rustc`, `cargo`, and active rustup toolchain
identity; paired baseline/candidate comparisons reject a toolchain mismatch.
Internal read bytes, hash bytes, Git calls, child-process counts, and peak
memory are marked unavailable when the Runtime or platform cannot provide
them; they are never represented as zero. It requires an external executable
regular file, records both the Runtime-reported and file SHA-256 identities,
writes atomically, and never builds or runs a source fallback. A one-iteration
sanity run must not be used for p95/p99 claims. Use `cockpit-performance-regression-gate --p0`
with an explicitly reviewed budget file for schema 2 release evidence; use
`cockpit-performance-regression-gate` without `--p0` for the legacy native schema 1 report.

The P0 scenario matrix names small and many-file clean repositories, single-,
multi-, and large-file changes, many historical Work Items, concurrent
validation requests, resident MCP repeat queries, and invalid/stale evidence.
A single invocation is
bound to its supplied repository and reports unselected scenarios as
`not_measured`; it does not synthesize their results. A requested scenario is
measured only when captured facts prove its shape: `small-clean` is clean with
at most 100 tracked files, `many-files-clean` is clean with at least 1,000,
`single-file-change`/`multi-file-change` have exactly one/at least two changed
paths, `large-file-change` has a changed file of at least 1 MiB, and
`many-historical-wi` has at least 100 archived Work Items. The portable harness
does not execute concurrent requests or resident MCP transport, so those
scenarios remain explicitly `not_measured`; `invalid-evidence` is measured
only when an evidence path is changed and its freshness decision remains
explicit in the capture.
Collect one schema-2 capture per fixture/scenario and pass all captures to the
paired report; a single invocation does not silently stand in for unselected
scenarios.

On Linux and macOS, each valid serial CLI sample can include the kernel's peak
resident bytes reported for the exact reaped child. This figure may include the
maximum attributed to a reaped descendant, and is not the simultaneous peak of
the process tree. It is unavailable on other platforms or when a bound sample
is missing. It is diagnostic evidence, not an approved memory threshold.
