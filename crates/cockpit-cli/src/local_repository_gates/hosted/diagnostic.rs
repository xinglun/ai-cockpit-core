use super::{MANIFEST, VERIFICATION_NODE_TIMEOUT, session};
use anyhow::{Context, Result, ensure};
use cockpit_verification::diagnostic_gate_plan::{self, DiagnosticScope, DiagnosticSource};
use cockpit_verification::gate_plan::{
    GateDefinition, REGISTERED_REPOSITORY_GATE_MANIFEST, RUNTIME_SHADOW_GATE_COMMAND,
    RUNTIME_SHADOW_GATE_ID,
};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[path = "../../../../../tests/ci/native_verification_dispatch.rs"]
mod native_verification_dispatch;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Ordinary,
    ReleaseTests,
}

impl Mode {
    fn owner_limit(self) -> Duration {
        use cockpit_verification::workflow_structure::{
            ORDINARY_LINUX_GATE_STEP_SECONDS, workflow_profile::PROFILE,
        };
        Duration::from_secs(match self {
            Self::Ordinary => ORDINARY_LINUX_GATE_STEP_SECONDS,
            Self::ReleaseTests => u64::from(PROFILE.budgets.native_default_step_minutes) * 60,
        })
    }
    fn workspace_limit(self) -> Option<Duration> {
        (self == Self::ReleaseTests).then(|| {
            Duration::from_secs(
                cockpit_verification::workflow_structure::workflow_profile::PROFILE
                    .budgets
                    .workspace_default_owner_seconds,
            )
        })
    }
}

#[test]
fn diagnostic_mode_preserves_local_caps() {
    assert_eq!(Mode::Ordinary.owner_limit().as_secs(), 5400);
    assert_eq!(Mode::Ordinary.workspace_limit(), None);
    assert_eq!(Mode::ReleaseTests.owner_limit().as_secs(), 12600);
    assert_eq!(
        Mode::ReleaseTests.workspace_limit(),
        Some(Duration::from_secs(7200))
    );
    assert_eq!(VERIFICATION_NODE_TIMEOUT.as_secs(), 900);
}

fn mode(value: &str) -> Result<Mode> {
    match value {
        "ordinary" => Ok(Mode::Ordinary),
        "release_tests" => Ok(Mode::ReleaseTests),
        _ => anyhow::bail!("unsupported diagnostic verification mode"),
    }
}
fn native_target() -> Option<&'static str> {
    if cfg!(all(target_arch = "x86_64", target_env = "gnu")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_arch = "aarch64", target_env = "gnu")) {
        Some("aarch64-unknown-linux-gnu")
    } else {
        None
    }
}
fn pin(value: &str) -> bool {
    value.len() == 40
        && value.bytes().any(|byte| byte != b'0')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Pending {
    HostedGovernance,
    HostedShadowPolicy,
    PostMergeDocumentation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum GateState {
    Passed,
    Failed,
    Pending(Pending),
    Blocked,
    NotRun,
    NotApplicable,
}

const PROMOTION: &str = "docs_closed_work_item_promotion";
const STATUS: &str = "docs_work_item_status_consistency";
const UNATTACHED_TERMINAL_REASON: &str = "unattached_source_no_terminal_records";
const HISTORICAL_UNAVAILABLE_REASON: &str = "optional_historical_corpus_not_configured";

fn confirmed_historical_unavailable(
    repo: &Path,
    gate: &GateDefinition,
    exit: Option<i32>,
    stdout: &str,
    stderr: &str,
) -> bool {
    matches!(
        gate.id.as_str(),
        "conformance_reference_file_inventory" | "evaluation_cognitive_benefit"
    ) && exit == Some(3)
        && crate::local_repository_gates::verify_historical_unavailable(
            repo, gate, 3, stdout, stderr,
        )
        .is_some_and(|evidence| {
            evidence["state"] == "not_applicable"
                && evidence["notApplicableReason"] == HISTORICAL_UNAVAILABLE_REASON
                && evidence["coverageClaimed"] == false
        })
}

fn pending(gate: &GateDefinition, source_only: bool, no_terminal: bool) -> Option<Pending> {
    if crate::native_governance_integrity::is_registered_gate(&gate.id, &gate.command)
        && !source_only
    {
        Some(Pending::HostedGovernance)
    } else if gate.id == RUNTIME_SHADOW_GATE_ID
        && !gate
            .command
            .iter()
            .map(String::as_str)
            .eq(RUNTIME_SHADOW_GATE_COMMAND)
    {
        Some(Pending::HostedShadowPolicy)
    } else if matches!(
        gate.id.as_str(),
        PROMOTION | cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_ID
    ) && !no_terminal
    {
        Some(Pending::PostMergeDocumentation)
    } else {
        None
    }
}

fn terminal_unavailable(repo: &Path) -> bool {
    cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(repo)
}

fn confirm_source_governance(receipt: &serde_json::Value) -> bool {
    receipt["schemaVersion"] == 1
        && receipt["documentationPolicyState"] == "not_applicable_unattached"
        && receipt["state"] == "passed"
        && receipt["inventory"].as_array().is_some_and(Vec::is_empty)
        && receipt.get("metadataError").is_none()
}

fn dependency_fact(state: GateState, reason: &str) -> serde_json::Value {
    if state == GateState::NotApplicable {
        json!({"state":"not_applicable", "notApplicableReason":reason})
    } else {
        json!({"state":state})
    }
}

fn dependencies_met(gate: &GateDefinition, previous: &BTreeMap<String, serde_json::Value>) -> bool {
    gate.depends_on.iter().all(|id| previous.contains_key(id))
        && super::super::dependencies_not_passed(gate, previous).is_empty()
}

fn complete(states: &[GateState]) -> bool {
    states.contains(&GateState::Passed)
        && states
            .iter()
            .all(|state| matches!(state, GateState::Passed | GateState::NotApplicable))
}

pub(crate) fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    if arguments.into_iter().next().is_some() {
        eprintln!("native diagnostic verification refused: only exact hosted inputs are accepted");
        return 2;
    }
    match run_plan(Instant::now()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("native diagnostic verification refused: {error:#}");
            1
        }
    }
}

fn git_clean_revision(repo: &Path, revision: &str) -> Result<()> {
    use crate::gate_routing::run_git_bytes;
    let git = |args: &[&str]| {
        let args = std::iter::once("--no-replace-objects".into())
            .chain(args.iter().map(|part| (*part).to_owned()))
            .collect::<Vec<_>>();
        run_git_bytes(repo, &args)
    };
    let root = git(&["rev-parse", "--show-toplevel"])?;
    ensure!(
        std::str::from_utf8(&root)?.trim_end_matches('\n')
            == repo.to_str().context("non-UTF-8 repository root")?,
        "unexpected diagnostic repository root"
    );
    let head = git(&["rev-parse", "--verify", "HEAD^{commit}"])?;
    ensure!(
        std::str::from_utf8(&head)?.trim() == revision,
        "diagnostic checkout changed revision"
    );
    ensure!(
        git(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?.is_empty(),
        "diagnostic checkout is not clean"
    );
    Ok(())
}

fn write_row(row: serde_json::Value) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &row)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

