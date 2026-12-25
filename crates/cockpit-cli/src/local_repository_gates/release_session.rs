use super::*;
use crate::release_native_applicability::{ReleaseHost, plan};
use anyhow::ensure;
use cockpit_protocol::{ReleaseMode, ReleasePlanEnvelope};

const PLAN: &str = "target/release-input-preflight.json";
const ROUTE: &str = "target/release-quality-route.json";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const REPORT: &str = "target/release-native-gates.json";

mod admission;
use admission::CONTRACT_REPORT;
pub(crate) use admission::validate_admission;

#[derive(clap::Parser)]
#[command(name = "ai-cockpit __repository-gate-execute --release-session")]
struct SessionOptions {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long, default_value = "900", value_parser = crate::native_gate_execution::parse_local_gate_timeout)]
    timeout_seconds: Duration,
}

pub(crate) fn run(arguments: impl IntoIterator<Item = std::ffi::OsString>) -> i32 {
    use clap::Parser;
    let options = SessionOptions::try_parse_from(
        std::iter::once(std::ffi::OsString::from("release-session")).chain(arguments),
    );
    let result = match options {
        Ok(options) => execute_release(options),
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("release native execution: {error:#}");
            1
        }
    }
}

#[derive(clap::Parser)]
#[command(name = "ai-cockpit __repository-gate-execute --release-join")]
struct JoinOptions {
    #[arg(long)]
    repo: PathBuf,
}

pub(crate) fn run_join(arguments: impl IntoIterator<Item = std::ffi::OsString>) -> i32 {
    use clap::Parser;
    let result = JoinOptions::try_parse_from(
        std::iter::once(std::ffi::OsString::from("release-join")).chain(arguments),
    )
    .map_err(anyhow::Error::from)
    .and_then(join_native);
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("independent release join: {error:#}");
            1
        }
    }
}

fn join_native(options: JoinOptions) -> Result<()> {
    let workflow = std::env::current_dir()?.canonicalize()?;
    let repo = options.repo.canonicalize()?;
    ensure!(
        repo == workflow.join("release-source"),
        "release join must use the selected synchronized source checkout"
    );
    let parent_plan = resolve_repo_file(&workflow, Path::new(PLAN), "same-run preflight plan")?;
    let envelope: ReleasePlanEnvelope = read_json_regular(&parent_plan, "same-run preflight plan")?;
    envelope.verify()?;
    let source_plan = resolve_target_output(&repo, Path::new(PLAN))?;
    ensure!(
        !source_plan.exists(),
        "independent release join plan must be fresh"
    );
    write_json_atomically(&source_plan, &serde_json::to_value(&envelope)?)?;
    let manifest = resolve_repo_file(&repo, Path::new(MANIFEST), "release manifest")?;
    let route_path = resolve_repo_file(&repo, Path::new(ROUTE), "release route")?;
    let route: GatePlan = read_json_regular(&route_path, "release route")?;
    if envelope.plan.request.mode == ReleaseMode::NormalRelease {
        let original = resolve_repo_file(
            &workflow,
            Path::new(CONTRACT_REPORT),
            "same-run Contract report",
        )?;
        let target = resolve_target_output(&repo, Path::new(CONTRACT_REPORT))?;
        ensure!(
            !target.exists(),
            "release join Contract report must be fresh"
        );
        write_output_atomically(&target, &fs::read(&original)?)?;
    }
    let (bound, host, identity) = validate_admission(&repo, &manifest, &route)?;
    ensure!(
        bound == envelope && host == ReleaseHost::LinuxX64,
        "release join must run on the bound Linux verifier"
    );
    let evidence = repo.join("target/release-native-evidence");
    let joined = crate::release_native_join::join(&repo, &route, &evidence, &identity)?;
    let linux = evidence.join(ReleaseHost::LinuxX64.as_target());
    let raw = resolve_repo_file(
        &repo,
        &linux.join("release-native-gates.json"),
        "verified Linux native ledger",
    )?;
    let raw: Value = read_json_regular(&raw, "verified Linux native ledger")?;
    let mut route_binding = base_route_binding(&route);
    if let Some(digest) = identity["contractGateReportDigest"].as_str() {
        route_binding["contractGateReportDigest"] = json!(digest);
        route_binding["contractGateState"] = json!("passed");
    }
    let legacy = json!({
        "schemaVersion":2, "state":"passed","route":route_binding,
        "gates":raw["gates"],"releaseNativeJoin":joined,
        "launchedGateIds":raw["gates"].as_array().context("missing Linux gates")?.iter()
            .filter(|gate| gate["state"] != "not_applicable").map(|gate| gate["id"].clone()).collect::<Vec<_>>(),
        "reusedGateIds":[],
    });
    for name in [
        "workspace-package-coverage.json",
        "governance-integrity-report.json",
    ] {
        let source = resolve_repo_file(&repo, &linux.join(name), "verified Linux evidence")?;
        let destination = resolve_target_output(&repo, &Path::new("target").join(name))?;
        let bytes = fs::read(&source)?;
        write_output_atomically(&destination, &bytes)?;
    }
    let report = resolve_target_output(&repo, Path::new("target/repository-gates.json"))?;
    let join_report = resolve_target_output(&repo, Path::new("target/release-native-join.json"))?;
    ensure!(
        !report.exists() && !join_report.exists(),
        "independent release join output already exists"
    );
    write_json_atomically(&join_report, &joined)?;
    write_json_atomically(&report, &legacy)?;
    Ok(())
}

