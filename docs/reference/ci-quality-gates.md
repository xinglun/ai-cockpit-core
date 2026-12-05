---
author: AI Cockpit maintainers
title: CI Contract-aware quality gates
description: The dynamic CI route and its Rust-native Contract gate.
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: pending-clean-source-verification
---

# CI Contract-aware quality gates

AI Cockpit uses a resource-aware quality route. The route is dynamic, not a
promise that every change always runs the most expensive profile:

- `light` is the focused route for documentation-only changes;
- `standard` adds source/test and workspace checks;
- `strict` is required for governance, workflow, release-owned, high-risk, and
  unknown surfaces.

The stage floor and risk escalation can raise a profile. A requested profile
can only raise the automatic result; it can never lower it. The canonical
manifest remains the list of commands, while the route receipt binds the
manifest, Git base/head, changed paths, Contract path/digest, and ordered gate
IDs.

Before enabling this workflow for pull requests, ensure the trusted base
commit already contains the Rust `__resolve-work-item` command. CI builds
and checks the resolver from that pinned base. A pull request cannot supply
the resolver used to check itself.

## Rust authority and Python shadow

For a standard or strict pull request with an active Contract, CI runs the
read-only Rust gate before repository commands:

```text
Python route/manifest plan
        ↓
Rust Contract gate (authority, no .ai writes)
        ↓
Python gate runner and Cargo/static checks (shadow comparison)
```

The Rust gate validates the regular Contract file, repository identity, base
revision, current snapshot, typed Contract invariants, policy-bound
intent/scenario/operation/stage route, and the current Agent-Risk/preflight
projection. It emits `repository_contract_quality_gate` JSON with a stable
receipt digest, decision state, verification tier, and evidence assurance.
Yellow or red output exits non-zero and cannot authorize repository commands.

This is an entry gate, not a lifecycle-completion gate. `requiredEvidenceClasses`
remain lifecycle requirements, but the evaluator is stage-aware: preflight,
checkpoint, verification refresh, and `finish` enforce only evidence that can
authorize the current source-verification boundary. Evidence produced only by
later release, public-adopter, close, or cleanup stages is enforced by
`archive`/`close`, where it can actually be obtained. This prevents `finish`
from depending on facts that do not exist until a future stage.

The `requiredEvidenceClasses` field has a fixed vocabulary. The supported forms
are `verification`, `verification_receipt`, `verification-receipt`,
`delegated:<provider>`, `delegated_evidence`, and `external_evidence`. Lifecycle
stage labels such as `public-install`, `public-upgrade`, `release-close`, or
`cleanup` are not evidence classes and are rejected by `start`, Contract
amendment, and `preflight` before source verification begins. Those later-stage
facts remain enforced by the lifecycle boundary that can produce them. A
historical archived Contract with an older label remains readable and is never
rewritten automatically; recover it with a bounded Contract repair or successor
that declares the supported class and collects the corresponding evidence.

When more than one class is declared, every class is evaluated. For example,
`verification` plus `delegated:github` requires both a valid verification
receipt and valid GitHub delegated evidence; satisfying one does not short-circuit
the other.

When a human preflight review is required, an entry gate reuses the canonical
preflight decision digest recorded by the Work Item Summary. The stage-specific
quality projection does not create a second review binding; a Contract or
source-snapshot change still invalidates the review and fails closed.

The Python route and runner remain during this convergence phase. A future
batch may remove duplicated policy only after hosted shadow comparisons prove
semantic agreement. This gate does not implement the reference source's full
workflow matrix, dependency planner, or release-preflight sequence.

The quality workflow runs on Pull Requests and on `main` pushes; feature-branch
pushes are intentionally covered by the Pull Request workflow only, so one
commit cannot create two competing quality verdicts. For a push event with one active Contract, the route uses that Contract's
recorded base revision rather than `github.event.before`; this keeps push
checks aligned with the same Work Item/PR base and prevents duplicate false
failures while the pull-request event remains the review authority.

## Run convergence and transition boundary

Pull Request runs share a workflow/PR concurrency group and set
`cancel-in-progress` only for the Pull Request event. A newer commit therefore
supersedes an older PR run, while `main` pushes and the immutable release
workflow are not cancelled by this policy. The dynamic route is planned in a
small first job; documentation-only (`light`) routes skip the Windows and V1
oracle jobs, while `standard` and `strict` routes retain them. This is a cost
selection, not a reduction of the required checks for a selected profile.

Before selecting gates, the route inspects an active Work Item Summary when it
exists. A checkpointed or finish-ready item must have exactly one checkpoint,
and a finish-ready item must have a green preflight. Failed, stale, malformed,
or impossible transition markers stop the route before hosted repository gates
run. The failure is reported with a stable code such as
`lifecycle_transition_invalid` or `lifecycle_transition_stale` and a bounded
remediation; the route never turns an unknown state into permission.

The gate runner captures command output instead of replaying every fixture's
expected negative diagnostic. A failed report contains one de-duplicated
`failureRoots` entry per root code, the affected gate ID, and a remediation;
raw command output is not a second failure count. Passing repository-gate
receipts keep their existing schema so they remain valid post-finalize
evidence.

Hosted repository verification limits each ordinary gate command to 900 seconds.
The workspace package gate applies its own budget to each Cargo group; the
Linux quality workflow also caps the combined gate step at 180 minutes. A
timed-out gate fails with its ID and diagnostic; dependent gates cannot pass
on missing evidence.

