#![allow(dead_code)]

#[path = "linux_fanout_rule.rs"]
#[macro_use]
mod linux_fanout_rule;

use super::super::workspace_isolated_materialization_core as isolation;
use super::super::{
    AdmittedPhaseEvaluation, execute_admitted, execute_gate,
    full_fallback_admission::FullFallbackAdmission, gate_result, ordinary_workspace_lane::digest,
    read_capture, workspace_fallback_partition::WorkspaceFallbackPartition,
};
use super::*;
use cockpit_verification::{
    VerificationCommand, VerificationExecutionRecord, VerificationReceipt,
    task_output_capture_paths,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const MAIN_MARKER: &str = "COCKPIT_OWNED_MAIN_TERMINAL:";
const WORKSPACE: &str = crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID;
const MAX_OBSERVATION: usize = 2 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MainTerminal {
    schema_version: u32,
    nonce: String,
    challenge_digest: String,
    phase: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WorkspaceTerminal {
    schema_version: u32,
    nonce: String,
    challenge_digest: String,
    coverage_digest: String,
    coverage_json: String,
}

pub(super) struct LivePrefix(pub(super) BTreeMap<String, Value>, pub(super) Value);

impl LivePrefix {
    pub(super) fn run(
        prepared: &Prepared,
        admission: &FullFallbackAdmission<'_>,
        original_deadline: Instant,
    ) -> Result<Self> {
        let plan = &admission.partition;
        let order = plan
            .prerequisite_order
            .iter()
            .map(|id| (*id).to_owned())
            .collect::<Vec<_>>();
        let (result, interrupted) = execute_admitted(
            prepared,
            Some(AdmittedPhaseEvaluation {
                exact_route_digest: &prepared.route.receipt_digest,
                exact_manifest_digest: &prepared.route.manifest_digest,
                tested_revision: &admission.workspace_binding.tested_revision,
                order: &order,
                prefix_terminals: &BTreeMap::new(),
                remaining_deadline: original_deadline,
            }),
            execute_gate,
        )?;
        ensure!(
            !interrupted && Instant::now() < original_deadline,
            "ordinary prefix did not finalize"
        );
        let (observed, _) =
            collect_phase(&result, &plan.prerequisite_order, prepared, |_, _| false).with_context(
                || {
                    super::super::ordinary_diagnostics::prefix_failure_diagnostic(
                        &plan.prerequisite_order,
                        &result,
                        &admission.workspace_binding.tested_revision,
                        &format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                    )
                },
            )?;
        Ok(Self(observed, result))
    }
}

struct PendingPair {
    main_nonce: String,
    workspace_nonce: String,
    main_challenge: Vec<u8>,
    workspace_challenge: Vec<u8>,
}

impl PendingPair {
    fn mint(
        binding: &super::super::ordinary_workspace_lane::WorkspaceLaneBinding,
        prefix: &LivePrefix,
        deadline: Instant,
    ) -> Result<Self> {
        use rustix::time::{ClockId, clock_gettime};
        use std::io::Read;
        const MAX_CHALLENGE: usize = 32 * 1024;
        let mut entropy = [0_u8; 64];
        fs::File::open("/dev/urandom")?.read_exact(&mut entropy)?;
        let main_nonce = hex::encode(&entropy[..32]);
        let workspace_nonce = hex::encode(&entropy[32..]);
        let clock = clock_gettime(ClockId::Monotonic);
        let remaining_ms = u64::try_from(
            deadline
                .saturating_duration_since(Instant::now())
                .as_millis(),
        )?;
        let cutoff = u64::try_from(clock.tv_sec)?
            .checked_mul(1000)
            .and_then(|s| s.checked_add(u64::try_from(clock.tv_nsec).ok()? / 1_000_000))
            .and_then(|t| t.checked_add(remaining_ms))
            .context("owned phase cutoff overflow")?;
        let prefix_digest = digest(&serde_json::to_vec(&prefix.0)?);
        let binding = binding.reference()?;
        ensure!(
            (1..=cockpit_verification::workflow_structure::ORDINARY_LINUX_GATE_STEP_MILLIS)
                .contains(&remaining_ms)
                && main_nonce != workspace_nonce,
            "ordinary ownership requires one live original budget and distinct nonces"
        );
        let main_challenge = serde_json::to_vec(&json!({
            "schemaVersion":1,"nonce":main_nonce,"binding":binding,"prefix":prefix.0,
            "prefixDigest":prefix_digest,"cutoffMonotonicMs":cutoff,
        }))?;
        let workspace_challenge = serde_json::to_vec(&json!({
            "schemaVersion":1,"nonce":workspace_nonce,"binding":binding,
            "prefixDigest":prefix_digest,"cutoffMonotonicMs":cutoff,
        }))?;
        ensure!(
            main_challenge.len() <= MAX_CHALLENGE && workspace_challenge.len() <= MAX_CHALLENGE,
            "exact ordinary route exceeds fixed private input bound"
        );
        Ok(Self {
            main_nonce,
            workspace_nonce,
            main_challenge,
            workspace_challenge,
        })
    }
}

struct ExpectedLane<'a> {
    command: &'a VerificationCommand,
    nonce: &'a str,
    challenge: &'a [u8],
}

fn consume_owned_capture(
    capture: &Path,
    record: &VerificationExecutionRecord,
    expected: &ExpectedLane<'_>,
) -> Result<Vec<u8>> {
    let capture_record = record
        .task_output_capture
        .as_ref()
        .context("owned lane lacks live capture")?;
    ensure!(
        linux_fanout_execution_matches!(
            record.node_id.as_str(),
            expected.command.id.as_str(),
            record.command_digest.as_str(),
            expected.command.command_digest().as_str(),
            record.spawned,
            record.passed,
            record.timed_out,
            record.exit_code,
            record.termination_signal,
            record.cleanup_uncertainty.as_ref(),
            capture_record.complete,
            |left: &str, right: &str| left == right
        ),
        "owned lane terminal is not the exact live successful child"
    );
    let (stdout, stderr) = task_output_capture_paths(capture, &record.node_id);
    read_capture(&stderr, &capture_record.stderr, capture_record.max_bytes)?;
    read_capture(&stdout, &capture_record.stdout, capture_record.max_bytes)
}

pub(super) struct JoinedAggregate {
    request: Value,
    coverage: Vec<u8>,
}

struct JoinInput<'a> {
    plan: &'a WorkspaceFallbackPartition<'a>,
    prepared: &'a Prepared,
    prefix: &'a LivePrefix,
    lanes: [&'a ExpectedLane<'a>; 2],
    receipt: &'a VerificationReceipt,
    capture: &'a Path,
    deadline: Instant,
}

