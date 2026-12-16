---
author: Ray
title: "Portable checks and historical evidence"
description: "Locate portable test harnesses and distinguish current tests from historical references."
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Portable checks and historical evidence

Default functional checks use isolated synthetic repositories and fixtures. They
verify current behavior and negative safety cases, not historical compatibility
or measured benefits from previous projects. A fresh clone must not need old
Work Item records, old Git objects, or a developer's machine-bound `.ai` files.

Run the source precheck from the repository root. On macOS, use a canonical
temporary directory, matching hosted CI:

```sh
export TMPDIR="$(cd "${TMPDIR:-/tmp}" && pwd -P)"
cargo run --locked --quiet -p cockpit-cli --bin ai-cockpit -- __source-repository-prechecks --repo "$PWD" --cold-budget
```

The command above is a source smoke check, not ordinary CI handoff evidence.
Before sending an ordinary Core candidate to CI, run the candidate-bound form
from its clean checkout, with the agreed PR base and the exact local commit:

```sh
CANDIDATE_SHA="$(git rev-parse HEAD)"
CARGO_BIN="$(rustup which cargo)"
cargo run --locked --quiet -p cockpit-cli --bin ai-cockpit -- __source-repository-prechecks --repo "$PWD" --candidate-base "$BASE_SHA" --expected-head "$CANDIDATE_SHA" --candidate-cargo "$CARGO_BIN" &&
  git push origin "$CANDIDATE_SHA:refs/heads/$PR_BRANCH"
```

Set BASE_SHA to the agreed PR base and PR_BRANCH to the authorized review
branch before running the chain. The trusted host Cargo must match
rust-toolchain.toml. Candidate preflight reads the trusted gate and pre-push
regression registrations, matches committed changes to their inputs and
executes required local checks. Its report names affected checks, matching
files and the local execution host. Missing execution proof or an unmapped
non-documentation input blocks this handoff; local runs do not attest hosted
native checks; an explicitly different required OS stays pending and is never
marked executed by this host. The push names the exact tested commit instead of a movable
HEAD.
Other affected gates still need evidence from the existing `local-gates`
route and hosted CI. This is the controlled maintainer procedure, not a hook
that intercepts direct Git commands. Release still runs its own full checks.

Use `--plan-only` on the same source precheck command for a short check before
the full run. It checks the candidate identity, manifest and source-to-test
mapping. It can inspect selected native test names without running their
bodies. Missing or ignored inspected selectors fail; uninspected selectors
and other-host checks remain pending. Ordinary hosted quality states its
verified tested-source impact or full fallback. Release describes the full
route for its selected source. None of these plans is a test or handoff receipt.

For a change to an allow, deny, or completion decision, record the executable
Gate, the proof bound to the runtime rule, and the real entrypoint regression
before closing the Work Item. The proof includes an intended counterexample;
a tool error is not a rejected counterexample. Name the native test for facts
outside the proof, such as Git, Cargo and OS behavior. An unregistered decision
still requires review: the source inventory cannot infer the intended policy
from a diff. Require full verification on the same final commit before the
normal handoff; a plan cannot substitute for it.

The Mac authority compiles the full native workspace and owns the scanner and
portable target population. Mac workers compile only their exact role after
checking the authority's toolchain, feature and linked-build configuration.
An incompatible or unverified role fails before execution; it does not silently
run a different binary. The native tests and Rustdoc receipts remain mandatory.

Run the local historical applicability regression with Cargo. It exercises the
reference inventory report and the runner’s binding of historical availability.

```sh
cargo test --locked --offline -p cockpit-cli --bin ai-cockpit --test native_local_gate_dispatch historical_gate_applicability
```

Run the release source-to-archive regression with the same test target used by
the repository gate. It exercises local Git and offline provider JSON fixtures.
The provider and selector compatibility cases still use the Python verifier.

```sh
cargo test --locked -p cockpit-cli --test release_plan release_plan_resolution_
```

The source precheck checks the cold-start documentation budget, then checks
workflow consumers and action pins with the workspace's pinned Cargo toolchain. Cargo
reuses cached dependencies and the compiled reader. Use `CARGO_NET_OFFLINE=true`
when the locked dependencies are already available locally.

Run affected tests during development; run the declared verification set and
required CI gates for the final candidate. Do not replace required tests with a
zero-test filter, fabricate evidence, or count ignored tests as passed.

## Optional historical evaluations

