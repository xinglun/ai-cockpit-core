use super::*;
use crate::local_repository_gates::{
    AdmittedPhaseEvaluation, GateExecution, Prepared, admitted_phase_tests::registered_fixture,
    execute_admitted,
};
use anyhow::{Context, Result, ensure};
use cockpit_verification::{
    ProcessStartGate, VerificationCommand, VerificationReusePolicy, VerificationSupervisorLaunch,
    execute_bounded_with_process_observer_and_start_gate_supervised,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{Arc, atomic::AtomicUsize},
    time::{Duration, Instant},
};

use crate::local_repository_gates::workspace_isolated_materialization_core as isolation;
use isolation::PrivateWorkspace;

const SYNTHETIC_OWNER_EXECUTION_TIMEOUT: Duration = Duration::from_secs(3);
const SYNTHETIC_PREPARE_BUDGET: Duration = Duration::from_secs(20);

const MAIN: &str = "ordinary-main";
const WORKSPACE: &str = "ordinary-workspace";
const SUPERVISOR: &str =
    "local_repository_gates::workspace_fallback_partition::same_job::dedicated_owner_fixture";
const LANE: &str =
    "local_repository_gates::workspace_fallback_partition::same_job::lane_executor_fixture";

#[derive(Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
enum Case {
    Pass,
    Pending,
    Timeout,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnedRequest {
    revision: String,
    route: String,
    manifest: String,
    route_base: String,
    route_head: String,
    order: Vec<String>,
    prefix: BTreeMap<String, Value>,
    case: Case,
}

use crate::local_repository_gates::full_fallback_admission::VerifiedLineage;

fn materialize_lineage(
    lineage: &VerifiedLineage<'_>,
    source: &Path,
    tested: &str,
    deadline: Instant,
) -> Result<PrivateWorkspace> {
    lineage.verify(source, deadline)?;
    let workspace = PrivateWorkspace::materialize_history(source, tested, deadline, true)?;
    lineage.verify(&workspace.source, deadline)?;
    Ok(workspace)
}

fn run_registered(
    prepared: &Prepared,
    plan: &WorkspaceFallbackPartition<'_>,
    order: &[String],
    prefix: &BTreeMap<String, Value>,
    deadline: Instant,
    launch: impl Fn(&Prepared, &GateDefinition, Option<Instant>, Option<&Path>) -> Result<GateExecution>,
) -> Result<(Value, bool)> {
    execute_admitted(
        prepared,
        Some(AdmittedPhaseEvaluation {
            exact_route_digest: plan.route_receipt_digest,
            exact_manifest_digest: plan.manifest_digest,
            tested_revision: plan.tested_revision,
            order,
            prefix_terminals: prefix,
            remaining_deadline: deadline,
        }),
        launch,
    )
}

fn clean_live_observation(
    raw: &Value,
    plan: &WorkspaceFallbackPartition<'_>,
    order: &[String],
) -> Result<BTreeMap<String, Value>> {
    let gates = raw["gates"].as_array().context("missing lane terminals")?;
    ensure!(
        raw["kind"] == "ordinary_gate_phase_observation"
            && raw["complete"] == true
            && raw["routeReceiptDigest"] == plan.route_receipt_digest
            && raw["executionOrder"] == json!(order)
            && raw["launchedGateIds"] == json!(order)
            && raw["reusedGateIds"] == json!([])
            && raw["failureRoots"] == json!([])
            && gates.len() == order.len()
            && gates.iter().zip(order).all(|(gate, id)| {
                gate["id"] == *id
                    && gate["state"] == "passed"
                    && gate["exitCode"] == 0
                    && gate["cleanupUncertain"] != true
                    && gate["timedOut"] != true
            }),
        "lane contains pending, unbound, uncertain or non-live terminals"
    );
    Ok(order.iter().cloned().zip(gates.iter().cloned()).collect())
}

fn fixture_gate(prepared: &Prepared) -> Result<GateExecution> {
    let output = Command::new("git")
        .arg("--version")
        .current_dir(&prepared.repository)
        .output()?;
    Ok(GateExecution {
        exit_code: output.status.code(),
        timed_out: false,
        cleanup_uncertain: false,
        interrupted: false,
        stdout: String::from_utf8(output.stdout)?,
        stderr: String::from_utf8(output.stderr)?,
    })
}

fn coordinate_from_live_prefix(
    prepared: &Prepared,
    plan: &WorkspaceFallbackPartition<'_>,
    deadline: Instant,
    case: Case,
    red_prefix: bool,
    attempted: Arc<AtomicUsize>,
) -> Result<(Value, Value)> {
    use std::sync::atomic::Ordering::Relaxed;

    let lineage = VerifiedLineage::admit(
        &prepared.route,
        plan.tested_revision,
        &prepared.repository,
        deadline,
    )?;
    let order: Vec<_> = plan
        .prerequisite_order
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
    let (raw, interrupted) = run_registered(
        prepared,
        plan,
        &order,
        &BTreeMap::new(),
        deadline,
        |prepared, gate, _, _| {
            let mut result = fixture_gate(prepared)?;
            if red_prefix && gate.id == order[0] {
                result.exit_code = Some(1);
            }
            Ok(result)
        },
    )?;
    ensure!(!interrupted, "prefix interrupted");
    let prefix = clean_live_observation(&raw, plan, &order)?;
    if case == Case::Timeout {
        std::thread::sleep(SYNTHETIC_OWNER_EXECUTION_TIMEOUT + Duration::from_millis(100));
    }
    let main = materialize_lineage(
        &lineage,
        &prepared.repository,
        plan.tested_revision,
        deadline,
    )?;
    let workspace = materialize_lineage(
        &lineage,
        &prepared.repository,
        plan.tested_revision,
        deadline,
    )?;
    lineage.verify(&prepared.repository, deadline)?;
    ensure!(
        main.source != workspace.source && main.exact_tree == workspace.exact_tree,
        "independent lanes cannot share a writable source"
    );
    let owner = std::env::current_exe()?.canonicalize()?;
    let main_order: Vec<_> = plan
        .remaining_order
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
    let workspace_order = vec![plan.workspace_gate.to_owned()];
    let mut commands = Vec::new();
    for (id, stage, order, case) in [
        (MAIN, &main, &main_order, Case::Pass),
        (WORKSPACE, &workspace, &workspace_order, case),
    ] {
        ensure!(
            plan.admits_order_and_prefix(order, &prefix),
            "wrong lane admission"
        );
        let request = OwnedRequest {
            revision: plan.tested_revision.into(),
            route: plan.route_receipt_digest.into(),
            manifest: plan.manifest_digest.into(),
            route_base: prepared.route.base_revision.clone(),
            route_head: prepared.route.head_revision.clone(),
            order: order.clone(),
            prefix: prefix.clone(),
            case,
        };
        #[cfg(target_os = "linux")]
        let runner = Path::new("/proc/self/exe");
        #[cfg(target_os = "macos")]
        let runner = owner.as_path();
        fs::write(
            stage.capture.join("request.json"),
            serde_json::to_vec(&request)?,
        )?;
        commands.push(
            VerificationCommand::new(
                id,
                runner.to_str().context("fixture tool path")?,
                ["--exact", LANE, "--ignored", "--nocapture"]
                    .map(str::to_owned)
                    .to_vec(),
                VerificationReusePolicy::NeverReuse,
            )
            .with_current_dir(&stage.capture)
            .with_environment(vec![
                ("CARGO_HOME".into(), stage.cargo.as_os_str().into()),
                ("CARGO_TARGET_DIR".into(), stage.target.as_os_str().into()),
            ])
            .with_timeout_seconds(15),
        );
    }
    let owner_deadline = if case == Case::Timeout {
        deadline.min(Instant::now() + SYNTHETIC_OWNER_EXECUTION_TIMEOUT)
    } else {
        deadline
    };
    let launch = VerificationSupervisorLaunch::new(
        owner,
        ["--exact", SUPERVISOR, "--ignored", "--nocapture"]
            .map(str::to_owned)
            .to_vec(),
    )
    .with_owner_deadline(owner_deadline);
    let start: ProcessStartGate = Arc::new(move |_, spawn| {
        attempted.fetch_add(1, Relaxed);
        spawn()
    });
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        commands,
        2,
        |_, _, _| Ok(()),
        start,
        launch,
    );
    let receipt = match receipt {
        Ok(receipt)
            if receipt
                .execution_records
                .iter()
                .all(|r| r.cleanup_uncertainty.is_none()) =>
        {
            receipt
        }
        _ => {
            let main = main.lease.keep();
            let workspace = workspace.lease.keep();
            anyhow::bail!("dedicated lane custody uncertain; retained {main:?} and {workspace:?}");
        }
    };
    let joined = (|| -> Result<(Value, Value)> {
        ensure!(
            Instant::now() < deadline
                && receipt.passed
                && receipt.processes_spawned == 2
                && receipt.max_concurrent_processes == 2
                && receipt.receipt_candidates.is_empty()
                && receipt.execution_records.len() == 2
                && [MAIN, WORKSPACE].iter().all(|id| {
                    receipt
                        .execution_records
                        .iter()
                        .filter(|r| {
                            r.node_id == *id
                                && r.spawned
                                && r.passed
                                && r.exit_code == Some(0)
                                && !r.timed_out
                        })
                        .count()
                        == 1
                }),
            "dedicated supervisor terminal is pending, failed, late or not exactly once"
        );
        let read = |stage: &PrivateWorkspace, order: &[String]| -> Result<Value> {
            stage.verify_identity(deadline)?;
            lineage.verify(&stage.source, deadline)?;
            let path = stage.capture.join("terminal.json");
            let bytes = crate::read_bounded_regular(&stage.capture, &path)?;
            let value: Value = serde_json::from_slice(&bytes)?;
            clean_live_observation(&value, plan, order)?;
            Ok(value)
        };
        Ok((
            read(&main, &main_order)?,
            read(&workspace, &workspace_order)?,
        ))
    })();
    let left = main.cleanup();
    let right = workspace.cleanup();
    left?;
    right?;
    ensure!(
        Instant::now() < deadline,
        "same-job join exceeded original deadline"
    );
    joined
}

