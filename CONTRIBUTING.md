---
author: Ray
title: "Contributing"
description: "Show contributors how to build, test, and verify changes to AI Cockpit itself."
audience: [contributor, maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Contributing

AI Cockpit is a Rust Runtime and repository-governance project. Contributions
should preserve the explicit repository boundary, fail-closed evidence rules,
and the reader-facing documentation route.

Before changing code, tests, documentation, CI, or governance files:

1. Read `.ai/README.md` and, when present, `.ai/glossary.md`.
2. Query the installed Runtime with an explicit `--repo` path.
3. Use one Work Item, one dedicated branch/worktree, and one reviewed PR.
4. Confirm the Contract's scope, out-of-scope boundary, authority, acceptance,
   evidence, and verification commands before implementation.
5. Stop for human review when preflight is `not_ready` or
   `needs_human_confirmation`; a successful command is not an authorization.

Keep the shared `ai-cockpit` binary external to governed repositories. Do not
copy Runtime code, use a source checkout as a release substitute, or modify
user-global Agent/MCP configuration. Repository-bound commands must carry
`--repo`, and generated status, receipt, archive, and decision records must be
written by the Runtime rather than hand-edited.

Add or update deterministic tests for behavior changes. Preserve unknowns and
historical evidence; do not weaken a gate to make a check pass. Use the
human-facing Outcome handoff with its 🟢/🟡/🔴 marker before finish, archive,
merge, close, or release progression.

## Build a local development Runtime

Contributors can build an executable from the checked-out source with the
workspace toolchain pinned in `rust-toolchain.toml`. This is a development build,
not an official package or release acceptance evidence. When reproducing an
older build, verify the source tag and follow the toolchain pinned by that source.

```sh
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
"$HOME/.local/bin/ai-cockpit" --version
```

On Windows PowerShell, use `cargo install --path crates/cockpit-cli --locked --bin ai-cockpit`
and then `ai-cockpit --version`. Cargo installs to the current user's bin directory.

## Rust Engineering Standards

Use the Rust toolchain pinned in `rust-toolchain.toml` for workspace and release
helper builds. For a historical source build, use the toolchain bound to that
source and its build evidence, not the current workspace or verifier toolchain.

Local proof runs and adopter use of Core's proofs are optional. Core's own
[quality](.github/workflows/ci.yml) and [release](.github/workflows/release.yml)
workflows require the [HCI proof gate](.github/actions/hci-formal/action.yml)
on eligible routes, subject to their event, mode and impact rules.
Core proofs under `crates/*/tests/formal/` use a separate verifier.
The [proof runner](tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs)
pins both the Verus release and its Rust toolchain. Run Verus with that toolchain
isolated from the workspace compiler.

These standards apply to first-party product code, tests, and maintenance tools.

### Workflow changes

For every new or changed workflow, bind its live entry points to native
regressions and the relevant Verus proof. Exercise affected CLI and MCP routes
with disposable data. Interrupt before and after each affected durable write
and interrupt recovery again. Where applicable, interleave concurrent
requests, revoke authorization, and drop the response after commit. Assert
that recovery resumes at the interrupted step, exits safely, or identifies
the human decision required. Assert that evidence survives, committed effects
are not repeated, and unrelated work can continue.

Test the gate itself by omitting a live entry, removing a required exit, and
adding a reachable automatic retry cycle. A valid success exit elsewhere must
not hide a cycle. Run affected checks during development and all checks for
release. A skipped check is not a pass. A Verus proof does not replace a
native interruption test.

### Required Rules

Apply the [Core single-file budgets](docs/reference/source-file-budget.md) to
new and existing code and documents. Repair red findings to green by separating
responsibilities and verify that the moved implementation remains in scope for
its original tests and gates.

- Write first-party executable product logic, tests, and maintenance tools in
  Rust. Documentation, declarative configuration, literal test data, and the
  minimal CI commands needed to invoke Cargo or established external tools are
  not implementation logic. Do not make Rust delegate first-party logic to
  another language.
- Keep explanations and rustdoc prose in standalone documentation. Preserve
  functional attributes, CLI help, literal data, and required license or
  attribution notices. See the [native safety invariants](docs/reference/native-safety-invariants.md)
  when changing native calls.
- Parse user, process, file, and serialized input at the boundary into domain
  types such as enums and newtypes. Use controlled constructors to reject
  invalid states, and keep unknown values explicit instead of silently
  replacing them with defaults. Use a named enum when a Boolean would hide a
  business decision or state, and distinct newtypes for values the caller could
  otherwise mix up.
- Use domain names and keep one business action per function. Separate
  scheduling, authorization, execution, and state management. CLI and MCP
  adapters should share an application use case when their behavior is the
  same. Lifecycle state has one authoritative writer.
- Return `Result` for recoverable input, filesystem, process, and other runtime
  failures, preserving useful context such as the operation and affected input.
  Use pattern matching or `?` instead of checking and then unwrapping. Do not
  use `unwrap` or `expect` for external or environmental values in production.
  If a locally established invariant cannot be expressed in the type system and
  its violation is a programming error, prefer an `expect` message that explains
  why the value must exist. In tests, put useful context in assertion messages
  so it is visible on failure.
- Do not introduce `unsafe` Rust. Preserve existing authorization and
  fail-closed checks; a test or migration is not a reason to weaken them.

### リリース終結処理

[release workflow](.github/workflows/release.yml) の `release_close` は、同じ
実行で作成・検証された Rust 証拠ライターを復元するか、固定されたワークフロー
ソースから構築して使用します。どちらも使えない場合は終結を保留とし、ジョブを
失敗させます。Shell で証拠を復元したり成功を記録したりせず、Rust ライターを
利用できる状態に戻してから、同じ実行を再試行してください。

### Defaults

- Follow the default Rust style and use `rustfmt`; do not add project-specific
  formatting rules without a demonstrated need.
- Prefer safe, synchronous code and existing standard-library or project
  facilities before adding asynchronous or parallel execution. Borrow the data
  rather than its container when the function does not need the container:
  prefer `&str`, `&[T]`, and `&T` to `&String`, `&Vec<T>`, and `&Box<T>`.
  Choose data layout and cloning based on measured costs rather than blanket
  rules. Use a loop or iterator chain according to which makes the behavior
  easier to follow.
- Keep public APIs narrow and evolve them in steps that preserve established
  contracts. Make a public function `const` only when compile-time use is an
  intended part of its contract. Add dependencies only when existing
  facilities do not fit the requirement.
- Start tests with the domain invariant and a focused regression. Use property
  tests when generated inputs meaningfully exercise an invariant, and snapshots
  for stable projections alongside behavioral assertions.
- During migrations, compare the actual entry points for successful and failed
  inputs, including exit status and failure order when callers depend on them.
  Keep the old entry point until its required behavior has a tested replacement.
- Example: if a verification command may have started but its durable receipt
  is missing, keep the attempt result unknown, do not retry automatically, and
  reconcile the attempt first.

### Verification

- Run `cargo fmt --all -- --check` for Rust changes.
- For a repository with task guides and agent documentation, run the standalone
  route check with `cargo run --locked --offline -p cockpit-verification --bin
  cockpit-task-guide-route -- <repository>`.
- The configuration scan excludes nested checkouts. Committed trees cannot
  contain a `.git` entry. The review tree only locates versions in the local
  object store. Only a successful empty lookup establishes absence. The
  Reader checks the independently reviewed ordered list of paths, lengths and
  raw digests. An export cannot assign editorial roles. Keep the original
  checks for unconfirmed or mixed roles and the engineering duties of README,
  published guidance and Work Item inputs. Source quality verifies the complete
  export before and after checking the budget and again after the Reader.
- Run `ai-cockpit local-gates --repo <checkout> --manifest tests/ci/repository_gate_manifest.json --base <reviewed-ancestor>`
  for the local route. Local, hosted, and release source preflights scan every
  committed Rust source file in the candidate, including untouched files.
  Rust lexical analysis distinguishes comments and documentation attributes
  from literals. The exact per-file MIT license header remains permitted.
  The Python and shell script policy still compares against the reviewed base.
  Markdown, declarative configuration, and literal input data in non-Rust files
  are outside the Rust comment check.
- Run `cargo clippy --locked --workspace --all-targets --all-features -- -D
  warnings` when the environment supports the workspace build, plus the locked
  tests relevant to the changed behavior.
- The [quality workflow](.github/workflows/ci.yml) and its
  [repository gate manifest](tests/ci/repository_gate_manifest.json) define
  which profiles run formatting, Clippy, and workspace tests.
- Follow the [Rust Style Guide](https://doc.rust-lang.org/style-guide/) and
  [Clippy documentation](https://doc.rust-lang.org/clippy/). Reuse existing lints
  for specific patterns, such as `ptr_arg` and `borrowed_box`. Do not enable a
  broad lint bundle, create a separate style gate, or enforce domain semantics
  through spelling checks. Keep those guarantees in types and behavioral tests.

After a PR is merged, verify the merged head, archive and decision receipts,
default-branch synchronization, clean relevant worktrees, and exact branch
removal. Release and upgrade claims must use immutable published artifacts and
retain their acceptance manifests.

For security reports, use [SECURITY.md](SECURITY.md). For the user-facing
project route, start with [README.md](README.md).

### Local development package subsets

For an existing local impact JSON containing changed paths, the source Runtime
can produce a development-only package plan and execute its strict subset:

```sh
ai-cockpit __workspace-package-tests --repo . --impact impact.json --report package-plan.json
ai-cockpit __workspace-package-tests --repo . --impact impact.json --plan package-plan.json --report package-report.json
```

Execution recomputes the plan against current Cargo metadata. The result is
partial development coverage. The canonical hosted receipt-aware gate has its
own entry point.

## Dependency advisory gate

The dedicated Dependency audit CI job scans the entire lockfile for every pull
request and main push. Release source quality audits the immutable release
source before package builds or publication. Both use the same provisioning
step. For an offline local check, provision official `cargo-audit` with
`cargo install cargo-audit --version 0.22.2 --locked` and a clean checkout of the
[RustSec Advisory Database](https://github.com/RustSec/advisory-db) in the
trusted gate environment. Set `AI_COCKPIT_CARGO_AUDIT_BIN` and
`AI_COCKPIT_RUSTSEC_DB` to their absolute paths, then run
`cargo run --locked --offline -p cockpit-cli --bin ai-cockpit -- __dependency-audit`
from the repository root.
Refresh the database outside the gate, which runs offline and requires a HEAD
commit at most seven days old. This gate checks known security advisories,
not registry yanks. An unavailable or stale advisory database produces a yellow
`needs_human_decision` result with exit status 3. It records that the lockfile
was not scanned and keeps the operation paused. The report shows the reason,
affected operation, repository, and the lockfile digest when a valid lockfile
is available. You can end the
interaction with the operation still paused. Keep the original JSON and
standard error locally, or keep the failed job log in CI. After restoring the
prerequisite, use the reported retry command in the same checkout or rerun
the failed audit job for the same revision. Save the retry result separately.
If a retry remains incomplete, hand the evidence to the responsible maintainer.
If hosted provisioning cannot establish the source, verify the Runtime, or
prepare the runner workspace, the job emits a `provisioning_unavailable`
report and exits with status 2. The report includes the lockfile digest only
when the selected lockfile was available and valid. Keep the job paused or
rerun the same revision after the maintainer restores the reported prerequisite.
A missing tool or lockfile remains an incomplete audit, and confirmed
vulnerability findings still block the operation.

When an offline scan exits successfully with neither a report nor diagnostics,
the gate rechecks once if the trusted database is still clean and on the same
fresh revision. It reuses the captured lockfile, scanner and database. The
first attempt and lockfile digest remain in the audit log. If the recheck
cannot establish a complete result, the gate keeps the operation paused.

An application that injects a trusted audit recovery host may explicitly enable
`allow_unavailable_database_v1` for a bound audit request. The default CLI
and hosted job keep the gate paused when the scan cannot run. The policy
applies only when the advisory database is missing or stale before the scan.
A confirmed finding or an incomplete scanner report remains blocking.

The host verifies the approver's dependency risk role and the human event in
its existing authority source. It matches the policy version, action,
operation, repository, clean source snapshot, lockfile digest and attempt ID.
A request or environment value identifies scope and carries no authority.
The host may confirm consumption only after it checks current policy, role,
expiry, revocation and known blocking findings and atomically records the
one-time use in its authority ledger. The audit rechecks the bound source and
lockfile at that boundary. If they change after consumption, the operation
stays paused and the report records the spent approval. A permitted
continuation emits `scanState: unknown` and
`disposition: authorized_continuation` with the approval evidence. Any changed
source or later attempt needs a new scan or separately bound authorization.

## Read-only GitLab merge observations

An application with an existing authenticated GitLab connection can use
`cockpit_agent::gitlab_observation::GitlabProjectScope::observe_merge`. Bind the
HTTPS instance, numeric target project, branch and local tracking remote from
trusted application configuration. Supply the source project, MR IID and reviewed
source SHA from the existing review binding. Use a connection that disables
redirects and limits response size and duration. The adapter passes only
instance-relative API paths. Unknown results stay pending and can be rechecked
through the same observation method. This application observation cannot be
imported as provider-authorized finalization evidence.


A hosted application can supply an authorized GitLab finalization observer to
the existing Work Item finalization entry point. The default CLI has no
observer. The writer checks the current owner-bound task grant, archived
Contract, plan, both reviewed and landed MRs, exact project and ref, visibility
and observation freshness. It then records the source and sync observations and
the advancing ref observation using the existing immutable receipt selectors.
The repository checks the original grant and evidence again when reading the
record. Provider-verified GitLab finalization evidence cannot be imported
through the general evidence command.

The cleanup transition accepts a fresh `observed_absent` for the exact remote
ref after the retained record and verifies the existing local cleanup
postconditions. An unverified or present ref cannot support that transition.
The persisted observation establishes current absence. A claim about a
specific deletion operation requires its own independently verified receipt.

## Scoped macOS release creation

The Intel job sends the existing publication preflight to the shared Rust
release creator. It checks out the same trusted workflow source and keeps
its existing job authorization. The preflight binds the repository, tag,
source commit and exact manifest and checksum inventory. The creator accepts
only the selected archive, SBOM, manifest and checksum file, and uses
byte-identical copies of those assets for the new non-latest release.

An application may inject a separately authorized Apple Silicon provider.
The host confirms from its own read authority that there is no release at
the exact tag and that the tag resolves to the approved source commit.
Its grant covers the verified artifact provenance, destination repository,
plan, workflow revision, run and attempt, candidate files and acceptance
evidence. The host consumes the current grant atomically, checking expiry
and revocation in its authority ledger. Its executor must create a new
release atomically with respect to existence and must reject attempts to
append to or replace an existing release. An uncertain create result needs
provider reconciliation before another authorized attempt. The default
release binary and workflow have no Apple Silicon publisher or grant source.

## Optional source coverage

Install the tools only when running a coverage baseline. The workspace toolchain
is selected by `rust-toolchain.toml`.

```text
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked --version 0.9.4
```

See the [verification planner](docs/reference/verification-planner.md#source-code-coverage)
for usage and target repository policy.