The repository manifest selects optional mode for `cognitive-benefit` and
`reference-inventory`. All inputs absent
means **unavailable**, with `coverageClaimed: false`, not a passed gate. Partial,
unreadable, unsafe, or invalid input remains a failure. Present inputs are handed
to the unchanged strict evaluator. No prior private corpus is restored by CI.

To demand a particular evaluation rather than allow unavailability:

```sh
cargo run --locked --offline --quiet -p cockpit-cli --bin ai-cockpit -- __historical-cognitive-benefit required
```

Missing inputs in `required` mode fail. The runner
accepts unavailable only for exact allowlisted optional commands and independently
checks their reported missing inputs; arbitrary exit codes or output cannot skip
a gate. The resulting per-gate state and reason are preserved in reports/receipts.

Unavailable historical Rust replays are assessed individually, not preserved at
any cost. Replays of old project instances or exact old bytes may be retired;
current safety properties must retain isolated positive and negative tests.
Any remaining opt-in tests fail if their corpus is unavailable and are never
counted as passed. Synthetic fixtures prove functional behavior, not old history.

## Historical coverage boundary

| Historical replay group | Default functional replacement | Remaining unproved claim |
| --- | --- | --- |
| Fixed legacy outcome receipt and renderer bytes | Bound receipt positive/negative cases; supported renderer-version byte shapes | Original historical archive bytes and provenance |
| Archived post-merge layouts and pending-close records | Synthetic source/provider binding, archive identity/path/close-boundary cases, and real material-receipt validation against simulated stale-green cache | Original historical merge topology and provenance |
| Cognitive benefit project corpus | Real temporary CLI lifecycle archives; full Python/Rust JSON/Markdown comparison and no-Python checks | Measured benefit or authenticity of the old projects |
| Fixed predecessor coordination and evidence-stage comparisons | Current coordination acceptance and evidence-stage admission, verification, archive, and close tests | Historical Runtime behavior |

This is a deliberate split of evidence, not a claim of equal historical coverage.
The Runtime may flag removed or newly opt-in tests as `test_weakening`; plan approval and
passing local fixtures do not override that finding or constitute formal verify.

The stale-green material test generates its receipt through production APIs.
Its green cache is an explicitly simulated input, not a claim that a complete
Work Item lifecycle passed. Missing, tampered, and source-stale receipts are
checked against the production gate and rejected for their specific causes.

### Portable cognitive-benefit shell entrypoint

The real shell gate accepts an explicit `--repo` and `--binary` for isolated
fixtures. With neither argument its existing repository-local Cargo invocation
is unchanged. The shell regression uses the real Runtime, checks full entrypoint
success, rejects malformed arguments and invalid paths, verifies no-Python
behavior, and preserves evidence bytes in check mode. It does not replay the
original project corpus or claim historical cognitive benefit. The separately
configured historical evaluation remains strict when real inputs are supplied.

### Retired fixed legacy report replays

The fixed receipt replay and the real-report Markdown corpus replays
are retired. The default synthetic receipt-selection test retains the same shared
positive/negative selection assertions, and the synthetic renderer test retains
supported-version byte shapes and unsupported-version rejection. The legacy
archive path-replacement test now builds an isolated legacy-format archive and
calls the production Git-anchor verifier before replacing the report path.

These checks do not recover the original archived reports, their producer
provenance, or exact bytes from old Git revisions. Those historical compatibility
claims are intentionally no longer made by the default test suite.

### Current layout safety after historical retirement

Isolated Git fixtures exercise the production layout validator with
Separate+Absent, Combined+Absent, and Separate+Projected valid layouts, including
a provider base that is a strict ancestor of the actual merge first parent.
Negative cases cover parent bindings, merge-tree changes, actual first-parent
documentation, raw provider/base mismatch, recipe syntax and writer boundaries.

Twelve Separate archive-stage mutations check archive invariants. Six additional
Combined mutations enter finish semantic validation for summary, events, report,
Outcome, verification, and Runtime identity instead of relying on archive path
rejection. Cached-green tests check missing/invalid material pointers through
finish validation; an independent production-API receipt fixture also checks
missing, tampered, and stale real review receipts. Each matrix starts from a
valid fixture. None of these tests claims the original historical bytes or
producer provenance.

### Remaining integration-history replacements