fn report_first_failure(
    stderr: &mut impl Write,
    host: &str,
    state: GateState,
    prior: &[GateState],
    row: &serde_json::Value,
) {
    if state != GateState::Failed || prior.contains(&GateState::Failed) {
        return;
    }
    let id = row["id"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
        .unwrap_or("unconfirmed");
    let exit = row["exitCode"]
        .as_i64()
        .map_or_else(|| "unknown".to_owned(), |v| v.to_string());
    let line = format!(
        "first failed gate target={host} run={} attempt={} id={id} reason={} exit={exit} elapsedMs={}\n",
        row["run"], row["attempt"], row["reason"], row["elapsedMs"]
    );
    let _ = stderr.write(line.as_bytes());
}

fn write_component(temp: &Path, row: &serde_json::Value) -> Result<()> {
    let directory = temp.canonicalize()?.join("cockpit-linux-native-diagnostic");
    std::fs::create_dir(&directory)?;
    let mut file = std::fs::File::create_new(directory.join("component.json"))?;
    serde_json::to_writer(&mut file, row)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

fn single_oid(bytes: Vec<u8>) -> Result<String> {
    let value = String::from_utf8(bytes)?;
    let pin_value = value
        .strip_suffix('\n')
        .context("missing terminated Git object identity")?;
    ensure!(
        pin(pin_value),
        "Git object identity is missing or ambiguous"
    );
    Ok(pin_value.to_owned())
}

fn private_diagnostic_scratch(target: &Path) -> io::Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix(".native-gate-diagnostic-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(target)
}

fn run_plan(start: Instant) -> Result<i32> {
    let workflow = std::env::var("GITHUB_WORKFLOW_SHA")?;
    let candidate = std::env::var("AI_COCKPIT_VERIFICATION_CANDIDATE_SHA")?;
    let mode_name = std::env::var("AI_COCKPIT_VERIFICATION_MODE")?;
    let mode = mode(&mode_name)?;
    ensure!(
        pin(&workflow) && pin(&candidate),
        "diagnostic revisions must be complete"
    );
    let requested_target = std::env::var("VERIFICATION_NATIVE_TARGET")?;
    let workspace =
        PathBuf::from(std::env::var_os("GITHUB_WORKSPACE").context("missing diagnostic checkout")?)
            .canonicalize()?;
    let (run, attempt) =
        native_verification_dispatch::bind_hosted(&candidate, &mode_name, &requested_target)?;
    let controller = workspace.join("target/mac-workflow-source");
    ensure!(
        controller.canonicalize()? == controller,
        "diagnostic controller checkout must use its fixed canonical path"
    );
    let repo = workspace;
    git_clean_revision(&controller, &workflow)?;
    git_clean_revision(&repo, &candidate)?;
    let git = |args: &[&str]| {
        let args = std::iter::once("--no-replace-objects".into())
            .chain(args.iter().map(|part| (*part).to_owned()))
            .collect::<Vec<_>>();
        crate::gate_routing::run_git_bytes(&repo, &args)
    };
    let branch = std::env::var("VERIFICATION_DEFAULT_BRANCH")?;
    ensure!(
        !branch.is_empty(),
        "diagnostic event default branch is missing"
    );
    let default_ref = format!("refs/remotes/origin/{branch}^{{commit}}");
    let default_head = single_oid(git(&["rev-parse", "--verify", &default_ref])?)?;
    let base_object = single_oid(git(&["merge-base", "--all", &default_head, &candidate])?)?;
    let base = base_object.as_str();
    let manifest_path =
        super::resolve_repo_file(&repo, Path::new(MANIFEST), "diagnostic gate manifest")?;
    ensure!(
        manifest_path == repo.join(MANIFEST),
        "diagnostic manifest must use the registered path"
    );
    let manifest_bytes = crate::read_bounded_regular(&repo, &manifest_path)?;
    ensure!(
        git(&["show", &format!("{candidate}:{MANIFEST}")])? == manifest_bytes,
        "diagnostic manifest bytes do not match the exact source commit"
    );
    ensure!(
        manifest_bytes == REGISTERED_REPOSITORY_GATE_MANIFEST,
        "diagnostic manifest does not match the candidate-built executor registry"
    );
    let manifest = crate::repository_gate_inventory::parse_manifest(&manifest_bytes)?;
    crate::first_party_script_policy::reject_retired_gate_entries(&manifest)?;
    let changes = if mode == Mode::Ordinary {
        crate::gate_routing::git_changed_paths(&repo, base, &candidate)
            .and_then(|paths| {
                crate::gate_routing::git_impact_changes(&repo, base, &candidate, &paths)
            })
            .ok()
            .map(|(changes, _)| changes)
    } else {
        None
    };
    git_clean_revision(&repo, &candidate)?;
    let host = native_target().context("no supported native Linux architecture")?;
    let plan = diagnostic_gate_plan::compile(
        &manifest_bytes,
        DiagnosticSource {
            source_sha: &candidate,
            base_sha: base,
            workflow_sha: &workflow,
            requested_target: &requested_target,
            observed_target: host,
        },
        if mode == Mode::Ordinary {
            DiagnosticScope::Ordinary {
                verified_changes: changes.as_deref(),
            }
        } else {
            DiagnosticScope::ReleaseTests
        },
    )?;
    let _owner = session::enter()?;
    let runtime = std::env::current_exe()?.canonicalize()?;
    let target = repo.join("target");
    std::fs::create_dir_all(&target)?;
    ensure!(
        target.canonicalize()? == target,
        "diagnostic scratch escaped its source checkout"
    );
    let scratch = private_diagnostic_scratch(&target)?;
    let deadline = start + mode.owner_limit();
    let mut previous = BTreeMap::new();
    let mut states = Vec::new();
    let mut rows = Vec::new();
    let mut custody_uncertain = false;
    write_row(
        json!({"kind":"diagnostic_native_gate_plan","formalEvidence":false,"sourceSha":candidate,"baseSha":base,"workflowSha":workflow,"run":run,"attempt":attempt,"target":host,"mode":mode_name,"manifestDigest":plan.manifest_digest(),"executionOrder":plan.execution_order()}),
    )?;

    for id in plan.execution_order() {
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == *id)
            .context("planned gate missing from registry")?;
        let started = Instant::now();
        write_row(
            json!({"kind":"diagnostic_native_gate","phase":"in","id":id,"run":run,"attempt":attempt}),
        )?;
        let source_only = cockpit_repository::is_source_only_governance_repository(&repo);
        let no_terminal = terminal_unavailable(&repo);
        let mut test_diagnostic = None;
        let (state, reason, exit) =
            if custody_uncertain || super::interrupted() || Instant::now() >= deadline {
                (GateState::NotRun, "owner_stopped_or_deadline", None)
            } else if let Some(reason) = pending(gate, source_only, no_terminal) {
                (
                    GateState::Pending(reason),
                    "official_context_unavailable",
                    None,
                )
            } else if !dependencies_met(gate, &previous) {
                (GateState::Blocked, "prerequisite_unconfirmed", None)
            } else if gate.id == PROMOTION && no_terminal {
                (GateState::NotApplicable, UNATTACHED_TERMINAL_REASON, None)
            } else {
                git_clean_revision(&repo, &candidate)?;
                match execute_gate(
                    &repo,
                    &runtime,
                    scratch.path(),
                    base,
                    gate,
                    (deadline, mode),
                    ((&candidate, run, attempt), &mut test_diagnostic),
                ) {
                    Ok((GateState::Passed, _, exit)) if gate.id == STATUS && no_terminal => {
                        (GateState::NotApplicable, UNATTACHED_TERMINAL_REASON, exit)
                    }
                    Ok((GateState::Passed, _, exit)) if gate.id == STATUS => (
                        GateState::Pending(Pending::PostMergeDocumentation),
                        "registered_fixtures_passed_terminal_not_observed",
                        exit,
                    ),
                    Ok(observation) => observation,
                    Err(_) => {
                        custody_uncertain = true;
                        (
                            GateState::Failed,
                            "native_gate_execution_or_custody_unconfirmed",
                            None,
                        )
                    }
                }
            };
        let mut observation = json!({"kind":"diagnostic_native_gate","phase":"out","id":id,"run":run,"attempt":attempt,"state":state,"reason":reason,"exitCode":exit,"elapsedMs":started.elapsed().as_millis()});
        if state == GateState::NotApplicable && reason == HISTORICAL_UNAVAILABLE_REASON {
            observation["coverageClaimed"] = json!(false);
        }
        if let Some(test_diagnostic) = test_diagnostic {
            observation["testDiagnostic"] = test_diagnostic;
        }
        write_row(observation.clone())?;
        report_first_failure(&mut io::stderr(), host, state, &states, &observation);
        rows.push(observation);
        previous.insert(id.clone(), dependency_fact(state, reason));
        states.push(state);
    }
    git_clean_revision(&repo, &candidate)?;
    git_clean_revision(&controller, &workflow)?;
    if custody_uncertain {
        let _retained_for_owner = scratch.keep();
    } else {
        scratch.close()?;
    }
    let complete = !custody_uncertain && complete(&states);
    write_row(
        json!({"kind":"diagnostic_native_gate_result","sourceSha":candidate,"workflowSha":workflow,"run":run,"attempt":attempt,"target":host,"mode":mode_name,"formalEvidence":false,"gateCoverageComplete":complete,"cleanupUncertain":custody_uncertain,"planned":states.len(),"passed":states.iter().filter(|state| **state == GateState::Passed).count(),"notApplicable":states.iter().filter(|state| **state == GateState::NotApplicable).count(),"formalOutputs":{"governancePlan":"not_run","runtimeShadowExecution":"not_run","terminalWorkItemEvidence":"not_run","verus":"not_run"}}),
    )?;
    write_component(
        Path::new(&std::env::var_os("RUNNER_TEMP").context("runner temp is missing")?),
        &json!({"schemaVersion":1,"kind":"linux_native_gate_component","componentRole":match std::env::var("VERIFICATION_COMMON_COMPONENT").as_deref() { Ok("release-common") => "release-common", Ok("release-parallel") => "release-parallel", _ => "selected" },"candidateSha":candidate,"baseSha":base,"workflowSha":workflow,"runId":run,"runAttempt":attempt,"nativeTarget":host,"mode":mode_name,"formalEvidence":false,"gateCoverageComplete":complete,"cleanupUncertain":custody_uncertain,"manifestDigest":plan.manifest_digest(),"executionOrder":plan.execution_order(),"gateObservations":rows,"attributedCaseCounts":"not_observed"}),
    )?;
    Ok(if complete { 0 } else { 1 })
}

fn read_workspace_group_diagnostic(
    path: &Path,
    capture_complete: bool,
) -> Result<serde_json::Value, &'static str> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    const LIMIT: u64 = 2 * 1024 * 1024;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| "report_unavailable")?;
    let metadata = file.metadata().map_err(|_| "report_unavailable")?;
    if !metadata.is_file() {
        return Err("report_unavailable");
    }
    if metadata.len() > LIMIT {
        return Err("report_over_limit");
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "report_unavailable")?;
    if bytes.len() as u64 != metadata.len() {
        return Err("report_changed");
    }
    let receipt = serde_json::from_slice(&bytes).map_err(|_| "report_invalid")?;
    let mut summary = workspace_group_diagnostic(&receipt).ok_or("report_binding")?;
    if let Some(cases) = crate::workspace_package_runner::observed_repository_passes(&receipt) {
        if capture_complete {
            const MAX_REPORTED: usize = 32;
            summary["observedPassedCases"] = json!({
                "package":"cockpit-repository", "targetKind":"lib", "state":"passed", "exitCode":0,
                "names":cases.iter().take(MAX_REPORTED).collect::<Vec<_>>(),
                "omitted":cases.len().saturating_sub(MAX_REPORTED)
            });
        }
        let mut diagnostic = io::stderr().lock();
        for case in cases {
            if writeln!(
                diagnostic,
                "workspace cockpit-repository lib observed ok {case}"
            )
            .is_err()
            {
                break;
            }
        }
    }
    if capture_complete {
        let targets = crate::workspace_package_runner::observed_test_target_passes(&receipt);
        if !targets.is_empty() {
            summary["observedPassedCases"]["targets"] = json!(targets);
            summary["observedPassedCases"]["unlistedTargets"] = json!("unknown");
        }
    }
    if !capture_complete && let Some(groups) = summary["redGroups"].as_array_mut() {
        for group in groups {
            group["case"] = serde_json::Value::Null;
        }
    }
    Ok(summary)
}

