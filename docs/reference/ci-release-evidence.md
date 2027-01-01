---
author: Ray
title: "CI and Release Evidence"
description: "Provider-derived CI and public Release evidence with explicit ownership."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
keywords: [ai-cockpit, ci, release, evidence]
---

# CI and Release Evidence

CI and Release records are delegated evidence. Their authority comes from the
hosted provider and the exact published artifact, not from a pull-request body,
Agent message, or local assertion that something “passed”. The Rust Runtime can
bind and validate those records, but it does not impersonate GitHub Actions or
an enterprise approval system.

## CI evidence

The versioned `tests/ci/repository_gate_manifest.json` and the CI route bind the
repository, Contract, base revision, head revision, ordered
gate IDs, and route/manifest digests. The final gate report records each
required gate and its result. A hosted adapter should additionally retain the
provider workflow run, job names, job conclusions, and exact head SHA.

Required jobs are an explicit set. A skipped or failed job remains in the
record; it is never omitted to make the aggregate look green. The aggregate
conclusion must agree with every job result and failure reason. A PR body or
human prose cannot replace a provider run, and a local fixture cannot be
promoted to hosted assurance.

Development CI selects checks from the tested Git change and its affected
inputs. An unproven impact widens validation rather than treating a missing
check as passing. Release independently runs the full registered set afresh;
it does not reuse development CI results.

For an independent clean-source Release, the accepted main CI is only the source anchor. The five native hosts (Linux x86_64/ARM64, macOS Intel/ARM64 and Windows x86_64) each run all applicable registered checks. The exact five host ledgers, including explicit sibling evidence for platform-only cases, must join under the same source tree, plan digest and run attempt before publication. A failed or missing check is not an exception. A Release fix stays on the release branch and triggers a fresh full Release; the immutable tag is created only after the join and delivery acceptance.

Check selection does not grant
authority: the Rust Contract gate still owns the repository-bound decision.

### Pull-request lifecycle lanes

The CI selector records a `selectionMethod`; quality checks it against the
event stage and Contract path before starting validation. An active PR Contract
uses candidate Runtime verification, the Rust Contract gate, and repository
package coverage that consumes the matching formal verification receipt. An
archived PR Contract uses the existing read-only Rust Contract gate on the
checked-out source, then runs repository gates and package coverage for the
current head without starting a new Work Item verification or reusing its
historical receipt. Ordinary PR and main-push routes retain their required
repository and package checks without a Contract receipt. An unknown method or
inconsistent event/Contract path fails before package execution; neither an
archive nor a missing receipt is permission to skip the Contract gate.

These lanes do not convert an earlier successful active-head run into evidence
for a later archived-head commit. Keep both provider runs and their exact head
identities, including failures, and decide merge readiness from the current
required jobs and receipts.

### Change and proof review evidence

No external service, repository variable or secret is needed. The guardrail
(`cockpit-guardrail`) compares the tested commit with the last accepted
baseline recorded under `tests/ci/guardrail/`. Every changed source must be
named by a change decision that was accepted and committed before the change,
and that afterwards accepts the exact committed content, by a reviewer who did
not implement it. The migration ledger is judged the same way, earlier decisions
are append-only, and a second chain start anywhere in the commit history is
refused (rewritten history is not detected). "Before the change" is established
from commit ancestry, which an author can rearrange. A changed pure rule needs a
registered Verus proof, a proven file keeps one while it exists, and a removed
rule needs its successor's proof or a declared withdrawal. A pure rule is
recognised only by its file name (`rule.rs`, `*_rule.rs`) or by a proof already
compiling it. A new or
changed repository gate must pass the admission rule, and its declared input is
checked only as far as the manifest shows something runs that could observe it.
A release also refuses every gate that has not been migrated. The report binds
the commit, its tree, the gate manifest, the formal specifications and the
pinned toolchain, and the formal job records its digest.

Run `cockpit-guardrail plan-digest <decision.json>` to identify the plan under
review. The digest covers the decision except its acceptance. Prior review fixes the ID, baseline, requirement, paths, obligation
kinds, gate IDs, retirements and scope corrections. Evidence and gate digests can follow. Root and docs Markdown
and guardrail records (baseline, decisions and reviews) count as source if
compiled in or targeted by a source symlink. The ledger always counts.
`RuleWithdrawn` dispenses with a successor proof only if no source file is added.

Each successor baseline must name its predecessor and pass verification against it.
The migration ledger must list each frozen gate exactly once and reject unknown IDs.
For each new gate, both the command selection and the obligation ID must be unique.
Admission requires independent acceptance and no existing witness for the same
physical fact or trusted structure. Unchanged admitted gates retain admission. A reviewed scope
correction to a frozen gate changes only `impactInputs` and drops only patterns
matching nothing. Retire frozen gates once their replacements are accepted. Do not reverse that acceptance. At retirement, a new admitted
gate or one covering the original command selection must carry physical or
trusted structure checks. Proofs or type boundaries carry logic and routing.

For each confirmed defect, identify the invariant shared by similar cases.
Enforce it where the data or rule is defined, and add a focused regression
that covers the class of failures.

Verus runs each registered positive phase and every negative configuration; a
counterexample is accepted only when it produces the intended assertion at the
exact source location.

Independence here is a process rule. The records, the judge and the CI step
that runs it all come from the candidate, so an author can write their own
acceptance or weaken the check, and the report states `process_only`. These
checks do not authenticate a person or establish physical Git, filesystem,
process or OS facts.

## Release evidence

The release workflow binds a version, tag, source commit, Cargo.lock digest,
target archive, executable member, checksum manifest, SBOM, and provenance.
Each target must have the expected archive layout and a checksum that is
recomputed from the bytes actually published. SBOM and attestation subjects
must refer to the same source and artifact identity. A tag or uploaded file by
itself is not a stable public Release.

Release evidence has separate states:

| State | Meaning | Authorization boundary |
| --- | --- | --- |
| `candidate` | A staged source/artifact record before publication. | May support review; does not prove a public Release. |
| `verified` | Provider evidence for an exact source commit with required jobs and assets passing. | May support the publication step; still not a published Release. |
| `published` | Verified evidence attached to the exact public Release and asset set. | Public publication fact, not enterprise certification. |
| `failed` | A provider or artifact check failed and includes its reasons. | Never authorizes `verified` or `published`. |

The post-release adopter harness adds a separate acceptance receipt. It binds
the downloaded immutable tag/artifact, binary and archive digests, isolated
repository identity, lifecycle evidence, and cleanup/isolation manifests. A
successful adopter receipt is evidence that this binary governed that adopter;
it is not proof that every technology stack or every enterprise environment is
covered.

## Ownership and failure

Local Runtime and manifest checks are repository evidence. Hosted run/job
results, merge observations, signing, SBOM publication, attestations, branch
protection, and enterprise approvals remain external or provider-owned
evidence. AI Cockpit records their identity, origin, assurance, collection time,
digest, validity, and raw reference when supplied; it never fabricates a
provider result.

Missing jobs, skipped/failed jobs hidden from the aggregate, head/base mismatch,
wrong artifact or SBOM digest, duplicate or missing checksum entries, malformed
JSON, or a release state without provider-bound evidence fail closed. Preserve
the failure receipt and source identity; do not rewrite an already published
Release as unpublished and do not reuse a failed receipt for a later version.

The same boundary applies to an adopter project: the shared Runtime is outside
the project, repository state is isolated under `.ai/`, and every command uses
an explicit `--repo <path>`.
