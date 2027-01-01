---
author: Ray
title: Verification cost observation
description: Explain the advisory cost estimates and execution observations used to optimize verification safely.
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Verification cost observation

AI Cockpit exposes verification cost as an auditable, advisory projection. It
reports planned nodes, nodes executed, reusable nodes, resource units,
elapsed time, processes spawned, and observed parallelism. A cost projection
never changes `VerificationTier`, `EvidenceAssurance`, policy requirements,
protected gates, or the final governance result.

## Two independent dimensions

Verification strength and evidence assurance remain separate:

- `VerificationTier`: `T0`, `T1`, `T2`, or `T3`.
- `EvidenceAssurance`: `SelfDeclared`, `RepositoryVerified`,
  `ProviderVerified`, or `EnterpriseVerified`.

Fast execution is not stronger verification, and a high tier does not imply a
provider or enterprise assurance level. Policy and protected-gate references
remain the source of required verification; the cost observer only records
what was planned and what actually ran.

## Estimate and observation

`VerificationExecutionPlan::cost_estimate` reports an estimate before
execution. `VerificationReceipt::cost_observation` projects execution facts
afterward. Both include a schema version, explicit confidence, and an
`advisoryOnly` marker. When worker/resource budgets, execution state, or
repository/Runtime identity are unknown, confidence is `partial` or `unknown`;
unknown measurements never become a green governance result.

Reuse and affected-verification reductions are observable facts. They do not
authorize skipping a protected node or a node required by policy. Physical
execution reuse also remains separate from per-Work-Item evidence receipts;
each Work Item must receive its own identity-bound receipt.

## Single and parallel work

The observation supports both a single Work Item and independent parallel
nodes. `maxConcurrentProcesses` records observed concurrency; it is not a
promise or a performance target. Resource budgets and dependency readiness
still bound execution, and protected nodes remain executed even when a cost
estimate is incomplete.

The engineering order is:

> **Verification Truth before Verification Cost.**

First preserve policy, tier, assurance, scope, evidence identity, and
protected gates. Only then use cost facts to reduce unnecessary execution
work. No hard latency or throughput target is an assurance claim.

## Development impact selection

Incremental selection needs a complete, explicit input map for every gate in
the admitted route. An empty input list is valid only for an always-run gate.
Missing declarations or ambiguous changed paths preserve the full route. The
result describes development coverage and does not authorize reuse or serve
as a CI execution receipt.

## Maintainer contracts

### cockpit-verification / composition

**`OwnerInterruptionGuard`.** Captures SIGINT while an admitted composition is active so it can stop the
verifier, persist the signal, and clean up before returning to the caller.

**`is_coherent_successful_terminal`.** Whether this attempt is internally coherent enough to be projected or
reused as a successful terminal composition.

**`run_composition_with_supervisor_receipt_and_parent_catalog`.** Native repository adapter. The catalog is acquired through its pinned,
bounded store reader. This does not accept evidence from a CLI JSON import.

**`TestCompletedWorktreeObservation`.** Test-only final worktree observation for selected pure cache fixtures.
The production observer remains authoritative for recovery and retry.

**`deterministic_command_read_paths`.** Return file reads only for commands whose read set follows directly from
their executable and argv. Shells, scripts, absolute paths, and command
wrappers remain executable but are never reused without a bounded read set.

### cockpit-verification / gate_plan

**`read_hosted_evidence`.** Read a relative same-job evidence file through pinned no-follow directory
descriptors. Hosted receipt validation is supported only on Unix; the
normal gate-plan path remains available on every platform.