fn reconcile_owned_pair(
    input: JoinInput<'_>,
    permissible_no_launch: impl Fn(&GateDefinition, &Value) -> bool,
) -> Result<JoinedAggregate> {
    ensure!(
        input.receipt.passed
            && input.receipt.processes_spawned == 2
            && input.receipt.receipt_candidates.is_empty()
            && input.receipt.execution_records.len() == 2
            && input.lanes[0].nonce != input.lanes[1].nonce
            && input.lanes[0].command.id != input.lanes[1].command.id
            && Instant::now() < input.deadline,
        "ordinary workers did not produce an exact fresh pair"
    );
    let output = |lane: &ExpectedLane<'_>| {
        let record = input
            .receipt
            .execution_records
            .iter()
            .find(|record| record.node_id == lane.command.id)
            .context("owned lane result missing")?;
        consume_owned_capture(input.capture, record, lane)
    };
    let main = output(input.lanes[0])?;
    let workspace = output(input.lanes[1])?;
    let expected = [input.lanes[0], input.lanes[1]].map(|lane| (lane.nonce, lane.challenge));
    reconcile_terminals(
        TerminalInput {
            plan: input.plan,
            prepared: input.prepared,
            prefix: input.prefix,
            expected,
            deadline: input.deadline,
        },
        &main,
        &workspace,
        permissible_no_launch,
    )
}

struct TerminalInput<'a> {
    plan: &'a WorkspaceFallbackPartition<'a>,
    prepared: &'a Prepared,
    prefix: &'a LivePrefix,
    expected: [(&'a str, &'a [u8]); 2],
    deadline: Instant,
}

fn reconcile_terminals(
    input: TerminalInput<'_>,
    main: &[u8],
    workspace: &[u8],
    permissible_no_launch: impl Fn(&GateDefinition, &Value) -> bool,
) -> Result<JoinedAggregate> {
    ensure!(
        Instant::now() < input.deadline,
        "ordinary workers missed original cutoff"
    );
    let main = std::str::from_utf8(main)?;
    let line = main
        .lines()
        .last()
        .and_then(|line| line.strip_prefix(MAIN_MARKER))
        .context("Main terminal is missing or not last")?;
    ensure!(
        line.len() <= MAX_OBSERVATION
            && main
                .lines()
                .filter(|line| line.starts_with(MAIN_MARKER))
                .count()
                == 1,
        "Main terminal duplicated or exceeds capture bound"
    );
    let main: MainTerminal = serde_json::from_str(line)?;
    ensure!(
        workspace.len() <= MAX_OBSERVATION * 2,
        "workspace envelope exceeds capture bound"
    );
    let workspace: WorkspaceTerminal = serde_json::from_slice(workspace)?;
    ensure!(
        linux_fanout_lane_matches!(
            main.schema_version,
            main.nonce.as_str(),
            input.expected[0].0,
            main.challenge_digest.as_str(),
            digest(input.expected[0].1).as_str(),
            |left: &str, right: &str| left == right
        ) && linux_fanout_lane_matches!(
            workspace.schema_version,
            workspace.nonce.as_str(),
            input.expected[1].0,
            workspace.challenge_digest.as_str(),
            digest(input.expected[1].1).as_str(),
            |left: &str, right: &str| left == right
        ),
        "owned lane terminal is stale or not from its exact challenge"
    );
    let coverage = workspace.coverage_json.into_bytes();
    join_lane_results(
        LaneJoinInput {
            plan: input.plan,
            prepared: input.prepared,
            prefix: &input.prefix.0,
            phase: &main.phase,
            deadline: input.deadline,
        },
        coverage,
        &workspace.coverage_digest,
        permissible_no_launch,
    )
}

pub(super) struct LaneJoinInput<'a> {
    pub(super) plan: &'a WorkspaceFallbackPartition<'a>,
    pub(super) prepared: &'a Prepared,
    pub(super) prefix: &'a BTreeMap<String, Value>,
    pub(super) phase: &'a Value,
    pub(super) deadline: Instant,
}