Archive-integrity coverage uses a real resource-bound temporary Work Item and
scope amendment: the old review cannot authorize verification, a fresh bound
review can, and an already bound provider context cannot be silently replaced.
The fixed production resource-transition replay is retired; the existing exact one-time
subject/digest unit tests remain, without reconstructing its original approval.

Outcome integration tests check raw `.ai` bytes under `autocrlf=true` using
current repository attributes and fixture-local `info/attributes`. They also
exercise predecessor/successor material references through the production
renderer with matching and changed Git blobs. A historical reference is not
current review authority. Fixed old Git anchors and the original report
are no longer replayed; mandatory synthetic receipt-selection tests remain.

The old optional PR-source replay that returned success when its Git object was
missing is removed. Mandatory scanner regressions now exercise independent
functions and an unsafe single-literal control with both LF and CRLF, without
requiring an old checkout.

### Exact manual disposition of count-based test findings

`work-item material-review plan` includes an advisory `testFindingReviewPlan`
when the source has a count-based `test_weakening` finding. A person reviews the
exact candidate and explicitly identifies retired coverage and retained checks.
An agent may truthfully transcribe that decision through the existing
`work-item controls --input` surface under the sole `testFindingReview` key;
`recordedBy` is not human authentication. The input contains the full plan,
`decision: accept_declared_coverage_retirement`, `assurance: self_declared`,
`authorizedBy`, `authoritySource`, `recordedBy`, `recordedAt`, and one
`dispositions` entry per finding (`finding`, `retiredCoverage`, `retainedChecks`,
`reason`). Plan approval alone does not authorize any such disposition.

Recording never runs tests or claims a pass. The immutable receipt and Summary
pointer preserve raw findings. Both governance and material gates require the
same exact source/Contract/diff/scanner binding; changed source or invalid
receipts keep the blocker. Metadata-only descendant commits may retain the
same reviewed source. Deleted tests, skip/bypass changes, uninspectable tests,
unmatched findings and material Unknowns are not discharged by this mechanism.
The focused `test_finding_review` tests cover pure input validation and isolated
Git recording/consumption separately; synthetic authorizations are test-only.

The writer holds the lifecycle lock and checks the captured Summary bytes and
parent-directory identity before and after publishing its pointer. Detected
replacement preserves the independent writer's state and reports failure.
These checks are not an atomic filesystem compare-and-swap: an arbitrary writer
that ignores the lifecycle lock can still race between checks and rename. This
implementation does not claim protection against such non-cooperating writes.
An interrupted pointer update can resume only from an identical, complete,
validated immutable receipt; different or partial bytes are retained and rejected.

Bypass coverage is intentionally layered: the existing executable-bypass case
in `governance_signals` verifies the real detector, and the independent
`classify_test_finding` test verifies that a bypass fact, alone or mixed with
count reduction and other unsafe facts, cannot be adjudicated. The duplicated
new string-fixture integration case was removed, not encoded or renamed to hide
its marker. No separate new real-Git end-to-end bypass case is claimed; deleted
files and skip changes retain real-Git end-to-end rejection tests. This boundary
does not change or exempt any production detector rule.

## Incremental development versus final verification

During a Work Item, inspect `ai-cockpit verify --repo <repo> --work-item <id> --plan-only`
and select affected canonical execution IDs with `--node <id>`. A declaration ID
still selects its full expansion; a package node selects only that package.
Repeated, overlapping and unknown selections are rejected. Native partial attempts
retain source/command bindings and selected/omitted coverage. They do not replace
full verification evidence or combine different revisions into a passing chain.
After fixes settle, omit `--node` and use `--fresh` to execute the entire final
candidate once, without either native or profile cache reuse.

For CI development checks, the existing quality workflow has a manual
`development_check` selector: cheap prechecks or one literal workspace package.
Only repository-owner dispatch and rerun from a branch may use this route. Mac
additionally requires `main` and uses the repository's self-hosted macOS ARM64
runner; development branches use local targeted tests or hosted Linux/Windows.
This trusts the reviewed main code; checkout credential removal does not isolate
the Mac's existing keychain, gh credentials or SSH agent. Linux and Windows use fixed hosted
runner types. Commands are fixed and package membership is checked against Cargo
metadata. Results are explicitly `development_partial`, include the exact SHA,
and are retained as artifacts even on failure. These are not required full-CI
checks. Re-running failed jobs on the same SHA may use GitHub's native rerun;
results across different commits must never be combined as final all-green.
Final normal PR/main CI still runs its unchanged canonical route on one candidate.