#[test]
#[ignore = "private dedicated verification supervisor subprocess"]
fn dedicated_owner_fixture() {
    cockpit_verification::run_verification_supervisor_stdio().unwrap();
}

#[test]
#[ignore = "private exact lane evaluator subprocess"]
fn lane_executor_fixture() {
    let capture = std::env::current_dir().unwrap();
    let request: OwnedRequest =
        serde_json::from_slice(&fs::read(capture.join("request.json")).unwrap()).unwrap();
    if request.case == Case::Pending {
        return;
    }
    if request.case == Case::Timeout {
        std::thread::sleep(Duration::from_secs(20));
    }
    std::thread::sleep(Duration::from_millis(450));
    let mut prepared = registered_fixture(
        capture.parent().unwrap().join("source"),
        request.revision.clone(),
    );
    prepared.route.base_revision = request.route_base;
    prepared.route.head_revision = request.route_head;
    VerifiedLineage::admit(
        &prepared.route,
        &request.revision,
        &prepared.repository,
        Instant::now() + Duration::from_secs(15),
    )
    .unwrap();
    let partition = plan(
        &prepared.route,
        &prepared.manifest.gates,
        &request.revision,
        true,
    )
    .unwrap();
    assert_eq!(request.route, partition.route_receipt_digest);
    assert_eq!(request.manifest, partition.manifest_digest);
    let (result, interrupted) = run_registered(
        &prepared,
        &partition,
        &request.order,
        &request.prefix,
        Instant::now() + Duration::from_secs(15),
        |prepared, _, _, _| fixture_gate(prepared),
    )
    .unwrap();
    assert!(!interrupted);
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(capture.join("terminal.json"))
        .unwrap()
        .write_all(&serde_json::to_vec(&result).unwrap())
        .unwrap();
}