fn ready_dependency(
    gate: &GateDefinition,
    dependency: &str,
    previous: &BTreeMap<String, Value>,
) -> bool {
    previous.get(dependency).is_some_and(|result| {
        result["state"] == "passed"
            || (gate.id == "ci_workspace_coverage_native_regression"
                && dependency == "ci_workspace_coverage_regression"
                && result["state"] == "host_witness_required")
            || (gate.id == "docs_acceptance"
                && dependency == "docs_closed_work_item_promotion"
                && result["state"] == "not_applicable"
                && result["notApplicableReason"] == "unattached_source_no_terminal_records")
    })
}

fn native_workspace_budget(host: ReleaseHost) -> Duration {
    let budget = &cockpit_verification::workflow_structure::workflow_profile::PROFILE.budgets;
    Duration::from_secs(if host == ReleaseHost::MacX64 {
        budget.workspace_intel_owner_seconds
    } else {
        budget.workspace_default_owner_seconds
    })
}

fn run_workspace(
    prepared: &Prepared,
    gate: &GateDefinition,
    host: ReleaseHost,
    result: &mut Value,
) -> Result<()> {
    ensure!(
        gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND,
        "independent release workspace command changed"
    );
    let coverage = prepared
        .repository
        .join("target/workspace-package-coverage.json");
    ensure!(
        !coverage.exists(),
        "release workspace receipt must be fresh"
    );
    let mut command = Command::new(&prepared.binary);
    command
        .current_dir(&prepared.repository)
        .arg("__workspace-package-tests")
        .arg("--repo")
        .arg(&prepared.repository)
        .arg("--report")
        .arg(&coverage)
        .env("AI_COCKPIT_ISOLATION_BIN", &prepared.binary)
        .env(
            "AI_COCKPIT_GATE_ID",
            crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID,
        )
        .env("AI_COCKPIT_GATE_STAGE", "release")
        .env(crate::process_observer_test_runner::LOCK_TIMING_ENV, "1");
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(not(windows))]
    let mut child = command.spawn().context("launch release workspace owner")?;
    #[cfg(windows)]
    let (mut child, _job) = cockpit_verification::spawn_owned_windows_command(&mut command)
        .context("launch owned Windows release workspace")?;
    let budget = native_workspace_budget(host);
    eprintln!(
        "release-workspace owner target={} timeoutSeconds={}",
        host.as_target(),
        budget.as_secs()
    );
    let deadline = Instant::now() + budget;
    loop {
        if let Some(status) = child.try_wait()? {
            let code = status.code().unwrap_or(1);
            result["exitCode"] = json!(code);
            if code != 0 {
                result["state"] = json!("failed");
                return Ok(());
            }
            let digest = crate::workspace_package_runner::verify_release_complete_workspace(
                &prepared.repository,
                &coverage,
            )?;
            result["state"] = json!("passed");
            result["workspaceCoverageDigest"] = json!(digest);
            result["coverageClaimed"] = json!(true);
            return Ok(());
        }
        if INTERRUPTED.load(Ordering::SeqCst) || Instant::now() >= deadline {
            #[cfg(unix)]
            let graceful = wait_for_gate_cancellation(&mut child);
            #[cfg(not(unix))]
            let graceful: Option<std::process::ExitStatus> = None;
            if graceful.is_none() {
                terminate_process_group(&mut child);
                let _ = poll_gate_reap(Duration::from_secs(2), || child.try_wait());
            }
            result["state"] = json!("failed");
            result["exitCode"] = json!(124);
            result["cleanupUncertain"] = json!(graceful.is_none());
            result["timedOut"] = json!(Instant::now() >= deadline);
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn observed_tests(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("test ")?.strip_suffix(" ... ok"))
        .map(str::to_owned)
        .collect()
}

fn observe_cargo_execution(command: &[String], stdout: &str, result: &mut Value) -> Result<()> {
    let names = observed_tests(stdout);
    let count = stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix("test result: ok. ")?
                .split_once(" passed; ")?
                .0
                .parse::<u64>()
                .ok()
        })
        .sum::<u64>();
    result["observedPassingTests"] = json!(names);
    result["observedPassingTestCount"] = json!(count);
    result["stdoutDigest"] = json!(format!("sha256:{:x}", Sha256::digest(stdout.as_bytes())));
    if command.first().is_none_or(|arg| arg != "cargo")
        || command.get(1).is_none_or(|arg| arg != "test")
    {
        return Ok(());
    }
    let harness = command
        .iter()
        .position(|arg| arg == "--")
        .map_or(&[][..], |index| &command[index + 1..]);
    if command
        .windows(2)
        .any(|args| args == ["--test", "governance_integrity_fixture_tool"])
    {
        let [mode] = harness else {
            bail!("native release fixture mode is not unique")
        };
        let marker = format!("native governance fixture executed: {mode}");
        ensure!(
            stdout.lines().filter(|line| *line == marker).count() == 1,
            "native release fixture completion not confirmed"
        );
        result["nativeFixtureMode"] = json!(mode);
        return Ok(());
    }
    ensure!(
        count > 0,
        "native release Cargo gate reported no passed tests"
    );
    let exact = harness.iter().any(|arg| arg == "--exact");
    for selector in harness.iter().filter(|arg| !arg.starts_with('-')) {
        ensure!(
            names.iter().any(|name| if exact {
                name == selector
            } else {
                name.contains(selector)
            }),
            "native release Cargo selector had no observed pass: {selector}"
        );
    }
    Ok(())
}