If workspace package tests fail, the package receipt records the failed package,
exit code, and a bounded diagnostic tail, and the gate receipt carries those
facts for the first recovery diagnosis. `reference_inventory_mismatch` is
reserved for the canonical reference-inventory gate; words appearing in an
unrelated test failure do not change its root classification.

Runner reports additionally bind `executionOrder`, `launchedGateIds`, and
`reusedGateIds`. A preflight error is written before any gate command starts;
execution checkpoints are written atomically after each gate. Dependency
failures block only dependent gates. After resolving an interruption or failure,
rerun the selected gates. Reports retain the checkpoints and timeout diagnostics.

Development impact checks execute the affected gates through Rust `local-gates`.
They retain the bound impact plan, gate results, and interruption checkpoints.
The per-gate timeout defaults to 300 seconds locally. Hosted development explicitly
allows up to 900 seconds per gate within its existing job deadline.

The same route and transition boundary is inherited by an adopter repository
through its own `.ai/` and Contract. The shared Runtime and the policy
manifest are external; Work Item state, evidence, and failure receipts remain
repository-local and are never shared with this project.

## Source-oriented snapshot identity

The repository snapshot identity is source-oriented and repository-bound: the tracked source tree
and non-`.ai` working-tree facts are bound, while Git `HEAD`, absolute
worktree paths, and governance-only `.ai/` commits are excluded. This allows a
verified receipt to survive the normal commit of its Contract, Summary, and
Outcome records without allowing a source change to reuse stale evidence.

## Evidence and release boundary

The CI gate is a source-built check for the reviewed change. Its Runtime
identity is recorded for diagnosis, but it is not a public Release artifact.
Release and adopter acceptance still require an immutable downloaded tag,
archive/binary checksums, SBOM/provenance, and the published-artifact harness.
The CI gate never writes `.ai/` Contract, Summary, checkpoint, verification,
or decision records; lifecycle commands remain the only authority for those
mutable records.

The same boundary applies to an object project: the shared Runtime is external,
every request carries an explicit `--repo`, and repository evidence is isolated.


## Cheap prerequisites and bounded Windows partition

CI `route` runs the Rust launcher at `tests/ci/repository-prechecks/Cargo.toml` before shared Rust compilation.
Release input planning checks its workflow source before its first resolver
build; release preflight checks the exact immutable release-source checkout
before building the route tool. These reuse the existing source-local checks,
including older sources that lack the new wrapper. Hosted execution uses the
same barrier before declared commands. The canonical manifest retains every
previous gate and adds a cheap prerequisite and its regression; every selected
gate depends transitively on that barrier. Failure means blocked dependent
commands, never passed coverage. Source, manifest, route and command bindings
remain required; a stale or foreign passed report is not an implicit reuse.

`windows-runtime-suites` has two isolated siblings, `boundaries` and
`repository-library`, with `max-parallel: 2` and `fail-fast: false`. All thirteen
original Rust commands execute exactly once, including the complete repository
library and strict workspace Clippy; no test subset replaces full coverage.
Each success-only marker binds its suite, repository, run/attempt and original
source/tested revision receipt. Diagnostic revision uploads still run on failure.
The stable `windows-runtime` check succeeds only when the entire matrix succeeds
and both exact same-run artifacts and success markers agree. Missing, failed,
cancelled or foreign records fail closed; a light route skips the Windows work.
No test-result cache or new action/credential is introduced.

Measure benefit only after equivalent real CI runs: compare the same route,
full command set, runner/toolchain and source/native lane, recording route,
quality, both suite and aggregate durations plus end-to-end wall time and summed
runner time. Compilation may repeat across isolated suites. Structural
parallelism is implemented; actual speedup and cost remain unmeasured until
comparable authorized hosted evidence exists. An active implementation run and
a documentation-only closeout run are not interchangeable baselines.

## Hosted Work Item bootstrap

This source-only distribution ships no trusted hosted caller provider. On an
active Work Item route, CI requires a Contract `governanceProfile.taskAuthorization`
policy and the `bounded-task-authorization` Runtime capability, then stops with
`task_authorization_bootstrap_blocked` because no authenticated caller provider
is integrated here. The protected verifier is not started. A maintainer must
provision the repository policy and integrate an independently trusted caller
source before enabling that execution path. CI actor names, conversation text,
and generated caller files are not authorization evidence.

For a default-branch pull request with an active Contract, once this job is
admitted and produces a fresh same-job verification receipt, the Rust
repository gate checks documentation governance using the matching Contract
gate report and the tested merge checkout. The active Contract and Summary must
match the PR source, and the only generated change allowed in the observed
governance paths is that job's verified receipt.

## Optional cognitive-benefit corpus

Historical Work Item selectors are not embedded in the source distribution. The
optional historical evaluation reads an explicit
`.ai/evaluation/cognitive-benefit-cases.json` file with schema version `1` and
exactly one `workItemId` for each of these task names: `normal-completion`,
`verified-pending-human-decision`, `scope-exceeded`,
`evidence-expired-or-identity-mismatch`, `test-weakening-signal`,
`unverified-scope`, and `historical-closed-task`. The selected IDs must be
unique and use the `WI-` identifier form. No selector file means the optional
corpus is unavailable and claims no coverage. A complete valid selector file
whose selected archives are all absent has the same unavailable/no-coverage
result. A partial, malformed, unsafe, or unreadable selection, or a corpus with
only some required archives, fails the gate. The direct Rust cognitive-benefit
evaluation requires a valid selector file; it does not infer a corpus from old
source constants.