fn workspace_group_diagnostic(report: &serde_json::Value) -> Option<serde_json::Value> {
    use crate::workspace_package_runner::{GroupFailureReason, owned_failure::valid_id};
    let groups = report["groups"].as_array()?;
    let inventory = report["targetInventory"].as_array()?;
    if report["schemaVersion"] != 1 || groups.len() > 1024 || inventory.len() > 2048 {
        return None;
    }
    if groups.is_empty()
        && inventory.is_empty()
        && report["state"] == "failed"
        && report["failurePhase"] == "runner_setup"
    {
        return Some(json!({"state":"runner_setup", "groups":null}));
    }
    let receipt_state = match report["state"].as_str()? {
        "passed" => "passed",
        "failed" => "failed",
        _ => return None,
    };
    let digest = report["metadataDigest"].as_str()?;
    let hex = digest.strip_prefix("sha256:")?;
    if groups.is_empty()
        || report["groupMetadataDigest"] != digest
        || hex.len() != 64
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let exact_id = |row: &serde_json::Value| {
        let id = format!(
            "{}/{}/{}",
            row["package"].as_str()?,
            row["kind"].as_str()?,
            row["name"].as_str()?
        );
        (id.split('/').count() == 3 && valid_id(&id)).then_some(id)
    };
    let mut selected = std::collections::BTreeSet::new();
    let mut partitions = std::collections::VecDeque::new();
    for row in inventory {
        if !row["selected"].as_bool()? {
            continue;
        }
        let id = exact_id(row)?;
        if let Some(parts) = crate::workspace_package_runner::diagnostic_partitions(&id) {
            for (part, args) in parts {
                if !selected.insert(part.clone()) {
                    return None;
                }
                partitions.push_back((id.clone(), part, args));
            }
        } else if !selected.insert(id) {
            return None;
        }
    }
    let timing = report["timing"]["groups"].as_array()?;
    if timing.len() > groups.len() {
        return None;
    }
    let mut elapsed = BTreeMap::new();
    for event in timing {
        let id = event["id"].as_str()?;
        let millis = event["elapsedMs"].as_u64()?;
        if !selected.contains(id) || millis > 6_300_000 || elapsed.insert(id, millis).is_some() {
            return None;
        }
    }
    let mut pass = 0;
    let mut red = 0;
    let mut not_run = 0;
    let mut blocked = 0;
    let mut failed = Vec::new();
    for row in groups {
        let target = exact_id(row)?;
        let id = row["id"].as_str()?;
        if !selected.remove(id) {
            return None;
        }
        if target != id {
            let (expected, part, args) = partitions.pop_front()?;
            if target != expected || id != part || row["args"] != json!(args) {
                return None;
            }
        }
        match row["state"].as_str()? {
            "passed" => pass += 1,
            "not_run" => not_run += 1,
            "blocked" => blocked += 1,
            "failed" => {
                red += 1;
                let reason: GroupFailureReason =
                    serde_json::from_value(row["failureReason"].clone()).ok()?;
                let exit = row["processExitCode"]
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok());
                let signal = row["terminationSignal"]
                    .as_i64()
                    .filter(|n| (1..=127).contains(n));
                let timed_out = row["timedOut"].as_bool()?;
                if (!row["processExitCode"].is_null() && exit.is_none())
                    || (!row["terminationSignal"].is_null() && signal.is_none())
                {
                    return None;
                }
                if failed.len() < 16 {
                    let case = if !timed_out
                        && signal.is_none()
                        && exit.is_some_and(|code| code != 0)
                        && reason == GroupFailureReason::CommandFailed
                    {
                        serde_json::from_value(row["failedObservation"].clone())
                            .ok()
                            .and_then(|observed| {
                                let mut projected = failed_case_projection(&observed)?;
                                if id == "cockpit-cli/test/workspace_coverage_ordinary"
                                    && projected["name"]
                                        == crate::workspace_package_runner::progress::WORKSPACE_PROFILE_CASE
                                    && observed.panic_position.is_some()
                                    && let Some(failure) = observed.workspace_profile_failure.as_ref()
                                {
                                    projected["workspaceProfileFailure"] = json!(failure);
                                }
                                Some(projected)
                            })
                    } else {
                        None
                    };
                    failed.push(json!({"id":id, "reason":reason, "exitCode":exit,
                        "signal":signal, "timedOut":timed_out, "elapsedMs":elapsed.get(id),
                        "case":case}));
                }
            }
            _ => return None,
        }
    }
    if !partitions.is_empty()
        || !selected.is_empty()
        || (receipt_state == "passed") != (pass == groups.len())
    {
        return None;
    }
    Some(json!({
        "state": receipt_state, "planned": groups.len(), "passed":pass, "failed":red,
        "notRun":not_run, "blocked":blocked, "redGroups":failed, "omittedRedGroups":red-failed.len(),
    }))
}