pub(super) fn join_lane_results(
    input: LaneJoinInput<'_>,
    coverage: Vec<u8>,
    coverage_digest: &str,
    permissible_no_launch: impl Fn(&GateDefinition, &Value) -> bool,
) -> Result<JoinedAggregate> {
    let LaneJoinInput {
        plan,
        prepared,
        prefix,
        phase,
        deadline,
    } = input;
    let report: Value = serde_json::from_slice(&coverage)?;
    let planned = report["planned"]
        .as_array()
        .context("missing workspace package inventory")?;
    let groups = report["groups"]
        .as_array()
        .context("missing workspace group inventory")?;
    let unique_groups = groups
        .iter()
        .map(|group| group["id"].as_str().filter(|id| !id.is_empty()))
        .collect::<Option<BTreeSet<_>>>()
        .context("invalid workspace group identity")?;
    let inventory = report["targetInventory"]
        .as_array()
        .context("missing Cargo target inventory")?;
    ensure!(
        coverage.len() <= MAX_OBSERVATION
            && coverage_digest == digest(&coverage)
            && report["schemaVersion"] == 1
            && report["state"] == "passed"
            && report["coverage"] == "workspace_complete"
            && report["complete"] == true
            && !planned.is_empty()
            && !groups.is_empty()
            && !inventory.is_empty()
            && report["executed"] == report["planned"]
            && report["executedByCoverageRunner"] == report["planned"]
            && report["executedByHostedRuntime"] == json!([])
            && report["omitted"] == json!([])
            && report["verificationReceiptState"] == "not_provided"
            && report["processesSpawned"] == json!(groups.len())
            && groups.len() == unique_groups.len()
            && groups.iter().all(|group| group["state"] == "passed"
                && group["exitCode"] == 0
                && group["timedOut"] == false),
        "live Workspace capture is not exact complete native coverage"
    );
    let (main, mut launched) = collect_phase(
        phase,
        &plan.remaining_order,
        prepared,
        permissible_no_launch,
    )?;
    let mut gates = prefix.clone();
    launched.extend(gates.keys().cloned());
    for (id, gate) in main {
        ensure!(
            gates.insert(id, gate).is_none(),
            "duplicate main/prefix terminal"
        );
    }
    let workspace_def = prepared
        .manifest
        .gates
        .iter()
        .find(|gate| gate.id == WORKSPACE)
        .context("registered Workspace gate disappeared")?;
    let mut workspace_result = gate_result(workspace_def);
    workspace_result["state"] = json!("passed");
    workspace_result["exitCode"] = json!(0);
    workspace_result["workspaceCoverageDigest"] = json!(coverage_digest);
    ensure!(
        gates.insert(WORKSPACE.into(), workspace_result).is_none(),
        "duplicate workspace terminal"
    );
    launched.insert(WORKSPACE.into());
    let order = &prepared.execution_order;
    let results = order
        .iter()
        .map(|id| gates.remove(id))
        .collect::<Option<Vec<_>>>()
        .context("ordinary join is missing a canonical registered gate")?;
    ensure!(
        gates.is_empty() && Instant::now() < deadline,
        "extra terminal or expired final join"
    );
    Ok(JoinedAggregate {
        request: json!({
            "operation":"final", "reportPath": prepared.report_path,
            "route": prepared.route_binding,
            "impactHandoff": null,
            "executionOrder": order,
            "gates": results,
            "launchedGateIds": order.iter().filter(|id| launched.contains(*id)).collect::<Vec<_>>(),
            "reusedGateIds": [],
            "supplementalFailureRoots": [],
        }),
        coverage,
    })
}

fn run_admitted_fixed_pair(
    prepared: &Prepared,
    admission: &FullFallbackAdmission<'_>,
    workspace: &Path,
    capture: &Path,
    original_deadline: Instant,
) -> Result<JoinedAggregate> {
    use super::super::{
        is_post_merge_documentation_gate, ordinary_workspace_lane::verify_exact_source,
        source_only_terminal_records_unavailable,
    };
    let binding = &admission.workspace_binding;
    ensure!(
        prepared.is_hosted() && prepared.route == binding.route,
        "ordinary owner disabled for nonexact or nonhosted route"
    );
    verify_exact_source(binding, &prepared.repository, original_deadline)?;
    verify_exact_source(binding, workspace, original_deadline)?;
    let prefix = LivePrefix::run(prepared, admission, original_deadline)?;
    let setup = PendingPair::mint(binding, &prefix, original_deadline)?;
    let output = super::ordinary_owner::run_pair(
        &prepared.repository,
        workspace,
        [
            setup.main_challenge.clone(),
            setup.workspace_challenge.clone(),
        ],
        super::ordinary_owner::ProgressBinding {
            main_nonce: &setup.main_nonce,
            main_challenge_digest: &digest(&setup.main_challenge),
            workspace_nonce: &setup.workspace_nonce,
            main_gates: &admission.partition.remaining_order,
        },
        capture,
        original_deadline,
    )?;
    verify_exact_source(binding, &prepared.repository, original_deadline)?;
    verify_exact_source(binding, workspace, original_deadline)?;
    let verified = verified_hosted_impact_until(prepared, Some(original_deadline));
    let current = verified.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?;
    ensure!(
        current["receiptDigest"] == binding.impact_digest,
        "ordinary parent tested impact changed while workers were active"
    );
    let hci = cockpit_verification::incremental_impact::hosted_hci_impact(
        &serde_json::to_value(&prepared.manifest)?,
        &serde_json::to_value(&prepared.route)?,
        current,
    );
    let expected = [
        (setup.main_nonce.as_str(), setup.main_challenge.as_slice()),
        (
            setup.workspace_nonce.as_str(),
            setup.workspace_challenge.as_slice(),
        ),
    ];
    let joined = reconcile_terminals(
        TerminalInput {
            plan: &admission.partition,
            prepared,
            prefix: &prefix,
            expected,
            deadline: original_deadline,
        },
        &output.main,
        &output.workspace,
        |gate, observed| match observed["notApplicableReason"].as_str() {
            Some("confirmed_unaffected_by_tested_source") => {
                observed["coverageClaimed"] == false
                    && optional_impact(prepared, gate, Some(&verified), hci.as_ref()).is_some_and(
                        |witness| {
                            witness["state"] == "confirmed_unaffected"
                                && witness == observed["testedImpact"]
                        },
                    )
            }
            Some("deferred_until_synchronized_main") => {
                is_post_merge_documentation_gate(&gate.id) && prepared.route.stage == "pull_request"
            }
            Some("unattached_source_no_terminal_records") => {
                is_post_merge_documentation_gate(&gate.id)
                    && source_only_terminal_records_unavailable(&prepared.repository)
            }
            _ => false,
        },
    )?;
    Ok(joined)
}