pub(in crate::local_repository_gates) fn verified_merge_fixture()
-> (tempfile::TempDir, String, String, String) {
    let (checkout, original_root) = isolation::fixture_source();
    let deadline = Instant::now() + Duration::from_secs(8);
    let git = |args: &[&str]| isolation::git(checkout.path(), args, deadline).unwrap();
    let fixture = registered_fixture(checkout.path().to_path_buf(), original_root);
    fs::write(&fixture.manifest_path, &fixture.manifest_bytes).unwrap();
    let canonical_manifest = checkout
        .path()
        .join("tests/ci/repository_gate_manifest.json");
    fs::create_dir_all(canonical_manifest.parent().unwrap()).unwrap();
    fs::write(canonical_manifest, &fixture.manifest_bytes).unwrap();
    git(&[
        "add",
        "manifest.json",
        "tests/ci/repository_gate_manifest.json",
    ]);
    git(&[
        "-c",
        "user.name=fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--quiet",
        "-m",
        "registered manifest",
    ]);
    let base = git(&["rev-parse", "HEAD"]);
    let tree = git(&["rev-parse", "HEAD^{tree}"]);
    let commit = |parents: &[&str], message: &str| {
        let mut args = vec![
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit-tree",
            &tree,
        ];
        for parent in parents {
            args.extend(["-p", parent]);
        }
        args.extend(["-m", message]);
        git(&args)
    };
    let route_base = commit(&[&base], "comparison base");
    let advanced = commit(&[&route_base], "tested base");
    let head = commit(&[&base], "PR head");
    let tested = commit(&[&advanced, &head], "exact tested merge");
    git(&["checkout", "--quiet", "--detach", &tested]);
    (checkout, route_base, head, tested)
}