fn failed_case_projection(
    observation: &crate::workspace_package_runner::progress::FailedTestObservation,
) -> Option<serde_json::Value> {
    let name = crate::workspace_package_runner::progress::diagnostic_failed_case(observation)?;
    let classification = if observation.panic_position.is_some() {
        "panic_observed"
    } else {
        "libtest_failure"
    };
    Some(json!({"name":name,"state":"failed","classification":classification}))
}

fn direct_registered_failed_case(
    command: &[String],
    exit: Option<i32>,
    stdout: &str,
    stderr: &str,
) -> Option<serde_json::Value> {
    if exit != Some(101)
        || !command
            .iter()
            .take(2)
            .map(String::as_str)
            .eq(["cargo", "test"])
    {
        return None;
    }
    let Some(separator) = command.iter().position(|arg| arg == "--") else {
        let args = command.iter().map(String::as_str).collect::<Vec<_>>();
        let [
            "cargo",
            "test",
            "--locked",
            "--offline",
            "-p",
            package,
            "--test",
            target,
        ] = args.as_slice()
        else {
            return None;
        };
        if [package, target].iter().any(|name| {
            name.is_empty()
                || name.len() > 100
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        }) {
            return None;
        }
        let name = whole_target_failed_case(stdout)?;
        let observation =
            crate::workspace_package_runner::progress::failure_observation(stdout, stderr);
        let mut result = failed_case_projection(&observation)?;
        if result["name"] != name {
            return None;
        }
        result["target"] = json!({"package":package,"kind":"test","name":target});
        if let Some((line, column)) = observation.panic_position {
            result["panicPosition"] = json!({"line":line,"column":column});
        }
        return Some(result);
    };
    let cargo = &command[..separator];
    let target = |arg: &str| {
        matches!(arg, "--lib" | "--test" | "--bin")
            || arg.starts_with("--test=")
            || arg.starts_with("--bin=")
    };
    let package = |arg: &str| {
        matches!(arg, "-p" | "--package")
            || arg.starts_with("--package=")
            || arg.strip_prefix("-p").is_some_and(|name| !name.is_empty())
    };
    if cargo.iter().filter(|arg| package(arg)).count() != 1
        || cargo.iter().filter(|arg| target(arg)).count() != 1
        || cargo.iter().any(|arg| arg.contains(['*', '?', '[', ']']))
        || cargo.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "--workspace"
                    | "--all"
                    | "--all-targets"
                    | "--tests"
                    | "--bins"
                    | "--examples"
                    | "--benches"
                    | "--doc"
                    | "--example"
                    | "--bench"
            ) || arg.starts_with("--example=")
                || arg.starts_with("--bench=")
        })
    {
        return None;
    }
    let selectors =
        crate::no_warnings::exact_harness_selectors(&command[separator + 1..]).ok()??;
    if selectors.len() != 1 {
        return None;
    }
    let mut starts = stdout.lines().filter(|line| line.starts_with("running "));
    let mut summaries = stdout
        .lines()
        .filter(|line| line.starts_with("test result: "));
    if starts.next() != Some("running 1 test")
        || starts.next().is_some()
        || !summaries
            .next()?
            .starts_with("test result: FAILED. 0 passed; 1 failed; 0 ignored;")
        || summaries.next().is_some()
    {
        return None;
    }
    let observation =
        crate::workspace_package_runner::progress::failure_observation(stdout, stderr);
    let name = crate::workspace_package_runner::progress::diagnostic_failed_case(&observation)?;
    if !selectors.contains(name) {
        return None;
    }
    failed_case_projection(&observation)
}

fn whole_target_failed_case(stdout: &str) -> Option<&str> {
    let mut starts = stdout.lines().filter(|line| line.starts_with("running "));
    let header = starts.next()?;
    if starts.next().is_some() {
        return None;
    }
    let (results, remaining) = stdout
        .trim_start_matches('\n')
        .strip_prefix(header)?
        .strip_prefix('\n')?
        .split_once("\nfailures:\n")?;
    let (details, rollup) = remaining.rsplit_once("\nfailures:\n")?;
    let mut rows = BTreeMap::new();
    let mut failed = None;
    let mut passed = 0;
    let mut ignored = 0;
    for row in results.lines().filter(|row| !row.is_empty()) {
        let (name, state) = row.strip_prefix("test ")?.split_once(" ... ")?;
        if name.is_empty() || rows.insert(name, state).is_some() {
            return None;
        }
        match state {
            "ok" => passed += 1,
            "ignored" => ignored += 1,
            "FAILED" if failed.is_none() => failed = Some(name),
            _ => return None,
        }
    }
    let failed = failed?;
    if header
        != format!(
            "running {} {}",
            rows.len(),
            if rows.len() == 1 { "test" } else { "tests" }
        )
    {
        return None;
    }
    let (listed, summary) = rollup.trim_start_matches('\n').split_once("\n\n")?;
    let expected_title = format!("---- {failed} stdout ----");
    let mut detail_titles = details.lines().filter(|line| line.starts_with("---- "));
    if listed.strip_prefix("    ") != Some(failed)
        || detail_titles.next() != Some(expected_title.as_str())
        || detail_titles.next().is_some()
        || stdout
            .lines()
            .filter(|line| line.starts_with("test result: "))
            .count()
            != 1
    {
        return None;
    }
    let expected = format!(
        "test result: FAILED. {passed} passed; 1 failed; {ignored} ignored; 0 measured; 0 filtered out; finished in "
    );
    let elapsed = summary
        .strip_suffix('\n')?
        .trim_end_matches('\n')
        .strip_prefix(&expected)?
        .strip_suffix('s')?;
    let (seconds, fraction) = elapsed.split_once('.')?;
    (!seconds.is_empty()
        && seconds.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.len() == 2
        && fraction.bytes().all(|byte| byte.is_ascii_digit()))
    .then_some(failed)
}