fn release_native_stop_state(current: &str, result: &Value) -> Option<&'static str> {
    if current == "interrupted" {
        Some("interrupted")
    } else if matches!(
        result["state"].as_str(),
        Some("passed" | "not_applicable" | "host_witness_required")
    ) {
        None
    } else {
        Some("failed")
    }
}

fn execute_release(options: SessionOptions) -> Result<i32> {
    install_interrupt_handler()?;
    INTERRUPTED.store(false, Ordering::SeqCst);
    let repository = options.repo.canonicalize()?;
    let manifest_path = resolve_repo_file(&repository, Path::new(MANIFEST), "release manifest")?;
    let manifest_bytes = fs::read(&manifest_path)?;
    let manifest = cockpit_verification::gate_plan::load_manifest(&manifest_bytes)?;
    let route_path = resolve_repo_file(&repository, Path::new(ROUTE), "release route")?;
    let route: GatePlan = read_json_regular(&route_path, "release route")?;
    let (envelope, host, mut identity) = validate_admission(&repository, &manifest_path, &route)?;
    let execution_order = route.execution_order.clone();
    let report_path = resolve_target_output(&repository, Path::new(REPORT))?;
    ensure!(!report_path.exists(), "release native report must be fresh");
    let artifact_root = report_path
        .parent()
        .context("release report parent missing")?
        .to_path_buf();
    let binary = std::env::current_exe()?.canonicalize()?;
    let executable_digest = file_digest(&binary)?;
    let run_directory = create_run_directory(&repository)?;
    let mut route_binding = base_route_binding(&route);
    if let Some(digest) = identity["contractGateReportDigest"].as_str() {
        route_binding["contractGateReportDigest"] = json!(digest);
        route_binding["contractGateState"] = json!("passed");
    }
    let common_identity = identity.clone();
    identity["target"] = json!(host.as_target());
    identity["executorDigest"] = json!(executable_digest);
    let prepared = Prepared {
        repository,
        manifest_path,
        manifest_bytes,
        manifest,
        route_path,
        route,
        development: None,
        route_binding,
        execution_order,
        report_path,
        artifact_root,
        binary,
        execution: Execution::Local {
            run_directory,
            timeout: options.timeout_seconds,
        },
        #[cfg(target_os = "linux")]
        initial_hosted_impact: None,
    };
    let registry: BTreeMap<_, _> = prepared
        .manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect();
    let mut dispositions = BTreeMap::new();
    for id in &prepared.execution_order {
        let gate = registry
            .get(id.as_str())
            .context("release gate missing from registry")?;
        dispositions.insert(id.clone(), plan(host, gate).map_err(anyhow::Error::msg)?);
    }
    let mut results = Vec::<Value>::new();
    let mut previous = BTreeMap::<String, Value>::new();
    let mut state = "running";
    let checkpoint = |results: &[Value], state: &str| {
        write_json_atomically(
            &prepared.report_path,
            &json!({
                "schemaVersion":1,"kind":"independent_release_native_gates",
                "identity":identity,"executionOrder":prepared.execution_order,
                "state":state,"gates":results,
            }),
        )
    };
    checkpoint(&results, state)?;
    for id in &prepared.execution_order {
        if prepared.take_interruption() {
            state = "interrupted";
            break;
        }
        let started = Instant::now();
        let gate = registry[id.as_str()];
        let disposition = &dispositions[id];
        let mut result = gate_result(gate);
        result["applicability"] = serde_json::to_value(disposition)?;
        result["coverageClaimed"] = json!(false);
        let blocked: Vec<_> = gate
            .depends_on
            .iter()
            .filter(|dependency| !ready_dependency(gate, dependency, &previous))
            .collect();
        eprintln!(
            "release-native IN target={} gate={} command={:?}",
            host.as_target(),
            id,
            disposition.actual_command
        );
        if !blocked.is_empty() {
            result["state"] = json!("blocked");
            result["blockedBy"] = json!(blocked);
        } else if disposition.actual_command.is_none() {
            result["state"] = json!("host_witness_required");
        } else if envelope.plan.request.mode == ReleaseMode::SourceOnlyRelease
            && is_post_merge_documentation_gate(id)
            && source_only_terminal_records_unavailable(&prepared.repository)
        {
            result["state"] = json!("not_applicable");
            result["notApplicableReason"] = json!("unattached_source_no_terminal_records");
        } else if id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID {
            if let Err(error) = run_workspace(&prepared, gate, host, &mut result) {
                result["state"] = json!("failed");
                result["error"] = json!(format!("{error:#}"));
            }
            if result["cleanupUncertain"] == true || result["timedOut"] == true {
                state = "interrupted";
            }
        } else {
            let execution = execute_gate_node(&prepared, gate, None);
            match execution {
                Ok(execution) => {
                    let mut actual_gate = gate.clone();
                    actual_gate.command = disposition
                        .actual_command
                        .clone()
                        .context("release command disappeared")?;
                    let observed = observe_cargo_execution(
                        &actual_gate.command,
                        &execution.stdout,
                        &mut result,
                    );
                    let stopped = execution.interrupted || execution.cleanup_uncertain;
                    apply_execution_result(
                        &prepared,
                        &actual_gate,
                        &mut result,
                        execution,
                        None,
                        &mut None,
                    )?;
                    if result["state"] == "passed" {
                        if let Err(error) = observed {
                            result["state"] = json!("failed");
                            result["exitCode"] = json!(1);
                            result["error"] = json!(format!("{error:#}"));
                        } else {
                            result["coverageClaimed"] = json!(true);
                        }
                    }
                    if stopped {
                        state = "interrupted";
                    }
                }
                Err(error) => {
                    result["state"] = json!("failed");
                    result["error"] = json!(format!("{error:#}"));
                }
            }
        }
        result["elapsedMs"] = json!(started.elapsed().as_millis());
        eprintln!(
            "release-native OUT target={} gate={} state={} elapsedMs={}",
            host.as_target(),
            id,
            result["state"],
            result["elapsedMs"]
        );
        crate::repository_gate_report::write_gate_receipt(
            &prepared.artifact_root,
            id,
            &result,
            &prepared.route_binding,
        )?;
        previous.insert(id.clone(), result.clone());
        let stop = release_native_stop_state(state, &result);
        results.push(result);
        if let Some(terminal) = stop {
            state = terminal;
        }
        checkpoint(&results, state)?;
        if stop.is_some() {
            break;
        }
    }
    if state != "interrupted" {
        let complete = results.len() == prepared.execution_order.len()
            && results.iter().all(|result| {
                matches!(
                    result["state"].as_str(),
                    Some("passed" | "not_applicable" | "host_witness_required")
                )
            });
        let (final_plan, final_host, final_identity) = validate_admission(
            &prepared.repository,
            &prepared.manifest_path,
            &prepared.route,
        )?;
        ensure!(
            final_plan == envelope && final_host == host && final_identity == common_identity,
            "release binding changed during execution"
        );
        ensure!(
            file_digest(&prepared.binary)? == executable_digest,
            "release executor changed during execution"
        );
        state = if complete { "host_complete" } else { "failed" };
    }
    checkpoint(&results, state)?;
    Ok(if state == "host_complete" { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_native_stops_after_first_failed_gate_without_masking_cleanup_uncertainty() {
        for result in ["failed", "blocked", "not_started", "unknown"] {
            assert_eq!(
                release_native_stop_state("running", &json!({"state":result})),
                Some("failed")
            );
        }
        for result in ["passed", "not_applicable", "host_witness_required"] {
            assert_eq!(
                release_native_stop_state("running", &json!({"state":result})),
                None
            );
            assert_eq!(
                release_native_stop_state("interrupted", &json!({"state":result})),
                Some("interrupted")
            );
        }
        assert_eq!(
            release_native_stop_state("interrupted", &json!({"state":"failed"})),
            Some("interrupted")
        );
    }

    #[test]
    fn intel_release_workspace_has_only_scoped_aggregate_headroom() {
        for host in ReleaseHost::ALL {
            let expected = if host == ReleaseHost::MacX64 {
                150
            } else {
                120
            };
            assert_eq!(
                native_workspace_budget(host),
                Duration::from_secs(expected * 60)
            );
        }
    }

    #[test]
    fn release_cargo_broad_filters_require_each_observed_selector() {
        let command =
            ["cargo", "test", "--", "first", "second", "--test-threads=1"].map(str::to_owned);
        let mut report = json!({});
        let one = "test first_case ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
        assert!(observe_cargo_execution(&command, one, &mut report).is_err());
        let two = "test first_case ... ok\ntest second_case ... ok\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
        observe_cargo_execution(&command, two, &mut report).unwrap();
        assert_eq!(report["observedPassingTestCount"], 2);
    }

    #[test]
    fn release_native_dependency_does_not_admit_missing_or_unexecuted_prerequisite() {
        let mut gate: GateDefinition = serde_json::from_value(json!({"id":"dependent","category":"native","command":["cargo","test"],"dependsOn":["prerequisite"]})).unwrap();
        let mut prior = BTreeMap::new();
        assert!(!ready_dependency(&gate, "prerequisite", &prior));
        for state in [
            "host_witness_required",
            "failed",
            "blocked",
            "not_applicable",
        ] {
            prior.insert("prerequisite".into(), json!({"state":state}));
            assert!(!ready_dependency(&gate, "prerequisite", &prior));
        }
        prior.insert("prerequisite".into(), json!({"state":"passed"}));
        assert!(ready_dependency(&gate, "prerequisite", &prior));
        gate.id = "docs_acceptance".into();
        prior.insert("docs_closed_work_item_promotion".into(),json!({"state":"not_applicable","notApplicableReason":"unattached_source_no_terminal_records"}));
        assert!(ready_dependency(
            &gate,
            "docs_closed_work_item_promotion",
            &prior
        ));
    }
}