**`execution_order`.** Deterministic topological execution order.  Unlike
`requiredGateIds` (the manifest's canonical set order), this order
prioritizes cheap policy barriers before performance and workspace
commands while preserving every declared dependency.

### cockpit-verification / lib

**`supervisor_pipe`.** Shared Unix pipe mechanics only. These operations confer no process-tree,
authority, receipt-validation or protocol-state assurance.

**`observe_owned_child_exit`.** Observe an exclusively owned direct child without releasing its PID.
ECHILD is ownership loss, never evidence of a clean descendant tree.

**`PerformanceSample`.** A machine-readable measurement captured by a repository-local performance
fixture.  The identity fields are intentionally required: a timing value
without the runtime and repository that produced it is not release
evidence and must not be used by a gate.

**`PolicyPlannerInput`.** Input to the policy-driven verification planner.  The planner consumes
explicit policy layers; it never invents a T3 requirement from an
operation name or silently treats T3 as provider/enterprise assurance.

**`plan_policy_requirement`.** Resolve the required verification truth from explicit policy/stage/gate
inputs.  Missing policy input or missing traceability is an error rather
than a default T3 (or a green plan).  Higher tiers and assurance levels
are merged independently by the protocol policy overlay rules.

**`bind_intent_scenario_route`.** Bind human-declared Contract facts to an already policy-derived plan. The
route validator never parses implementation text, infers authority, or
creates a tier requirement. It only proves that required intent/scenarios
and the requested operation/stage are present before execution.

**`VerificationExecutionRecord`.** A bounded attempt record is the durable execution boundary between an OS
process and a Runtime verification receipt.  The output bytes are kept in
bounded hexadecimal form so non-UTF8 diagnostics remain recoverable while
the output digest continues to bind the complete captured identity.

The directly observed command result, separate from formal verification.
Old records omit this field and must not be upgraded by inference.

On macOS, success covers only the WI-managed process. This advisory
never certifies closure of an unregistered escaped descendant.

**`cleanup_uncertainty`.** Why cleanup cannot be asserted. A successful command exit does not
make this uncertainty disappear or authorize receipt reuse.

**`DiagnosticSummary`.** A human-readable grouping of equivalent compiler diagnostics. This is a
presentation projection only; the original per-node execution records stay
authoritative and retain their complete bounded output bytes.

**`summarize_diagnostics`.** Decode and de-duplicate compiler diagnostic roots for human output while
leaving every execution record, including non-UTF8 stderr, untouched.

**`VerificationCoverageManifest`.** Identity-bound coverage facts for a partitioned project verification.  A
package node is only meaningful together with the exact source command and
metadata digest used to derive the partition. Each partition runs the source
program. Pinning one program identity keeps the manifest's command environment
consistent with execution.

**`affected_verification_plan`.** Compute the conservative affected-node projection. Complete graphs
return only the changed nodes and their known descendants. Partial
graphs retain that deterministic set but escalate those nodes to T2;
unknown graphs conservatively include every node and remain visibly
unknown. This is cost planning, not a policy override.

**`with_cleared_environment`.** Start the child with an empty environment before applying the explicit
values supplied through `with_environment`.

**`with_resource_weight`.** Assign a resource weight used by the bounded scheduler. Zero is
rejected at execution time so malformed plans fail closed.

**`with_timeout_seconds`.** Set the finite execution deadline for this command. The planner and
executor validate the value before any child process is spawned.

**`input_identity`.** Capture from this exact prepared Command, before it is moved to the executor.
No identity filtering or sorting changes command_digest semantics.

**`full_effective_environment_digest`.** Full effective child environment on platforms with exact key identity.
Values never leave this method; unlike the profile projection, no
session variables are removed. The explicit vector has its separate
order-sensitive digest in `input_identity`.

**`cost_estimate`.** Return an advisory cost estimate.  It never changes the selected
action, tier, assurance, or protected-node semantics of the plan.

These fields are omitted from an in-memory execution receipt and are
populated only when the receipt is persisted as Work Item evidence.
Persisted evidence validation requires all four fields, so a raw
execution result cannot be mistaken for repository-bound evidence.

One record for every process the bounded scheduler actually spawned.
Historical receipts may omit this field; current formal verification
emits it so exit status, logs, and timing cannot be lost between the
child process and lifecycle evidence.

**`plan_receipt`.** Optional route projection.  It is presentation/evidence metadata and
never substitutes for policy or human authority.

**`cost_observation`.** Materialized advisory cost facts for consumers that only receive the
merged verification receipt.

**`cost_observation`.** Project execution telemetry into an advisory cost observation.  This
method never changes `passed` or any governance decision.

**`validate_cost_observation`.** Validate a persisted cost projection against the execution receipt.
Cost is advisory telemetry, but a forged cache must never be accepted
as if it were a fresh observation.

**`VerificationPlanReceipt`.** Identity-bound projection of the route selected by policy and executed by
the verification scheduler.  It records facts and monotonic escalation;
it does not grant authority or turn speed into assurance.

Optional identity bindings are omitted by legacy/in-memory receipts,
but are required on a policy-routed Work Item receipt.  Keeping these
fields optional preserves deserialization of historical receipts while
allowing lifecycle validation to fail closed for new routed evidence.

**`PhysicalExecutionKey`.** Identity of work that can be shared physically.  Work Item identity is
deliberately absent: authorization belongs to the receipt binding below,
never to the physical execution cache key.

**`PhysicalSingleFlightCoordinator`.** In-process single-flight coordinator keyed only by PhysicalExecution.
Callers must create a separate `WorkItemEvidenceReceipt` after receiving
the shared result; the coordinator never stores or returns authorization
evidence for a Work Item.

**`SingleFlightKey`.** Identity used to coalesce concurrent verification requests. Every field
is explicit so a request from another repository, Work Item, runtime, or
command can never observe a different request's result.

**`SingleFlightCoordinator`.** In-process single-flight coordinator. It is deliberately an ephemeral
optimization: no result is persisted or treated as evidence by this type;
callers still persist and validate the returned receipt through the normal
repository evidence path.

**`execute_bounded_with_process_observer`.** Execute bounded verification commands while reporting each child process
group's start and finish to a caller-owned durable observer. The callback
runs after process creation and before the command is allowed to complete;
a callback failure fails that command closed.

**`ProcessAdmissionCheck`.** A caller-owned gate for accepting a reused composition result. The caller
runs `accept` exactly once while its admission synchronization is held, or
returns an error without accepting the result.

**`ProcessStartGate`.** A caller-owned gate that holds required synchronization through the actual
`Command::spawn` call and invokes `spawn` exactly once after admission.

**`SupervisorCleanupContext`.** Exact executable used to start one isolated verification-command supervisor.
The supervisor must be the same Runtime executable that admitted the parent
verification request.

**`with_process_cleanup_context`.** Bind a short-lived cleanup mailbox to one execution of one Work Item.
The mailbox is a request channel, not process identity or authority.

**`execute_bounded_with_process_observer_and_start_gate`.** Execute bounded commands with both durable process observation and a
caller-owned gate immediately around child creation.

**`execute_bounded_with_process_observer_and_start_gate_supervised`.** Execute through an isolated per-command supervisor while preserving the
caller-owned gate through the actual command spawn handshake.

**`execute_bounded_with_resource_budget`.** Execute with independent worker and resource limits. Resource units are
reserved before a process starts and released only after it completes;
dependency readiness and protected-node semantics remain unchanged.

**`CleanupUncertainty`.** A bounded cleanup diagnostic transported between the supervisor and parent.
Current uncertain attempts retain it in their execution records. It never
authorizes a reusable receipt or proves escaped descendants are absent.

**`VerificationSupervisorOutcomeWire`.** Private supervisor wire form. serde's internally tagged enum buffering
cannot deserialize `u128` fields through serde_json's Content visitor, so
the two full-width counters cross this private process boundary as
canonical decimal strings. They are restored losslessly before receipt
construction or digest calculation.

**`run_verification_supervisor_stdio`.** Entry point for the private CLI supervisor mode. One helper process owns
exactly one verification command. Linux descendant reaping is scoped to
this process and waits for its observed child PIDs only. On macOS the
directly owned child and original process group are bounded, but escaped
descendants cannot be proved absent and every spawned outcome is uncertain.

**`process_cleanup_mailbox_path`.** The digest names a WI-local temporary mailbox. It is a correlation key,
never a credential and never authority to signal a recorded PID.

**`request_process_cleanup_from_owner`.** Ask the still-running owner of an exact Child to perform one bounded
cleanup. A missing, expired, or malformed mailbox is Unknown. This never
signals the historical PID in the caller process.

### cockpit-verification / runtime_benchmark_scenarios

Pure, evidence-bound classification for the portable Runtime benchmark.
A label alone never proves a concurrent or resident-MCP measurement.

Native command input capture binds the actual effective environment without
serializing its values.