pub(super) fn select_full_fallback<'a>(
    prepared: &'a Prepared,
    verified: &'a VerifiedHostedImpact,
    original_deadline: Instant,
) -> Result<Option<FullFallbackAdmission<'a>>> {
    use super::super::full_fallback_admission::from_verified;
    use crate::workspace_package_runner::hosted_source_impact::{
        FullWorkspaceFallback::UnprovenOwnership, Selection, plan,
    };
    use cockpit_verification::incremental_impact::{ChangedPath, hosted_hci_impact};

    if !prepared.is_hosted()
        || prepared.route.contract_path.is_some()
        || prepared.route.contract_digest.is_some()
        || prepared.route.stage != "pull_request"
    {
        return Ok(None);
    }
    let Some(hci) = hosted_hci_impact(
        &serde_json::to_value(&prepared.manifest)?,
        &serde_json::to_value(&prepared.route)?,
        verified,
    ) else {
        return Ok(None);
    };
    if hci
        .unchanged_gate_ids
        .contains(crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID)
    {
        return Ok(None);
    }
    let changes =
        serde_json::from_value::<Vec<ChangedPath>>(verified["observation"]["changes"].clone())?;
    let receipt = verified["receiptDigest"]
        .as_str()
        .context("tested exact impact digest missing")?;
    let reason = match plan(&prepared.repository, &changes, receipt) {
        Selection::Full(reason @ UnprovenOwnership(_)) => reason,
        _ => return Ok(None),
    };
    Ok(from_verified(
        prepared,
        verified,
        &reason,
        original_deadline,
    ))
}

pub(super) fn stage_and_run_admitted(
    prepared: &Prepared,
    original_deadline: Instant,
) -> Result<Option<Value>> {
    use super::super::{
        full_fallback_admission::VerifiedLineage, hosted_optional_impact::copy_verified_image,
        ordinary_workspace_lane::verify_exact_source,
    };
    let refreshed;
    let verified = if let Some(initial) = &prepared.initial_hosted_impact {
        initial
    } else {
        refreshed = verified_hosted_impact_until(prepared, Some(original_deadline));
        &refreshed
    };
    let Ok(verified) = verified else {
        return Ok(None);
    };
    let Some(admission) = select_full_fallback(prepared, verified, original_deadline)? else {
        return Ok(None);
    };
    let binding = &admission.workspace_binding;
    let stage = (|| -> Result<_> {
        let lineage = VerifiedLineage::admit(
            &prepared.route,
            &binding.tested_revision,
            &prepared.repository,
            original_deadline,
        )?;
        let workspace = isolation::PrivateWorkspace::materialize_with_options(
            &prepared.repository,
            &binding.tested_revision,
            original_deadline,
            true,
            true,
        )?;
        lineage.verify(&workspace.source, original_deadline)?;
        ensure!(
            workspace.target.canonicalize()? == workspace.target,
            "ordinary Workspace target directory is redirected"
        );
        let locks = [
            "Cargo.lock",
            "tests/ci/development-check/Cargo.lock",
            "tests/ci/gate-plan-artifact/Cargo.lock",
            "tests/ci/repository-prechecks/Cargo.lock",
        ]
        .map(PathBuf::from);
        let cargo_home = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))
            .context("original Cargo cache unavailable")?
            .canonicalize()?;
        super::ordinary_offline_inputs::stage(
            &workspace.source,
            &workspace.cargo,
            &cargo_home,
            &locks,
            original_deadline,
        )?;
        let relative = Path::new("target/release/cockpit-process-observer-test-runner");
        let pinned = resolve_repo_file(&prepared.repository, relative, "original pinned observer")?;
        let expected = std::env::var("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256")
            .context("original hosted observer checksum missing")?;
        let destination = workspace.source.join(relative);
        fs::create_dir_all(destination.parent().context("private observer parent")?)?;
        let mut image = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&destination)?;
        ensure!(
            copy_verified_image(&pinned, &expected, &mut image)?,
            "wrong private process observer image"
        );
        use std::os::unix::fs::PermissionsExt;
        image.set_permissions(fs::Permissions::from_mode(0o500))?;
        image.sync_all()?;
        verify_exact_source(binding, &workspace.source, original_deadline)?;
        binding.stage_route(&workspace.source)?;
        lineage.verify(&prepared.repository, original_deadline)?;
        Ok(workspace)
    })();
    let workspace = match stage {
        Ok(workspace) => workspace,
        Err(error) => {
            ensure!(
                Instant::now() < original_deadline,
                "ordinary private staging exhausted the original step cutoff"
            );
            eprintln!(
                "ordinary same-job pilot not admitted before prefix; preserve standard serial route: {error:#}"
            );
            return Ok(None);
        }
    };
    let owned = run_admitted_fixed_pair(
        prepared,
        &admission,
        &workspace.source,
        &workspace.capture,
        original_deadline,
    );
    if crate::workspace_package_runner::publish_owned_snapshot(
        &workspace.source,
        &prepared.repository,
        &binding.tested_revision,
    )
    .is_err()
    {
        eprintln!("bounded ordinary Workspace group progress artifact is unavailable");
    }
    let joined = match owned {
        Ok(joined) => joined,
        Err(error) => {
            if let Some(progress) = error.downcast_ref::<super::ordinary_owner::CutoffProgress>() {
                let evidence = write_cutoff_progress_diagnostic(
                    &prepared.repository,
                    &binding.tested_revision,
                    &prepared.route.receipt_digest,
                    progress,
                );
                if evidence.is_err() {
                    eprintln!("bounded ordinary cutoff progress artifact is unavailable");
                }
            }
            if let Some(detail) =
                error.downcast_ref::<super::ordinary_owner::WorkspaceFailureDiagnostic>()
                && write_workspace_failure_diagnostic(
                    &prepared.repository,
                    &binding.tested_revision,
                    detail,
                )
                .is_err()
            {
                eprintln!("bounded ordinary Workspace failure artifact is unavailable");
            }
            if let Some(detail) =
                error.downcast_ref::<super::ordinary_owner::MainFailureDiagnostic>()
            {
                let evidence = write_main_failure_diagnostic(
                    &prepared.repository,
                    &binding.tested_revision,
                    &prepared.route.receipt_digest,
                    detail,
                );
                if evidence.is_err() {
                    eprintln!("bounded ordinary Main failure artifact is unavailable");
                }
            }
            let retained = workspace.lease.keep();
            return Err(error).context(format!(
                "retain interrupted ordinary worker evidence at {retained:?}"
            ));
        }
    };
    workspace.cleanup()?;
    Ok(Some(publish_join(prepared, joined, original_deadline)?))
}