fn workspace_case_capture_complete(
    code: Option<i32>,
    overflow: bool,
    stdout: &[u8],
    stderr: &[u8],
) -> bool {
    code.is_some()
        && !overflow
        && std::str::from_utf8(stdout).is_ok()
        && std::str::from_utf8(stderr).is_ok()
}

fn workspace_start_witness(bytes: &[u8]) -> Option<&'static str> {
    const STATES: &[&str] = &[
        "admitted",
        "revision",
        "parent_pid",
        "self_exe",
        "parent_exe",
        "parent_identity",
        "parent_cmdline",
        "parent_arguments",
        "report_location",
        "scratch_canonical",
        "scratch_metadata",
        "scratch_mode",
        "initial_guard",
        "initial_write",
    ];
    let bounded = &bytes[..bytes.len().min(4096)];
    let mut rows = bounded
        .split_inclusive(|byte| *byte == b'\n')
        .filter_map(|line| {
            let line = line.strip_suffix(b"\n")?;
            line.strip_prefix(b"workspace_live_start_v1 ")
        });
    let reason = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    STATES
        .iter()
        .copied()
        .find(|state| reason == state.as_bytes())
}

fn diagnostic_zero_cargo_profile_setting(key: &std::ffi::OsStr, value: &std::ffi::OsStr) -> bool {
    value == "0"
        && [
            "CARGO_PROFILE_DEV_DEBUG",
            "CARGO_PROFILE_TEST_DEBUG",
            "CARGO_INCREMENTAL",
        ]
        .iter()
        .any(|name| key == *name)
}