#[test]
fn full_history_lineage_cannot_be_replaced_by_shallow_or_foreign_history() {
    let (checkout, base, head, tested) = verified_merge_fixture();
    let source = checkout.path().canonicalize().unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut prepared = registered_fixture(source.clone(), tested.clone());
    prepared.route.base_revision = base.clone();
    prepared.route.head_revision = head.clone();
    let lineage = VerifiedLineage::admit(&prepared.route, &tested, &source, deadline).unwrap();
    let shallow = PrivateWorkspace::materialize(&source, &tested, deadline).unwrap();
    assert!(lineage.verify(&shallow.source, deadline).is_err());
    shallow.cleanup().unwrap();
    isolation::git(
        &source,
        &["config", "--local", "remote.fixture.promisor", "true"],
        deadline,
    )
    .unwrap();
    assert!(materialize_lineage(&lineage, &source, &tested, deadline).is_err());
    isolation::git(
        &source,
        &["config", "--local", "--unset", "remote.fixture.promisor"],
        deadline,
    )
    .unwrap();
    let full = materialize_lineage(&lineage, &source, &tested, deadline).unwrap();
    assert_eq!(
        isolation::git(
            &full.source,
            &["merge-base", "--is-ancestor", &base, &tested],
            deadline
        )
        .unwrap(),
        ""
    );
    assert_eq!(
        isolation::git(&full.source, &["rev-parse", "HEAD^2"], deadline).unwrap(),
        head
    );
    assert_ne!(full.source.join(".git"), source.join(".git"));
    full.cleanup().unwrap();
}

#[test]
fn typed_same_job_parent_forks_exact_lanes_only_after_live_prefix() {
    use std::sync::atomic::Ordering::Relaxed;
    for (case, red, expected, spawns) in [
        (Case::Pass, true, false, 0),
        (Case::Pass, false, true, 2),
        (Case::Pending, false, false, 2),
        (Case::Timeout, false, false, 2),
    ] {
        let (source, base, head, revision) = verified_merge_fixture();
        let mut prepared =
            registered_fixture(source.path().canonicalize().unwrap(), revision.clone());
        prepared.route.base_revision = base;
        prepared.route.head_revision = head;
        let partition = plan(&prepared.route, &prepared.manifest.gates, &revision, true).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let result = coordinate_from_live_prefix(
            &prepared,
            &partition,
            Instant::now() + SYNTHETIC_PREPARE_BUDGET,
            case,
            red,
            Arc::clone(&count),
        );
        assert_eq!(result.is_ok(), expected, "{result:?}");
        assert_eq!(
            count.load(Relaxed),
            spawns,
            "fixture red_prefix={red} forced_timeout={}: {result:#?}",
            case == Case::Timeout
        );
        assert!(!prepared.report_path.exists());
    }
    let (source, base, _head, revision) = verified_merge_fixture();
    let mut prepared = registered_fixture(source.path().canonicalize().unwrap(), revision.clone());
    prepared.route.base_revision = base.clone();
    prepared.route.head_revision = base;
    let partition = plan(&prepared.route, &prepared.manifest.gates, &revision, true).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let error = coordinate_from_live_prefix(
        &prepared,
        &partition,
        Instant::now() + Duration::from_secs(8),
        Case::Pass,
        false,
        Arc::clone(&count),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("does not bind the pull request source parent"));
    assert_eq!(count.load(Relaxed), 0);
}