pub(super) fn write_cutoff_progress_diagnostic(
    repository: &Path,
    tested_revision: &str,
    route_digest: &str,
    progress: &super::ordinary_owner::CutoffProgress,
) -> Result<PathBuf> {
    let path = resolve_target_output(
        repository,
        Path::new("target/repository-gate-diagnostics/ordinary-cutoff-progress.log"),
    )?;
    crate::local_repository_gates::write_json_atomically(
        &path,
        &json!({
            "schemaVersion": 1,
            "kind": "ordinary_cutoff_progress",
            "testedRevision": tested_revision,
            "routeDigest": route_digest,
            "complete": false,
            "coverageClaimed": false,
            "lanes": progress.0
        }),
    )?;
    Ok(path)
}

fn write_main_failure_diagnostic(
    repository: &Path,
    tested_revision: &str,
    route_digest: &str,
    detail: &super::ordinary_owner::MainFailureDiagnostic,
) -> Result<()> {
    let path = resolve_target_output(
        repository,
        Path::new("target/repository-gate-diagnostics/ordinary-main-failure.log"),
    )?;
    crate::local_repository_gates::write_json_atomically(
        &path,
        &json!({
            "schemaVersion": 1,
            "kind": "ordinary_main_failure_diagnostic",
            "testedRevision": tested_revision,
            "routeDigest": route_digest,
            "complete": false,
            "coverageClaimed": false,
            "state": if detail.0.is_some() { "reported" } else { "evidence_unavailable" },
            "failure": detail.0
        }),
    )
}

pub(super) fn write_workspace_failure_diagnostic(
    repository: &Path,
    tested_revision: &str,
    detail: &super::ordinary_owner::WorkspaceFailureDiagnostic,
) -> Result<()> {
    let path = resolve_target_output(
        repository,
        Path::new("target/repository-gate-diagnostics/ordinary-workspace-failure.log"),
    )?;
    crate::local_repository_gates::write_json_atomically(
        &path,
        &json!({
            "schemaVersion": 1,
            "kind": "ordinary_workspace_failure_diagnostic",
            "testedRevision": tested_revision,
            "complete": false,
            "state": if detail.0.is_some() { "reported" } else { "evidence_unavailable" },
            "failure": detail.0,
            "failedGroups": detail.1.as_ref().map(|batch| &batch.groups),
            "failedGroupsTruncated": detail.1.as_ref().map(|batch| batch.truncated)
        }),
    )
}