fn execute_gate(
    repo: &Path,
    runtime: &Path,
    scratch: &Path,
    base: &str,
    gate: &GateDefinition,
    (deadline, mode): (Instant, Mode),
    (identity, test_diagnostic): ((&str, u64, u64), &mut Option<serde_json::Value>),
) -> Result<(GateState, &'static str, Option<i32>)> {
    use crate::native_gate_execution::mixed_governance_paired_gate as paired;
    if super::interrupted() || Instant::now() >= deadline {
        return Ok((GateState::NotRun, "owner_stopped_or_deadline", None));
    }
    let workspace = gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID
        && gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND;
    let workspace_report = scratch.join("workspace.json");
    let mut observe_workspace = |code, capture_state, can_read, capture_complete| {
        if workspace {
            let (report_state, observation) = if can_read {
                match read_workspace_group_diagnostic(&workspace_report, capture_complete) {
                    Ok(report) => ("observed", Some(report)),
                    Err(reason) => (reason, None),
                }
            } else {
                ("withheld_unconfirmed_capture", None)
            };
            let cases_observed = observation.as_ref().is_some_and(|report| {
                !report["observedPassedCases"].is_null()
                    || report["redGroups"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|row| !row["case"].is_null())
            });
            let row = json!({
                "kind": "diagnostic_native_workspace_groups", "formalEvidence": false,
                "sourceSha": identity.0, "run": identity.1, "attempt": identity.2,
                "gateExitCode": code,
                "caseAttribution": if cases_observed {"partial"} else {"not_observed"},
                "captureState": capture_state, "reportState": report_state, "observation": observation,
            });
            let _ = write_row(row.clone());
            *test_diagnostic = Some(row);
        }
    };
    let source_governance =
        crate::native_governance_integrity::is_registered_gate(&gate.id, &gate.command);
    let governance_report = scratch.join("governance-source-only.json");
    let paired_profile = paired::selected(&gate.id, &gate.command)?;
    let direct = paired_profile.is_none() && !workspace;
    let (stdout, stderr, exit) = if let Some(profile) = paired_profile {
        let capture = tempfile::Builder::new()
            .prefix("paired-")
            .tempdir_in(scratch)?;
        let receipt = paired::run_until(
            profile,
            repo,
            capture.path(),
            VERIFICATION_NODE_TIMEOUT,
            Some(deadline),
        )?;
        let (stdout, stderr) = paired::checked_output(&receipt, capture.path(), profile.id())?;
        (stdout, stderr, Some(0))
    } else {
        let mut command = if source_governance {
            ensure!(
                cockpit_repository::is_source_only_governance_repository(repo),
                "diagnostic governance proof no longer confirms unattached source"
            );
            let mut command = Command::new(runtime);
            command
                .args([
                    cockpit_verification::gate_plan::SOURCE_GOVERNANCE_RUNTIME_COMMAND,
                    "--repo",
                ])
                .arg(repo)
                .arg("--report")
                .arg(&governance_report)
                .args(["--scope", "source-only"]);
            command
        } else if workspace {
            let mut command = Command::new(runtime);
            command
                .arg("__workspace-package-tests")
                .arg("--repo")
                .arg(repo)
                .arg("--report")
                .arg(&workspace_report);
            command
        } else {
            let (program, args) = gate
                .command
                .split_first()
                .context("empty registered diagnostic command")?;
            ensure!(program == "cargo", "unsupported diagnostic gate executable");
            super::registered_source_command(program, args, gate)
        };
        if gate.id == cockpit_verification::retirement_policy::GATE_ID {
            let pair = crate::native_gate_execution::retirement_base(
                gate.command.iter().map(std::ffi::OsStr::new),
                base,
            )
            .context("retirement gate command differs from registration")?;
            command.args(pair);
        }
        if gate.id == cockpit_cli::cross_wi_acceptance::GATE_ID {
            let arguments =
                cockpit_cli::cross_wi_acceptance::bind_registered_runtime(&gate.command, runtime)?;
            let (program, args) = arguments
                .split_first()
                .context("missing bound cross-WI command")?;
            command = super::registered_source_command(program, args, gate);
        }
        command
            .env_clear()
            .envs(std::env::vars_os().filter(|(key, value)| {
                [
                    "HOME",
                    "PATH",
                    "TMPDIR",
                    "CARGO_HOME",
                    "CARGO_TARGET_DIR",
                    "RUSTUP_HOME",
                    "RUSTUP_TOOLCHAIN",
                    "RUSTFLAGS",
                    "CARGO_ENCODED_RUSTFLAGS",
                    "CI",
                    "LANG",
                    "LC_ALL",
                ]
                .iter()
                .any(|name| key == *name)
                    || diagnostic_zero_cargo_profile_setting(key, value)
            }))
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTDOCFLAGS")
            .env("RUSTFLAGS", "-D warnings")
            .env("RUSTDOCFLAGS", "-D warnings")
            .envs(crate::native_gate_execution::registered_test_environment::isolated_git_config());
        if gate.id == cockpit_verification::gate_plan::INTERFACE_REFERENCE_GENERATION_GATE_ID {
            command.env(cockpit_cli::INTERFACE_REFERENCE_BINARY_ENV, runtime);
        }
        command
            .envs(
                crate::native_gate_execution::registered_test_environment::for_cargo_tests(
                    &gate.command,
                )?,
            )
            .env("AI_COCKPIT_WARNING_RUNNER_BIN", runtime)
            .current_dir(repo)
            .stdin(Stdio::null());
        use crate::workspace_package_runner::{
            DIAGNOSTIC_PROGRESS, DIAGNOSTIC_REVISION, diagnostic_snapshot,
        };
        command.env_remove(DIAGNOSTIC_REVISION);
        let capture = if workspace {
            command.env(DIAGNOSTIC_REVISION, identity.0);
            let path = scratch.join(DIAGNOSTIC_PROGRESS);
            let mut latest = None;
            let mut last_periodic = None;
            session::capture_diagnostic_observed(
                &mut command,
                mode.workspace_limit(),
                deadline,
                &mut |phase| {
                    let sample = diagnostic_snapshot(&path, identity.0);
                    let state = sample
                        .as_ref()
                        .map_or_else(|reason| *reason, |_| "snapshot_observed");
                    if phase == "periodic" {
                        if last_periodic == Some(state)
                            && sample
                                .as_ref()
                                .ok()
                                .is_none_or(|value| Some(value) == latest.as_ref())
                        {
                            return;
                        }
                        last_periodic = Some(state);
                    }
                    if let Ok(sample) = sample {
                        latest = Some(sample);
                    }
                    let _ = write_row(json!({
                        "kind":"diagnostic_native_workspace_progress","formalEvidence":false,
                        "sourceSha":identity.0,"run":identity.1,"attempt":identity.2,"phase":phase,
                        "observation":latest,"snapshotState":state,
                    }));
                },
            )
        } else {
            session::capture_diagnostic(&mut command, Some(VERIFICATION_NODE_TIMEOUT), deadline)
        };
        let (output, stop, overflow) = match capture {
            Ok(value) => value,
            Err(error) if error.is::<session::StoppedBeforeLaunch>() => {
                return Ok((GateState::NotRun, "owner_stopped_or_deadline", None));
            }
            Err(error) => {
                observe_workspace(None, "custody_unconfirmed", false, false);
                return Err(error.context("diagnostic process custody unconfirmed"));
            }
        };
        let code = output.status.code();
        if workspace {
            let _ = write_row(json!({
                "kind":"diagnostic_native_workspace_start","formalEvidence":false,
                "sourceSha":identity.0,"run":identity.1,"attempt":identity.2,
                "startState":workspace_start_witness(&output.stderr).unwrap_or("unobserved"),
            }));
        }
        if let Some(stop) = stop {
            observe_workspace(
                code,
                match stop {
                    session::CaptureStop::Interrupted => "interrupted",
                    session::CaptureStop::Drain => "capture_incomplete",
                    _ => "timed_out",
                },
                false,
                false,
            );
            return Ok((
                GateState::Failed,
                match stop {
                    session::CaptureStop::Interrupted => "native_gate_interrupted",
                    session::CaptureStop::Owner => "diagnostic_owner_timeout",
                    session::CaptureStop::Local if workspace => "diagnostic_workspace_timeout",
                    session::CaptureStop::Local => "native_gate_timeout",
                    session::CaptureStop::Both if workspace => {
                        "diagnostic_owner_and_workspace_timeout"
                    }
                    session::CaptureStop::Both => "diagnostic_owner_and_gate_timeout",
                    session::CaptureStop::Drain => "diagnostic_capture_incomplete",
                },
                code,
            ));
        }
        observe_workspace(
            code,
            if overflow {
                "output_limit"
            } else {
                "completed"
            },
            true,
            workspace_case_capture_complete(code, overflow, &output.stdout, &output.stderr),
        );
        if overflow {
            return Ok((GateState::Failed, "native_gate_output_limit", code));
        }
        let Ok(stdout) = String::from_utf8(output.stdout) else {
            return Ok((GateState::Failed, "native_gate_output_invalid", code));
        };
        let Ok(stderr) = String::from_utf8(output.stderr) else {
            return Ok((GateState::Failed, "native_gate_output_invalid", code));
        };
        (stdout, stderr, code)
    };
    if confirmed_historical_unavailable(repo, gate, exit, &stdout, &stderr) {
        return Ok((
            GateState::NotApplicable,
            HISTORICAL_UNAVAILABLE_REASON,
            exit,
        ));
    }
    if exit != Some(0) {
        if direct {
            *test_diagnostic = direct_registered_failed_case(&gate.command, exit, &stdout, &stderr)
                .map(|observation| json!({"caseAttribution":"partial","observation":observation}));
        }
        return Ok((GateState::Failed, "native_gate_nonzero_or_signal", exit));
    }
    if crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, &stdout).is_err() {
        return Ok((
            GateState::Failed,
            "native_gate_execution_evidence_missing",
            exit,
        ));
    }
    if !crate::no_warnings::warning_diagnostics(&format!("{stdout}\n{stderr}")).is_empty() {
        return Ok((GateState::Failed, "native_gate_warning", exit));
    }
    if workspace
        && crate::workspace_package_runner::read_workspace_coverage_at(
            repo,
            &workspace_report,
            true,
        )
        .is_err()
    {
        return Ok((
            GateState::Failed,
            "native_workspace_coverage_unconfirmed",
            exit,
        ));
    }
    if gate.id == cockpit_cli::cross_wi_acceptance::GATE_ID
        && cockpit_cli::cross_wi_acceptance::parse_evidence(&stdout).is_err()
    {
        return Ok((
            GateState::Failed,
            "native_cross_wi_coverage_unconfirmed",
            exit,
        ));
    }
    let scope = if source_governance {
        let confirmed = crate::read_bounded_regular(repo, &governance_report)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .is_some_and(|receipt| confirm_source_governance(&receipt));
        if !confirmed {
            return Ok((
                GateState::Failed,
                "native_source_governance_unconfirmed",
                exit,
            ));
        }
        "native_governance_source_only"
    } else if gate.id == RUNTIME_SHADOW_GATE_ID {
        "native_runtime_shadow_source_policy_only"
    } else if gate.id == cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_ID {
        "native_documentation_source_only"
    } else {
        "native_gate_confirmed"
    };
    Ok((GateState::Passed, scope, exit))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn diagnostic_workspace_scratch_is_private_at_creation() {
    use std::os::unix::fs::PermissionsExt;
    let target = tempfile::tempdir().unwrap();
    let scratch = private_diagnostic_scratch(target.path()).unwrap();
    assert_eq!(
        scratch.path().metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[cfg(test)]
#[test]
fn workspace_profile_diagnostic_emits_only_the_two_known_labels() {
    use crate::workspace_package_runner::progress::{WORKSPACE_PROFILE_CASE, failure_observation};

    let digest = format!("sha256:{}", "a".repeat(64));
    let observed = |case: &str, marker: &str, finished: bool| {
        let terminal = if finished {
            "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s"
        } else {
            ""
        };
        let stdout = format!(
            "running 1 test\ntest {case} ... FAILED\n\nfailures:\n\n---- {case} stdout ----\n\nthread '{case}' panicked at fixture.rs:12:2:\n{marker}\nDO_NOT_EXPORT\n\nfailures:\n    {case}\n\n{terminal}\n"
        );
        failure_observation(
            &stdout,
            " Running tests/fixture.rs (target/debug/deps/fixture)\n",
        )
    };
    let known = "COCKPIT_WORKSPACE_PROFILE_FAILURE:minimum:exit_status";
    let duplicate_block = format!("{known}\n---- {WORKSPACE_PROFILE_CASE} stdout ----");
    let conflicting_block = format!("{known}\n---- {WORKSPACE_PROFILE_CASE} stderr ----");
    for (group, case, marker, finished, expect_labels) in [
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            known,
            true,
            true,
        ),
        ("other", WORKSPACE_PROFILE_CASE, known, true, false),
        (
            "workspace_coverage_ordinary",
            "other_case",
            known,
            true,
            false,
        ),
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            known,
            false,
            false,
        ),
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            "COCKPIT_WORKSPACE_PROFILE_FAILURE:unknown:exit_status",
            true,
            false,
        ),
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            "COCKPIT_WORKSPACE_PROFILE_FAILURE:minimum:DO_NOT_EXPORT",
            true,
            false,
        ),
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            "COCKPIT_WORKSPACE_PROFILE_FAILURE:minimum:exit_status\nCOCKPIT_WORKSPACE_PROFILE_FAILURE:minimum:exit_status",
            true,
            false,
        ),
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            duplicate_block.as_str(),
            true,
            false,
        ),
        (
            "workspace_coverage_ordinary",
            WORKSPACE_PROFILE_CASE,
            conflicting_block.as_str(),
            true,
            false,
        ),
    ] {
        let id = format!("cockpit-cli/test/{group}");
        let observation = observed(case, marker, finished);
        let report = json!({
            "schemaVersion":1,"state":"failed","metadataDigest":digest,"groupMetadataDigest":digest,
            "targetInventory":[{"package":"cockpit-cli","kind":"test","name":group,"selected":true}],
            "timing":{"groups":[{"id":id,"elapsedMs":12}]},
            "groups":[{"package":"cockpit-cli","kind":"test","name":group,"id":id,
                "state":"failed","processExitCode":101,"timedOut":false,
                "failureReason":"command_failed","diagnostic":"DO_NOT_EXPORT",
                "failedObservation":observation}],
        });
        let output = workspace_group_diagnostic(&report).unwrap();
        assert_eq!(output["state"], "failed");
        let case = &output["redGroups"][0]["case"];
        if finished {
            assert_eq!(case["classification"], "panic_observed");
        }
        let labels = &case["workspaceProfileFailure"];
        if expect_labels {
            assert_eq!(
                labels,
                &json!({"fixtureProfile":"minimum","assertion":"exit_status"})
            );
        } else {
            assert!(labels.is_null());
        }
        assert!(!output.to_string().contains("DO_NOT_EXPORT"));
    }
}

