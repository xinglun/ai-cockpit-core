---
author: Ray
title: Test architecture
description: Layered, negative-first verification and quality-gate ownership in the Rust project.
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - layered_verification
---

# Test architecture

[English](test-architecture.md) · [简体中文](test-architecture.zh-CN.md) · [日本語](test-architecture.ja.md)

Verification is layered and negative-first. A layer is reported as verified
only when the repository contains explicit evidence for it; an unavailable
layer is `not_applicable` or `unknown`, never silently green.

| Layer | Rust evidence boundary |
| --- | --- |
| Protocol/schema/state machine | `cargo test --workspace`, typed protocol tests, lifecycle and property regressions |
| Repository transaction and lifecycle | repository/CLI integration tests for attach, Contract, checkpoint, verify, finish, archive, close, recovery, and isolation |
| Verification executor | bounded argv execution, worker limits, reuse identity, failure retention, and scope tests |
| Security/adversarial | conformance and absurd-case fixtures, path/symlink/identity tampering, prompt-injection and weakening regressions |
| Hosted platform | GitHub Actions Windows/runtime and V1 semantic oracle checks; provider state remains external evidence |
| Release/adopter | immutable public archive, checksum/SBOM/provenance, fresh adopter and N-1 upgrade harnesses |
| Documentation/governance | tri-language metadata, parity, inventory, status-promotion, and governance-integrity checks |

Development CI selects checks from the actual Git diff and registered dependencies. A skip is not evidence of passing. Release runs its full required plan from scratch. See [CI and Release evidence](ci-release-evidence.md).

Local checks prove repository facts only. They do not prove provider approval,
enterprise identity, complete external-consumer compatibility, or universal
test coverage. Reports under `target/` and generated receipts are evidence
outputs and must not be hand-edited.

For repository proofs that reject configured Git filters, run the exact test in a child without system or global Git configuration. This isolates Git LFS settings without changing the shared process environment. The child runs the case once.

For interrupted publication, compare recovery with the records at the start of publication. Verification has already recorded its processes in the Summary. Compared with the earlier snapshot, only the Summary fields `processCleanup` and `updatedAt` may differ. All other records must match byte for byte.

Evidence readback only observes data. It never triggers recovery, application writes, publication or approval. MCP reads one request followed by EOF and hashes the original bytes including formatting and the final newline. In memory, `ordinary_receipt_readback` compares only `attempt_id` and `receipt_digest`. The synthetic `ordinary_rule_readback_observation` compares only tip, rule, endpoint, repository and reference, independently of receipt format. Neither opens a journal or sends changes. In `ordinary_verification_file_reopen`, digest-only publication omits the `receipt` key. Reading the gate ledger decides neither admission nor retirement.

In the branch fixture the checkpointed work item on `agent` covers `notes.txt`, and the development base publishes `rules`. Intake checks project support. Approval applies only to the exact request and commit. Retrying grants no approval and a decision on another request cannot carry over. A work item cannot clear or weaken a rule on its own. The capacity fixture resubmits the unchanged rule after the synthetic owner approves the pending request. Tightening protection needs no decision in the retention fixture.

On macOS, a new provider stub can take longer to start than the observation budget allows. The fixture runs it once without arguments and checks for exit code 3 before observation.

The archive test compares the export with the pinned tree without unpacking it. Root export exclusions do not determine editorial responsibilities. Sending one request at a time keeps both pipes bounded on large trees.

Composition reads Git within a fixed budget. A busy host can exhaust that budget before the rule under test runs. The fixture retries only a bounded deadline refusal, at most four times.