pub(super) fn collect_phase(
    phase: &Value,
    order: &[&str],
    prepared: &Prepared,
    permissible_no_launch: impl Fn(&GateDefinition, &Value) -> bool,
) -> Result<(BTreeMap<String, Value>, BTreeSet<String>)> {
    let gates = phase["gates"]
        .as_array()
        .context("phase lacks terminal gates")?;
    let launched = phase["launchedGateIds"]
        .as_array()
        .context("phase lacks live launch inventory")?;
    let launch_set = launched
        .iter()
        .map(|id| id.as_str().map(str::to_owned))
        .collect::<Option<BTreeSet<_>>>()
        .context("invalid live launch inventory")?;
    ensure!(
        phase["kind"] == "ordinary_gate_phase_observation"
            && phase["routeReceiptDigest"] == prepared.route.receipt_digest
            && phase["complete"] == true
            && phase["reusedGateIds"] == json!([])
            && phase["failureRoots"] == json!([])
            && phase["executionOrder"] == json!(order)
            && gates.len() == order.len()
            && launch_set.len() == launched.len()
            && launch_set.iter().all(|id| order.contains(&id.as_str())),
        "ordinary phase is incomplete, stale or not a closed live inventory"
    );
    let mut results = BTreeMap::new();
    for (gate, id) in gates.iter().zip(order) {
        let definition = prepared
            .manifest
            .gates
            .iter()
            .find(|gate| gate.id == *id)
            .context("ordinary phase includes an unregistered gate")?;
        let identity = gate_result(definition);
        ensure!(
            gate["id"] == *id
                && identity
                    .as_object()
                    .unwrap()
                    .iter()
                    .all(|(key, expected)| gate.get(key) == Some(expected))
                && gate["timedOut"] != true
                && gate["cleanupUncertain"] != true
                && if launch_set.contains(*id) {
                    gate["state"] == "passed" && gate["exitCode"] == 0
                        || crate::historical_gate_receipt::revalidate_live_unavailable(
                            &prepared.repository,
                            definition,
                            gate,
                        )
                } else {
                    gate["state"] == "not_applicable" && permissible_no_launch(definition, gate)
                }
                && results.insert((*id).into(), gate.clone()).is_none(),
            "ordinary phase terminal {id} did not preserve the registered live gate"
        );
    }
    Ok((results, launch_set))
}