#[cfg(test)]
#[test]
fn diagnostic_workspace_readout_preserves_stock_failure_and_withholds_raw_content() {
    let digest = format!("sha256:{}", "a".repeat(64));
    let mut report = json!({
        "schemaVersion": 1, "state":"failed", "metadataDigest": digest, "groupMetadataDigest": digest,
        "targetInventory":[{"package":"fixture","kind":"test","name":"suite","selected":true}],"timing":{"groups":[{"id":"fixture/test/suite","elapsedMs":12}]},
        "groups":[{"package":"fixture","kind":"test","name":"suite","id":"fixture/test/suite",
            "state":"failed","processExitCode":101,"timedOut":false,
            "failureReason":"command_failed","diagnostic":"DO_NOT_EXPORT",
            "failedObservation":{"cargoFinishedMs":null,"libtestFinishedMs":12,
                                 "reportedFailedCase":"cases::failed", "panicPosition":[12,2]}}],
    });
    let got = workspace_group_diagnostic(&report).unwrap();
    assert_eq!(got["redGroups"][0]["exitCode"], 101);
    assert_eq!(got["redGroups"][0]["elapsedMs"], 12);
    assert_eq!(
        got["redGroups"][0]["case"],
        json!({
            "name":"cases::failed","state":"failed","classification":"panic_observed"
        })
    );
    let mut invalid = report.clone();
    invalid["groups"][0]["failedObservation"]["reportedFailedCase"] =
        json!("/private/DO_NOT_EXPORT");
    assert!(workspace_group_diagnostic(&invalid).unwrap()["redGroups"][0]["case"].is_null());
    assert!(!got.to_string().contains("DO_NOT_EXPORT"));
    let mut incomplete = report.clone();
    incomplete["groups"][0]["failedObservation"]["libtestFinishedMs"] = serde_json::Value::Null;
    assert!(workspace_group_diagnostic(&incomplete).unwrap()["redGroups"][0]["case"].is_null());
    assert!(workspace_case_capture_complete(Some(101), false, b"", b""));
    assert!(!workspace_case_capture_complete(None, false, b"", b""));
    assert!(!workspace_case_capture_complete(Some(101), true, b"", b""));
    assert!(!workspace_case_capture_complete(
        Some(101),
        false,
        &[255],
        b""
    ));
    assert!(!workspace_case_capture_complete(
        Some(101),
        false,
        b"",
        &[255]
    ));
    let mut pass = report.clone();
    pass["state"] = json!("passed");
    pass["groups"][0]["state"] = json!("passed");
    pass["groups"][0]["processExitCode"] = json!(0);
    assert_eq!(workspace_group_diagnostic(&pass).unwrap()["passed"], 1);
    assert_eq!(
        workspace_group_diagnostic(&pass).unwrap()["redGroups"],
        json!([])
    );
    let mut timed = report.clone();
    timed["groups"][0]["processExitCode"] = serde_json::Value::Null;
    timed["groups"][0]["terminationSignal"] = json!(9);
    timed["groups"][0]["timedOut"] = json!(true);
    timed["groups"][0]["failureReason"] = json!("timeout");
    let timed = workspace_group_diagnostic(&timed).unwrap();
    assert_eq!(timed["redGroups"][0]["signal"], 9);
    assert_eq!(timed["redGroups"][0]["timedOut"], true);
    assert!(timed["redGroups"][0]["case"].is_null());
    report["targetInventory"][0]["name"] = json!("other");
    assert!(workspace_group_diagnostic(&report).is_none());
    let setup = json!({"schemaVersion":1,"state":"failed","failurePhase":"runner_setup",
        "groups":[],"targetInventory":[],"failureDiagnosticTail":"DO_NOT_EXPORT"});
    assert_eq!(
        workspace_group_diagnostic(&setup).unwrap(),
        json!({"state":"runner_setup","groups":null})
    );
}

#[cfg(test)]
#[test]
fn workspace_diagnostic_requires_the_complete_ordered_amendment_selection() {
    let target = json!({"package":"cockpit-cli","kind":"test","name":"contract_amendment_processes","selected":true});
    let digest = format!("sha256:{}", "0".repeat(64));
    let mut groups = Vec::new();
    for (id, args) in crate::workspace_package_runner::diagnostic_partitions(
        "cockpit-cli/test/contract_amendment_processes",
    )
    .unwrap()
    {
        assert!(crate::workspace_package_runner::owned_failure::valid_id(
            &id
        ));
        let mut row = target.clone();
        row["id"] = json!(id);
        row["args"] = json!(args);
        row["state"] = json!("passed");
        groups.push(row);
    }
    assert_eq!(groups.len(), 3);
    assert!(!crate::workspace_package_runner::owned_failure::valid_id(
        "cockpit-cli/test/contract_amendment_processes/other"
    ));
    let mut report = json!({"schemaVersion":1,"state":"passed","metadataDigest":digest,"groupMetadataDigest":digest,
        "targetInventory":[target],"timing":{"groups":[{"id":groups[0]["id"],"elapsedMs":13}]},"groups":groups});
    assert_eq!(workspace_group_diagnostic(&report).unwrap()["passed"], 3);
    for (key, value) in [
        ("id", groups[1]["id"].clone()),
        ("args", json!([])),
        ("name", json!("other")),
    ] {
        let mut bad = report.clone();
        bad["groups"][0][key] = value;
        assert!(workspace_group_diagnostic(&bad).is_none());
    }
    report["groups"].as_array_mut().unwrap().swap(1, 2);
    assert!(workspace_group_diagnostic(&report).is_none());
    report["groups"].as_array_mut().unwrap().pop();
    assert!(workspace_group_diagnostic(&report).is_none());
}