pub(super) fn publish_join(
    prepared: &Prepared,
    verified: JoinedAggregate,
    deadline: Instant,
) -> Result<Value> {
    ensure!(
        Instant::now() < deadline,
        "ordinary join expired before publication"
    );
    let coverage = resolve_target_output(
        &prepared.repository,
        Path::new("target/workspace-package-coverage.json"),
    )?;
    let report = resolve_target_output(
        &prepared.repository,
        Path::new("target/repository-gates.json"),
    )?;
    ensure!(
        report == prepared.report_path && !coverage.exists() && !report.exists(),
        "ordinary live join refuses a prior or noncanonical output"
    );
    let report_bytes =
        crate::repository_gate_report::guarded_ordinary_final_report_bytes(verified.request)?;
    let stage = |destination: &Path, bytes: &[u8]| -> Result<tempfile::NamedTempFile> {
        let mut staged =
            tempfile::NamedTempFile::new_in(destination.parent().context("no output parent")?)?;
        staged.write_all(bytes)?;
        staged.as_file().sync_all()?;
        Ok(staged)
    };
    let staged_coverage = stage(&coverage, &verified.coverage)?;
    let staged_report = stage(&report, &report_bytes)?;
    ensure!(
        Instant::now() < deadline,
        "ordinary aggregate preparation missed the cutoff"
    );
    let coverage_owner = staged_coverage.persist_noclobber(&coverage)?;
    let commit = (|| {
        ensure!(
            Instant::now() < deadline,
            "ordinary canonical aggregate missed the cutoff"
        );
        staged_report.persist_noclobber(&report)?;
        Ok::<_, anyhow::Error>(())
    })();
    if let Err(error) = commit {
        use std::os::unix::fs::MetadataExt;
        let owned = coverage_owner.metadata()?;
        let current = fs::symlink_metadata(&coverage)?;
        if current.dev() == owned.dev() && current.ino() == owned.ino() {
            fs::remove_file(&coverage).context("retract unpublished workspace coverage")?;
        }
        return Err(error);
    }
    Ok(serde_json::from_slice(&report_bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_repository_gates::{
        admitted_phase_tests::registered_fixture, workspace_fallback_partition,
    };
    use cockpit_verification::{
        ProcessStartGate, VerificationReusePolicy, VerificationSupervisorLaunch,
        execute_bounded_with_process_observer_and_start_gate_supervised,
    };
    use std::sync::Arc;

    #[test]
    fn full_production_route_fits_the_existing_sealed_challenge_limit() {
        use cockpit_verification::gate_plan::{
            GatePlanInput, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest, plan_gate_route,
        };

        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let manifest_digest = digest(REGISTERED_REPOSITORY_GATE_MANIFEST);
        let generated = || {
            plan_gate_route(&manifest, &GatePlanInput {
                base_revision: "1".repeat(40),
                head_revision: "2".repeat(40),
                stage: "pull_request".into(),
                risk: "normal".into(),
                manifest_digest: manifest_digest.clone(),
                changed_paths: (0..220).map(|n| format!("crates/cockpit-cli/src/local_repository_gates/owned_validation_candidate_route_{n:04}.rs")).collect(),
                ..GatePlanInput::default()
            }).unwrap()
        };
        let route: GatePlan = match std::env::var_os("COCKPIT_TEST_EXACT_HOSTED_ROUTE") {
            Some(path) => serde_json::from_slice(&fs::read(path).unwrap()).unwrap(),
            None => generated(),
        };
        assert_eq!(route.manifest_digest, manifest_digest);
        assert_eq!(route.stage, "pull_request");
        assert_eq!(route.execution_order.len(), manifest.gates.len());
        assert_eq!(route.required_gate_ids.len(), manifest.gates.len());
        let prefix = LivePrefix(
            [
                "ci_repository_prechecks",
                "docs_governance_integrity",
                "workspace_clippy",
                "workspace_format",
            ]
            .into_iter()
            .map(|id| {
                let mut terminal =
                    gate_result(manifest.gates.iter().find(|gate| gate.id == *id).unwrap());
                terminal["state"] = json!("passed");
                terminal["exitCode"] = json!(0);
                (id.to_owned(), terminal)
            })
            .collect(),
            Value::Null,
        );
        let tested = "3".repeat(40);
        let binding =
            super::super::super::ordinary_workspace_lane::WorkspaceLaneBinding::from_admitted(
                &route,
                &tested,
                &"4".repeat(40),
                &route.base_revision,
                &digest(b"fixture impact"),
            );
        let serialized = binding.route_bytes().unwrap();
        let old = serde_json::to_vec(&json!({
            "schemaVersion":1,"nonce":"1".repeat(64),"binding":binding,"prefix":prefix.0,
            "prefixDigest":digest(&serde_json::to_vec(&prefix.0).unwrap()),
            "cutoffMonotonicMs":123_000_000
        }))
        .unwrap();
        let setup =
            PendingPair::mint(&binding, &prefix, Instant::now() + Duration::from_secs(5)).unwrap();
        assert!(
            old.len() > 32 * 1024,
            "the old main challenge must exceed the real bound"
        );
        assert!(setup.main_challenge.len() < 4 * 1024);
        assert!(setup.workspace_challenge.len() < 1024);
        let new: Value = serde_json::from_slice(&setup.main_challenge).unwrap();
        assert_eq!(new["binding"]["routeDigest"], digest(&serialized));
        assert_eq!(new["prefix"], serde_json::to_value(&prefix.0).unwrap());
        eprintln!(
            "route {} old main {} new main {} workspace {}",
            serialized.len(),
            old.len(),
            setup.main_challenge.len(),
            setup.workspace_challenge.len()
        );
    }

    #[test]
    fn ordinary_join_retains_only_revalidated_launched_historical_unavailability() {
        use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let mut prepared = registered_fixture(root.clone(), "12".repeat(20));
        prepared.manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        for (id, evaluation, missing) in [
            (
                "conformance_reference_file_inventory",
                "reference-inventory",
                vec![
                    "tests/conformance/reference-source.lock",
                    "tests/conformance/v1-reference.lock",
                ],
            ),
            (
                "evaluation_cognitive_benefit",
                "cognitive-benefit",
                vec![".ai/evaluation/cognitive-benefit-cases.json"],
            ),
        ] {
            let definition = prepared
                .manifest
                .gates
                .iter()
                .find(|gate| gate.id == id)
                .unwrap();
            let exact = json!({
                "schemaVersion":1,"evaluation":evaluation,"mode":"optional","coverageClaimed":false,
                "state":"unavailable","reason":"optional_historical_corpus_not_configured","missingInputs":missing
            });
            let verified = crate::local_repository_gates::verify_historical_unavailable(
                &root,
                definition,
                3,
                &exact.to_string(),
                "",
            )
            .expect("canonical unavailable receipt");
            let mut observed = gate_result(definition);
            observed
                .as_object_mut()
                .unwrap()
                .extend(verified.as_object().unwrap().clone());
            observed["exitCode"] = json!(3);
            let terminal = |value: &Value, launches: Value| {
                json!({
                    "kind":"ordinary_gate_phase_observation","complete":true,
                    "routeReceiptDigest":prepared.route.receipt_digest,"executionOrder":[id],
                    "gates":[value],"launchedGateIds":launches,"reusedGateIds":[],"failureRoots":[]
                })
            };
            let check = |value: &Value, launches: Value| {
                collect_phase(&terminal(value, launches), &[id], &prepared, |_, _| false)
            };
            let (records, launched) = check(&observed, json!([id])).unwrap();
            assert!(launched.contains(id));
            assert_eq!(records[id]["state"], "not_applicable");
            assert_eq!(records[id]["coverageClaimed"], false);
            for (key, forged) in [
                ("exitCode", json!(0)),
                ("coverageClaimed", json!(true)),
                (
                    "notApplicableReason",
                    json!("confirmed_unaffected_by_tested_source"),
                ),
                ("historicalEvaluation", json!({"state":"unavailable"})),
                ("cleanupUncertain", json!(true)),
                ("timedOut", json!(true)),
            ] {
                let mut mutated = observed.clone();
                mutated[key] = forged;
                assert!(check(&mutated, json!([id])).is_err(), "{key}");
            }
            assert!(
                check(&observed, json!([])).is_err(),
                "receipt without a launch"
            );
            let now_present = root.join(missing[0]);
            fs::create_dir_all(now_present.parent().unwrap()).unwrap();
            fs::write(&now_present, "fixture now present").unwrap();
            assert!(check(&observed, json!([id])).is_err(), "stale absence");
        }
    }

    #[test]
    fn real_owned_capture_joins_canonical_pair_only_once() {
        let source = tempfile::tempdir().unwrap();
        let source = source.path().canonicalize().unwrap();
        let target = source.join("target");
        fs::create_dir(&target).unwrap();
        let tested = "12".repeat(20);
        let mut prepared = registered_fixture(source.clone(), tested.clone());
        prepared.route.risk = "normal".into();
        prepared.route_binding = json!({"receiptDigest":prepared.route.receipt_digest});
        prepared.report_path = target.join("repository-gates.json");
        let binding = workspace_fallback_partition::plan(
            &prepared.route,
            &prepared.manifest.gates,
            &tested,
            true,
        )
        .unwrap();
        let terminal = |id: &str| {
            let mut terminal = gate_result(
                prepared
                    .manifest
                    .gates
                    .iter()
                    .find(|gate| gate.id == id)
                    .unwrap(),
            );
            terminal["state"] = json!("passed");
            terminal["exitCode"] = json!(0);
            terminal
        };
        let prefix = LivePrefix(
            binding
                .prerequisite_order
                .iter()
                .map(|id| ((*id).into(), terminal(id)))
                .collect(),
            Value::Null,
        );
        let main_phase = json!({
            "kind":"ordinary_gate_phase_observation","complete":true,
            "routeReceiptDigest":prepared.route.receipt_digest,"executionOrder":binding.remaining_order,
            "gates":binding.remaining_order.iter().map(|id|terminal(id)).collect::<Vec<_>>(),
            "launchedGateIds":binding.remaining_order,"reusedGateIds":[],"failureRoots":[],
        });
        let workspace = json!({
            "schemaVersion":1,"state":"passed","complete":true,"coverage":"workspace_complete",
            "planned":["fixture"],"executed":["fixture"],"omitted":[],"executedByCoverageRunner":["fixture"],
            "executedByHostedRuntime":[],"verificationReceiptState":"not_provided",
            "targetInventory":[{"fixture":"test"}], "processesSpawned":1,
            "groups":[{"id":"fixture:test","state":"passed","exitCode":0,"timedOut":false}],
        });
        let coverage = workspace.to_string();
        let deadline = Instant::now() + Duration::from_secs(10);
        let worker_binding =
            super::super::super::ordinary_workspace_lane::WorkspaceLaneBinding::from_admitted(
                &prepared.route,
                &tested,
                &tested,
                &tested,
                &digest(b"fixture impact"),
            );
        let setup = PendingPair::mint(&worker_binding, &prefix, deadline).unwrap();
        let main_challenge = setup.main_challenge.as_slice();
        let workspace_challenge = setup.workspace_challenge.as_slice();
        let main_output = format!(
            "{MAIN_MARKER}{}\n",
            json!({"schemaVersion":1,"nonce":setup.main_nonce,"challengeDigest":digest(main_challenge),"phase":main_phase}),
        );
        let workspace_output = json!({
            "schemaVersion":1,"nonce":setup.workspace_nonce,"challengeDigest":digest(workspace_challenge),
            "coverageDigest":digest(coverage.as_bytes()),"coverageJson":coverage,
        })
        .to_string();
        let commands: Vec<_> = [
            ("main", main_output.as_bytes()),
            ("workspace", workspace_output.as_bytes()),
        ]
        .into_iter()
        .map(|(id, bytes)| {
            VerificationCommand::new(
                id,
                "/bin/cat",
                Vec::new(),
                VerificationReusePolicy::NeverReuse,
            )
            .with_current_dir(&source)
            .with_timeout_seconds(10)
            .with_private_supervised_input(bytes.to_vec())
            .unwrap()
        })
        .collect();
        let capture = tempfile::tempdir().unwrap();
        let launch = VerificationSupervisorLaunch::new(
            std::env::current_exe().unwrap(),
            ["--exact", "local_repository_gates::workspace_fallback_partition::same_job::dedicated_owner_fixture", "--ignored", "--nocapture"]
                .map(str::to_owned).to_vec(),
        ).with_owner_deadline(deadline)
         .with_task_output_capture(capture.path(), 8 * 1024 * 1024);
        let start: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let mut receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            commands.clone(),
            2,
            |_, _, _| Ok(()),
            start,
            launch,
        )
        .unwrap();
        let main = ExpectedLane {
            command: &commands[0],
            nonce: &setup.main_nonce,
            challenge: main_challenge,
        };
        let stale = ExpectedLane {
            command: &commands[0],
            nonce: "wrong",
            challenge: main_challenge,
        };
        let workspace = ExpectedLane {
            command: &commands[1],
            nonce: &setup.workspace_nonce,
            challenge: workspace_challenge,
        };
        let input = |main, receipt: &VerificationReceipt, deadline| {
            reconcile_owned_pair(
                JoinInput {
                    plan: &binding,
                    prepared: &prepared,
                    prefix: &prefix,
                    lanes: [main, &workspace],
                    receipt,
                    capture: capture.path(),
                    deadline,
                },
                |_, _| false,
            )
        };
        assert!(input(&stale, &receipt, deadline).is_err());
        assert!(input(&main, &receipt, Instant::now()).is_err());
        let missing = receipt.execution_records.pop().unwrap();
        assert!(input(&main, &receipt, deadline).is_err());
        receipt.execution_records.push(missing);
        assert!(!prepared.report_path.exists());
        assert!(!target.join("workspace-package-coverage.json").exists());
        let verified = input(&main, &receipt, deadline).unwrap();
        assert_eq!(
            publish_join(&prepared, verified, deadline).unwrap()["state"],
            "passed"
        );
        assert!(
            input(&main, &receipt, deadline)
                .and_then(|joined| publish_join(&prepared, joined, deadline))
                .is_err()
        );
        assert_eq!(
            crate::workspace_package_runner::passed_workspace_coverage_digest(&source).unwrap(),
            crate::local_repository_gates::read_json_regular::<Value>(
                &prepared.report_path,
                "final"
            )
            .unwrap()["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["id"] == WORKSPACE)
                .unwrap()["workspaceCoverageDigest"]
        );
    }
}