#[cfg(test)]
#[test]
fn workspace_start_witness_withholds_unknown_duplicate_and_incomplete_rows() {
    assert_eq!(
        workspace_start_witness(b"workspace_live_start_v1 parent_exe\n"),
        Some("parent_exe")
    );
    assert_eq!(
        workspace_start_witness(b"workspace_live_start_v1 admitted\n"),
        Some("admitted")
    );
    assert_eq!(
        workspace_start_witness(b"workspace_live_start_v1 parent_exe"),
        None
    );
    assert_eq!(
        workspace_start_witness(b"workspace_live_start_v1 anything\n"),
        None
    );
    assert_eq!(
        workspace_start_witness(
            b"workspace_live_start_v1 admitted\nworkspace_live_start_v1 parent_exe\n"
        ),
        None
    );
}

#[cfg(test)]
#[test]
fn diagnostic_profile_environment_preserves_only_explicit_zero_settings() {
    use std::ffi::OsStr;
    for key in [
        "CARGO_PROFILE_DEV_DEBUG",
        "CARGO_PROFILE_TEST_DEBUG",
        "CARGO_INCREMENTAL",
    ] {
        assert!(diagnostic_zero_cargo_profile_setting(
            OsStr::new(key),
            OsStr::new("0")
        ));
        for value in ["", "00", "1", "2", "false", " 0"] {
            assert!(!diagnostic_zero_cargo_profile_setting(
                OsStr::new(key),
                OsStr::new(value)
            ));
        }
    }
    assert!(!diagnostic_zero_cargo_profile_setting(
        OsStr::new("CARGO_PROFILE_TEST_OPT_LEVEL"),
        OsStr::new("0")
    ));
}

#[test]
fn first_failure_preserves_unknown_exit_and_never_retries_stderr() {
    let row = json!({"id":"sample", "run":3, "attempt":2, "reason":"native_gate_timeout",
        "exitCode":null, "elapsedMs":17, "stdout":"private"});
    let mut out = Vec::new();
    for state in [GateState::Passed, GateState::Blocked, GateState::NotRun] {
        report_first_failure(&mut out, "host", state, &[], &row);
    }
    report_first_failure(
        &mut out,
        "host",
        GateState::Failed,
        &[GateState::Blocked],
        &row,
    );
    report_first_failure(
        &mut out,
        "host",
        GateState::Failed,
        &[GateState::Failed],
        &row,
    );
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "first failed gate target=host run=3 attempt=2 id=sample reason=\"native_gate_timeout\" exit=unknown elapsedMs=17\n"
    );
    struct Broken(usize);
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }
    let mut broken = Broken(0);
    report_first_failure(&mut broken, "host", GateState::Failed, &[], &row);
    assert_eq!(broken.0, 1);
}

#[cfg(test)]
#[test]
fn diagnostic_whole_target_requires_one_consistent_completed_failure() {
    let command = [
        "cargo",
        "test",
        "--locked",
        "--offline",
        "-p",
        "fixture",
        "--test",
        "suite",
    ]
    .map(str::to_owned);
    let stdout = "\nrunning 2 tests\ntest suite::one ... ok\ntest suite::two ... FAILED\n\nfailures:\n\n---- suite::two stdout ----\nthread 'suite::two' panicked at /PRIVATE_PATH/suite.rs:74:9:\nPRIVATE_BODY\n\nfailures:\n    suite::two\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    let stderr = " Running tests/suite.rs (target/debug/deps/suite)\nPRIVATE_STDERR\n";
    let classify =
        |output: &str| direct_registered_failed_case(&command, Some(101), output, stderr);
    let result = classify(stdout).unwrap();
    assert_eq!(result["name"], "suite::two");
    assert_eq!(
        result["target"],
        json!({"package":"fixture","kind":"test","name":"suite"})
    );
    assert_eq!(result["panicPosition"], json!({"line":74,"column":9}));
    assert!(!result.to_string().contains("PRIVATE_"));

    let (without_terminal, _) = stdout.split_once("test result: ").unwrap();
    assert!(classify(without_terminal).is_none());
    for ambiguous in [
        stdout.replace("test suite::one ... ok", "test suite::two ... ok"),
        stdout.replace("    suite::two\n", "    suite::two\n    suite::two\n"),
        stdout.replace("1 passed;", "0 passed;"),
        stdout.replace("    suite::two\n", "    suite::one\n"),
        stdout.replace("finished in 0.01s\n", "finished in "),
        stdout.trim_end_matches('\n').to_owned(),
        stdout.replace(
            "---- suite::two stdout ----\n",
            "---- suite::two stdout ----\n---- suite::two stdout ----\n",
        ),
        stdout.replace(
            "---- suite::two stdout ----\n",
            "---- suite::two stdout ----\n---- suite::one stdout ----\n",
        ),
        format!("{stdout}{stdout}"),
    ] {
        assert!(classify(&ambiguous).is_none());
    }
    let no_position = stdout.replace(
        "thread 'suite::two' panicked at /PRIVATE_PATH/suite.rs:74:9:\n",
        "",
    );
    let result = classify(&no_position).unwrap();
    assert_eq!(result["name"], "suite::two");
    assert!(result["panicPosition"].is_null());

    let mut run = command.clone();
    run[1] = "run".into();
    assert!(direct_registered_failed_case(&run, Some(101), stdout, stderr).is_none());
}

#[cfg(test)]
#[test]
fn diagnostic_direct_cargo_attributes_only_an_exact_single_completed_test() {
    let command = [
        "cargo",
        "test",
        "-p",
        "fixture",
        "--lib",
        "--",
        "--exact",
        "suite::one",
    ]
    .map(str::to_owned);
    let stdout = "\nrunning 1 test\ntest suite::one ... FAILED\n\nfailures:\n\n---- suite::one stdout ----\nPRIVATE_BODY\n\nfailures:\n    suite::one\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    let stderr = " Running unittests src/lib.rs (target/debug/deps/fixture)\nPRIVATE_STDERR\n";
    let result = direct_registered_failed_case(&command, Some(101), stdout, stderr).unwrap();
    assert_eq!(result["name"], "suite::one");
    assert!(!result.to_string().contains("PRIVATE_"));
    for not_completed in [
        stdout.replace("1 failed;", "2 failed;"),
        stdout.replace("running 1 test", "running 2 tests"),
        format!("{stdout}\ntest result: ok. 1 passed; 0 failed;"),
        stdout.replace("finished in 0.01s", "unfinished"),
    ] {
        assert!(
            direct_registered_failed_case(&command, Some(101), &not_completed, stderr).is_none()
        );
    }
    assert!(direct_registered_failed_case(&command, None, stdout, stderr).is_none());
    let mut altered = command.clone();
    altered[1] = "run".into();
    assert!(direct_registered_failed_case(&altered, Some(101), stdout, stderr).is_none());
    altered = command.clone();
    altered[7] = "suite::other".into();
    assert!(direct_registered_failed_case(&altered, Some(101), stdout, stderr).is_none());
    assert!(direct_registered_failed_case(&command, Some(101), stdout, "").is_none());
    altered = command.clone();
    altered[3] = "fixture*".into();
    assert!(direct_registered_failed_case(&altered, Some(101), stdout, stderr).is_none());
    let multiple = [
        "cargo",
        "test",
        "-p",
        "fixture",
        "--test",
        "a",
        "--test",
        "b",
        "--",
        "--exact",
        "suite::one",
    ]
    .map(str::to_owned);
    assert!(direct_registered_failed_case(&multiple, Some(101), stdout, stderr).is_none());
}
