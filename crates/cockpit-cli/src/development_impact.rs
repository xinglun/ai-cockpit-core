use anyhow::{Context, Result, bail};
use clap::Parser;
use cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES;
use serde_json::{Value, json};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf, absolute};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::local_repository_gates::gate_stop_rule::{
    cleanup_code_scan, cleanup_summary_unconfirmed, development_gate_stop_unconfirmed,
};
use crate::local_repository_gates::impact_handoff_rule::exact_native_eq;

use crate::workspace_package_runner::development_json::{compact_bytes, report_bytes};
use crate::workspace_package_runner::{DEVELOPMENT_PACKAGE_PLAN, development_subset_command};

#[derive(Parser)]
#[command(name = "ai-cockpit __development-impact", args_override_self = true)]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    base: String,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    binary: PathBuf,
    #[arg(long)]
    expected_head: Option<String>,
    #[arg(long, default_value = "300", value_parser = crate::native_gate_execution::parse_local_gate_timeout, help = "Shared planning and per-gate timeout in seconds, up to 900")]
    gate_timeout_seconds: Duration,
    #[arg(long)]
    output_dir: PathBuf,
    #[arg(long)]
    result: PathBuf,
}

struct Route {
    repository: PathBuf,
    binary: PathBuf,
    outputs: PathBuf,
    route: PathBuf,
    impact: PathBuf,
    gates: PathBuf,
    expected_head: Option<String>,
    timeout: Duration,
    planning_deadline: Instant,
}

fn normalized_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str() {
        let ordinary = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            Some(PathBuf::from(format!(r"\\{rest}")))
        } else if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            Some(PathBuf::from(rest))
        } else {
            None
        };
        if let Some(ordinary) = ordinary
            && ordinary.canonicalize().ok().as_ref() == Some(&path)
        {
            return ordinary;
        }
    }
    path
}

fn resolve(path: &Path) -> Result<PathBuf> {
    resolve_links(path, 0)
}

fn resolve_links(path: &Path, depth: usize) -> Result<PathBuf> {
    if depth == 40 {
        bail!("too many development output path links");
    }
    let mut resolved = PathBuf::new();
    for component in absolute(path)?.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(_) => {
                resolved.push(component.as_os_str());
                match fs::canonicalize(&resolved) {
                    Ok(canonical) => resolved = normalized_path(canonical),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if let Ok(link) = fs::read_link(&resolved) {
                            let target = if link.is_absolute() {
                                link
                            } else {
                                resolved.with_file_name(link)
                            };
                            resolved = resolve_links(&target, depth + 1)?;
                        }
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            _ => resolved.push(component.as_os_str()),
        }
    }
    Ok(resolved)
}

#[derive(Debug, thiserror::Error)]
#[error(
    "{phase}: {reason}; preserve existing receipts and check the original attempt before retrying"
)]
struct ObservationPending {
    phase: &'static str,
    reason: &'static str,
}

fn pending(phase: &'static str, reason: &'static str) -> anyhow::Error {
    ObservationPending { phase, reason }.into()
}

fn invoke_planner(
    mut command: Command,
    location: &Path,
    input: Option<&[u8]>,
    deadline: Instant,
) -> Result<Output> {
    use cockpit_agent::{BoundedProbeFailureKind, DirectProbeChild};
    use std::io::Seek;

    command.current_dir(location);
    let descriptor = input
        .map(|bytes| -> Result<_> {
            let mut file = tempfile::tempfile().context("create private planning input")?;
            file.write_all(bytes)
                .context("write private planning input")?;
            file.rewind().context("rewind private planning input")?;
            Ok(file)
        })
        .transpose()?;
    let maximum = MAX_TASK_OUTPUT_CAPTURE_BYTES as usize;
    let planner_started = Instant::now();
    let response = if let Some(file) = descriptor {
        cockpit_agent::run_bounded_prepared_input_until(command, file, deadline, maximum, maximum)
    } else {
        cockpit_agent::run_bounded_probe_until(command, deadline, maximum, maximum)
    };
    match response {
        Ok(output) => Ok(output),
        Err(error) if error.direct_child == DirectProbeChild::NotSpawned => {
            let _ = writeln!(
                std::io::stderr(),
                "development-planner IN spawn\ndevelopment-planner OUT spawn elapsed_ms={} error={error}",
                planner_started.elapsed().as_millis()
            );
            Err(error).context("development planning did not start")
        }
        Err(error) => {
            let reason = match error.kind {
                BoundedProbeFailureKind::Deadline => {
                    "planning deadline expired; descendant shutdown is unconfirmed"
                }
                BoundedProbeFailureKind::OutputLimit => {
                    "planning output exceeded its bound; descendant shutdown is unconfirmed"
                }
                BoundedProbeFailureKind::Io => {
                    "planning observation failed; descendant shutdown is unconfirmed"
                }
            };
            Err(pending("planning", reason))
        }
    }
}

fn invoke_gates(command: &mut Command, repository: &Path) -> Result<(Output, bool)> {
    use std::io::{ErrorKind, Read, Seek};
    #[cfg(unix)]
    let interruption = cockpit_verification::composition::OwnerInterruptionGuard::install()?;
    #[cfg(windows)]
    crate::local_repository_gates::install_interrupt_handler()?;
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command
        .current_dir(repository)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let mut cancellation_deadline = None;
    let status = loop {
        #[cfg(unix)]
        let cancelled = interruption.signal().is_some();
        #[cfg(windows)]
        let cancelled = crate::local_repository_gates::interruption_requested();
        if cancelled && cancellation_deadline.is_none() {
            cancellation_deadline = Some(Instant::now() + Duration::from_secs(5));
            #[cfg(unix)]
            {
                use rustix::process::{Pid, Signal, kill_process};
                let pid = i32::try_from(child.id())
                    .ok()
                    .and_then(Pid::from_raw)
                    .ok_or_else(|| pending("gates", "cannot resolve cancellation target"))?;
                match kill_process(pid, Signal::TERM) {
                    Ok(()) | Err(rustix::io::Errno::SRCH) => {}
                    Err(_) => return Err(pending("gates", "cannot relay cancellation")),
                }
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(pending("gates", "cannot poll original gate owner")),
        }
        if cancellation_deadline.is_some_and(|cutoff| Instant::now() >= cutoff) {
            return Err(pending("gates", "gate owner shutdown is unconfirmed"));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let read = |mut file: fs::File| -> Result<Vec<u8>> {
        file.rewind()?;
        let mut bytes = Vec::new();
        file.take(MAX_TASK_OUTPUT_CAPTURE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            (bytes.len() as u64) <= MAX_TASK_OUTPUT_CAPTURE_BYTES,
            "development gate output exceeds capture budget"
        );
        Ok(bytes)
    };
    let output = read(stdout).and_then(|stdout| {
        read(stderr).map(|stderr| Output {
            status,
            stdout,
            stderr,
        })
    });
    let cancelled = cancellation_deadline.is_some();
    let output = if cancelled {
        output.map_err(|_| {
            pending(
                "gates",
                "terminal interruption output could not be confirmed",
            )
        })?
    } else {
        output?
    };
    Ok((output, cancelled))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn succeeded(output: Output, label: &str) -> Result<Output> {
    if !output.status.success() {
        let detail = if output.stderr.is_empty() {
            &output.stdout
        } else {
            &output.stderr
        };
        let detail = String::from_utf8_lossy(detail);
        let detail = detail.trim();
        let start = detail
            .char_indices()
            .rev()
            .nth(1999)
            .map_or(0, |(index, _)| index);
        bail!("{label} failed: {}", &detail[start..]);
    }
    Ok(output)
}

fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn project_gate_summary(result: &mut Value, summary: &Value) {
    if let Some(state) = summary.get("gateReportState").and_then(Value::as_str)
        && matches!(
            state,
            "failed" | "interrupted" | "partial" | "passed" | "not_applicable"
        )
    {
        result["gateReportState"] = json!(state);
    }
    if let Some(selected) = summary.get("selectedGateIds").and_then(Value::as_array)
        && selected.iter().all(Value::is_string)
    {
        result["selectedGateIds"] = Value::Array(selected.clone());
    }
    if let Some(launched) = summary.get("launchedGateIds").and_then(Value::as_array)
        && launched.iter().all(Value::is_string)
    {
        result["launchedGateIds"] = Value::Array(launched.clone());
    }
    if let Some(omitted) = summary.get("omittedGates").and_then(Value::as_array)
        && omitted.iter().all(|entry| {
            entry["gateId"].is_string()
                && matches!(
                    entry["reason"].as_str(),
                    Some("verified_no_change" | "outside_confirmed_candidate_impact")
                )
        })
    {
        result["omittedGates"] = Value::Array(omitted.clone());
    }
    if let Some(reason) = summary.get("impactSelectionReason").and_then(Value::as_str) {
        result["impactSelectionReason"] = json!(reason);
    }
    if let Some(pending) = summary
        .get("nativePlatformPendingGateIds")
        .and_then(Value::as_array)
        && !pending.is_empty()
        && pending.iter().all(Value::is_string)
        && summary["coverageClaimed"] == false
    {
        result["nativePlatformPendingGateIds"] = Value::Array(pending.clone());
        result["coverageClaimed"] = Value::Bool(false);
    }
    if let Some(roots) = summary.get("failureRoots").and_then(Value::as_array) {
        result["failureRoots"] = Value::Array(roots.clone());
    }
}

fn cleanup_summary_evidence(summary: &Value) -> (Option<&Value>, (bool, bool)) {
    let scan = summary["failureRoots"]
        .as_array()
        .into_iter()
        .flatten()
        .fold((false, false), |prior, root| {
            cleanup_code_scan!(
                exact_native_eq,
                prior,
                root["code"].as_str(),
                "gate_cleanup_unconfirmed",
                "report_publication_unconfirmed",
                "gate_interrupted"
            )
        });
    (summary.get("reportPublication"), scan)
}

fn native_cleanup_unconfirmed(summary: &Value) -> bool {
    let (publication, scan) = cleanup_summary_evidence(summary);
    cleanup_summary_unconfirmed!(publication, scan)
}

fn required<'a>(value: &'a Value, field: &str) -> Result<&'a Value> {
    value.get(field).with_context(|| format!("'{field}'"))
}

impl Route {
    fn invoke(&self, command: Command, input: Option<&[u8]>) -> Result<Output> {
        invoke_planner(command, &self.repository, input, self.planning_deadline)
    }

    fn git(&self, args: &[&str]) -> Result<Output> {
        let mut command = Command::new("git");
        command.args(args);
        self.invoke(command, None)
    }

    fn plan(&self, base: &str, manifest: &Path, package: bool) -> Result<()> {
        let runtime_args = |name| {
            let mut command = Command::new(&self.binary);
            command
                .arg(name)
                .arg("--repo")
                .arg(&self.repository)
                .arg("--manifest")
                .arg(manifest);
            command
        };
        let mut route = runtime_args("gate-plan");
        route
            .args(["--base", base, "--stage", "pre_ci", "--receipt"])
            .arg(&self.route);
        succeeded(
            self.invoke(route, None)?,
            if package { "package route" } else { "route" },
        )?;
        let mut impact = runtime_args("impact-plan");
        impact
            .arg("--route-receipt")
            .arg(&self.route)
            .arg("--receipt")
            .arg(&self.impact);
        succeeded(
            self.invoke(impact, None)?,
            if package { "package impact" } else { "impact" },
        )?;
        Ok(())
    }

    fn select_package(&self, impact: &Value, result: &mut Value) -> Result<Option<Value>> {
        let mut planner = Command::new(&self.binary);
        planner.args(["__workspace-package-selection", "--development-plan"]);
        let output = succeeded(
            self.invoke(planner, Some(&serde_json::to_vec(impact)?))?,
            "package planning",
        )?;
        let choice: Value = serde_json::from_slice(&output.stdout)?;
        match required(&choice, "choice")?.as_str() {
            Some("fallback") => {
                result["packageImpactFallback"] = required(&choice, "diagnostic")?.clone();
                Ok(None)
            }
            Some("subset") => Ok(Some(required(&choice, "plan")?.clone())),
            Some("full") => Ok(None),
            _ => bail!("unknown development package selection"),
        }
    }

    fn package_route(&self, base: &str, manifest: &Path, result: &mut Value) -> Result<PathBuf> {
        let impact = read_json(&self.impact)?;
        if impact["selectedGateIds"]
            .as_array()
            .is_some_and(Vec::is_empty)
        {
            return Ok(manifest.into());
        }
        let route = read_json(&self.route)?;
        let mut source = read_json(manifest)?;
        let route_ids = required(&route, "requiredGateIds")?
            .as_array()
            .context("invalid route gate list")?;
        if !route_ids
            .iter()
            .any(|gate| gate == "workspace_package_tests")
        {
            return Ok(manifest.into());
        }

        let mut subset = if required(&impact, "mode")? == "incremental" {
            self.select_package(&impact, result)?
        } else {
            None
        };
        let plan_path = self.outputs.join(DEVELOPMENT_PACKAGE_PLAN);
        let binary = self.binary.canonicalize()?;
        let repository = self.repository.canonicalize()?;
        let outputs = self.outputs.canonicalize()?;
        let command = if subset.is_some() {
            development_subset_command(&binary.to_string_lossy(), &repository, &outputs)
        } else {
            crate::workspace_package_runner::full_development_package_command(
                &binary.to_string_lossy(),
                &repository,
            )
        };
        let gates = source
            .get_mut("gates")
            .and_then(Value::as_array_mut)
            .context("'gates'")?;
        let target = gates
            .iter_mut()
            .find(|gate| gate["id"] == "workspace_package_tests")
            .context("selected workspace package gate is absent from the manifest")?;
        target["command"] = json!(command);

        let rewritten = self.outputs.join("package-manifest.json");
        fs::write(&rewritten, compact_bytes(&source)?)?;
        self.plan(base, &rewritten, true)?;
        if let Some(plan) = subset.as_mut() {
            plan["impactReceiptDigest"] =
                required(&read_json(&self.impact)?, "receiptDigest")?.clone();
            fs::write(&plan_path, compact_bytes(plan)?)?;
            result["packagePlan"] = json!(plan_path);
            result["packagePlanSummary"] = package_plan_summary(plan);
        }
        Ok(rewritten)
    }

    fn execute(&self, head: &str, base: &str, manifest: &Path, result: &mut Value) -> Result<()> {
        if self
            .expected_head
            .as_deref()
            .is_some_and(|expected| !expected.is_empty() && expected != head)
        {
            bail!("development checkout does not match the requested hosted revision");
        }
        let worktree = self.git(&["status", "--porcelain", "--untracked-files=normal"])?;
        if !worktree.status.success() || !stdout(&worktree).is_empty() {
            bail!(
                "development impact requires a clean committed worktree; uncommitted paths cannot be omitted safely"
            );
        }
        let base = self.git(&["rev-parse", "--verify", &format!("{base}^{{commit}}")])?;
        if !base.status.success() {
            bail!("base revision is unavailable; fetch the base before retrying");
        }
        let base = stdout(&base);
        result["baseRevision"] = json!(base);
        if !self
            .git(&["merge-base", "--is-ancestor", &base, head])?
            .status
            .success()
        {
            bail!(
                "base revision is not an ancestor of HEAD; synchronize the branch before impact planning"
            );
        }
        self.plan(&base, manifest, false)?;
        let manifest = self.package_route(&base, manifest, result)?;

        let gate_summary = self.outputs.join("native-gate-summary.json");
        let mut gates = Command::new(&self.binary);
        gates
            .arg("local-gates")
            .arg("--stage")
            .arg("pre_ci")
            .arg("--result")
            .arg(gate_summary.strip_prefix(&self.repository)?)
            .arg("--timeout-seconds")
            .arg(crate::native_gate_execution::format_local_gate_timeout(
                self.timeout,
            ));
        if let Some(head) = self.expected_head.as_ref().filter(|head| !head.is_empty()) {
            gates.arg("--expected-head").arg(head);
        }
        gates
            .arg("--repo")
            .arg(&self.repository)
            .arg("--manifest")
            .arg(manifest)
            .arg("--route-receipt")
            .arg(&self.route)
            .arg("--impact-receipt")
            .arg(&self.impact)
            .arg("--report")
            .arg(self.gates.strip_prefix(&self.repository)?);
        let (mut output, cancelled) = invoke_gates(&mut gates, &self.repository)?;
        let mut current_summary = None;
        if let Ok(summary) = read_json(&gate_summary) {
            let summary_line = format!("{}\n", serde_json::to_string(&summary)?);
            if let Some(log) = output.stdout.strip_suffix(summary_line.as_bytes()) {
                if summary["headRevision"] == head && summary["baseRevision"] == base {
                    project_gate_summary(result, &summary);
                    for field in ["routeReceiptDigest", "impactReceiptDigest", "impactMode"] {
                        if let Some(value) = summary[field].as_str() {
                            result[field] = json!(value);
                        }
                    }
                } else if !output.status.success()
                    && summary["headRevision"] == head
                    && summary.get("baseRevision").is_none()
                {
                    project_gate_summary(result, &summary);
                }
                current_summary = Some(summary.clone());
                if !output.status.success() && output.stderr.is_empty() {
                    output.stdout = if log.is_empty() {
                        summary["diagnostic"]
                            .as_str()
                            .unwrap_or_default()
                            .as_bytes()
                            .to_vec()
                    } else {
                        log.to_vec()
                    };
                }
            }
        }
        if current_summary
            .as_ref()
            .is_some_and(native_cleanup_unconfirmed)
        {
            return Err(pending(
                "gates",
                "native gate cleanup or report publication is unconfirmed",
            ));
        }
        if cancelled
            && development_gate_stop_unconfirmed!(
                exact_native_eq,
                output.status.code(),
                result["gateReportState"].as_str(),
                "interrupted",
                current_summary.as_ref().map(cleanup_summary_evidence)
            )
        {
            return Err(pending(
                "gates",
                "no matching terminal interruption receipt with confirmed cleanup",
            ));
        }
        succeeded(output, "gates")?;
        let summary = current_summary.context("current development gate summary is unavailable or no longer matches the executing batch; plan a new impact route before rerunning")?;
        anyhow::ensure!(
            summary["headRevision"] == head && summary["baseRevision"] == base,
            "completed development gate summary belongs to a different batch; plan a new impact route before rerunning"
        );
        for field in ["routeReceiptDigest", "impactReceiptDigest", "impactMode"] {
            let value = required(&summary, field)?;
            anyhow::ensure!(
                value.is_string(),
                "invalid development gate summary field: {field}"
            );
            result[field] = value.clone();
        }
        if summary["gateReportState"] == "not_applicable"
            && summary["noTestsNeeded"] == true
            && summary["launchedGateIds"] == json!([])
            && summary["coverageClaimed"] == false
        {
            result["noTestsNeeded"] = json!(true);
            result["coverageClaimed"] = json!(false);
            return Ok(());
        }
        if summary["passed"] != true
            || !matches!(
                summary["gateReportState"].as_str(),
                Some("partial" | "passed")
            )
        {
            bail!("development gates did not pass");
        }
        result["passed"] = json!(true);
        Ok(())
    }
}

fn run(options: Options) -> Result<i32> {
    let repository = normalized_path(fs::canonicalize(options.repo)?);
    let binary = normalized_path(fs::canonicalize(options.binary)?);
    let manifest = normalized_path(fs::canonicalize(options.manifest)?);
    let outputs = resolve(&options.output_dir)?;
    if outputs
        .strip_prefix(&repository)
        .ok()
        .and_then(|tail| tail.iter().next())
        != Some(OsStr::new("target"))
    {
        bail!("development outputs must remain under the repository target directory");
    }
    fs::create_dir_all(&outputs)?;
    let result_path = resolve(&options.result)?;
    fs::create_dir_all(
        result_path
            .parent()
            .context("development result has no parent directory")?,
    )?;
    let route = Route {
        repository,
        binary,
        route: outputs.join("route.json"),
        impact: outputs.join("impact.json"),
        gates: outputs.join("gates.json"),
        outputs,
        expected_head: options.expected_head,
        timeout: options.gate_timeout_seconds,
        planning_deadline: Instant::now() + options.gate_timeout_seconds,
    };
    let head = route.git(&["rev-parse", "HEAD"]);
    let mut result = json!({
        "schemaVersion": 1,
        "coverage": "development_partial",
        "complete": false,
        "headRevision": head.as_ref().ok().filter(|head| head.status.success()).map(stdout),
        "passed": false,
        "gateReport": route.gates,
        "omittedScope": ["other platforms", "final pull request and main CI", "release validation"]
    });
    let outcome = head.and_then(|head| {
        anyhow::ensure!(head.status.success(), "cannot resolve current HEAD");
        route.execute(&stdout(&head), &options.base, &manifest, &mut result)
    });
    if let Err(error) = outcome {
        if let Some(pending) = error.downcast_ref::<ObservationPending>() {
            result["gateReportState"] = json!("pending");
            result["coverageClaimed"] = json!(false);
            result["failureRoots"] = json!([{
                "code": "development_owner_observation_pending",
                "phase": pending.phase,
                "remediation": "preserve existing receipts; inspect the original attempt before retrying"
            }]);
        }
        result["diagnostic"] = json!(error.to_string());
    }
    fs::write(result_path, report_bytes(&result)?)?;
    std::io::stdout().write_all(&compact_bytes(&result)?)?;
    Ok(if result["gateReportState"] == "interrupted" {
        130
    } else {
        i32::from(result["passed"] != true && result["noTestsNeeded"] != true)
    })
}

pub(crate) fn dispatch(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options = Options::parse_from(
        std::iter::once(OsString::from("ai-cockpit __development-impact")).chain(arguments),
    );
    match run(options) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn package_plan_summary(plan: &Value) -> Value {
    let Some(selected) = plan["selectedPackages"].as_array() else {
        return Value::Null;
    };
    let Some(all) = plan["allPackages"].as_array() else {
        return Value::Null;
    };
    json!({
        "selectedForTesting": selected,
        "outsideImpactSelection": all.iter().filter(|package| !selected.contains(package)).collect::<Vec<_>>(),
    })
}

#[cfg(all(test, unix))]
#[path = "../tests/support/native_fixture.rs"]
mod development_native_fixture;

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn windows_planning_path_conversion_preserves_native_object_identity() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("path with spaces");
        std::fs::create_dir(&path).unwrap();
        let canonical = path.canonicalize().unwrap();
        assert_eq!(
            super::normalized_path(canonical.clone())
                .canonicalize()
                .unwrap(),
            canonical
        );
        let missing = canonical.join("absent");
        assert_eq!(super::normalized_path(missing.clone()), missing);
    }
    use super::*;

    #[test]
    fn development_driver_does_not_claim_cleanup_from_a_terminal_status_alone() {
        let clean = json!({"failureRoots":[{"code":"gate_interrupted"}]});
        let unknown = json!({"failureRoots":[{"code":"gate_cleanup_unconfirmed"}]});
        let pending = json!({"failureRoots":[{"code":"gate_interrupted"}],
            "reportPublication":{"state":"pending"}});
        for (child_terminal, observation, expected) in [
            (true, clean.clone(), false),
            (false, clean, true),
            (true, unknown, true),
            (true, pending, true),
            (
                true,
                json!({"failureRoots":[{"code":"gate_interrupted"},{"code":"report_publication_unconfirmed"}]}),
                true,
            ),
            (
                true,
                json!({"failureRoots":[{"code":"gate_interrupted"}],"reportPublication":null}),
                true,
            ),
            (true, json!({"failureRoots":[{"code":17}]}), true),
            (true, json!({}), true),
            (false, json!({}), true),
        ] {
            assert_eq!(
                development_gate_stop_unconfirmed!(
                    exact_native_eq,
                    if child_terminal { Some(130) } else { None },
                    Some("interrupted"),
                    "interrupted",
                    Some(cleanup_summary_evidence(&observation))
                ),
                expected
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn planning_transport_preserves_non_utf8_argv_and_prepared_input() {
        use std::os::unix::ffi::OsStringExt;
        let cwd = tempfile::tempdir().unwrap();
        let executable = development_native_fixture::compile(
            cwd.path(),
            "exact-planning-input",
            include_str!("../tests/support/native_local_gate_process.rs"),
        );
        let mut command = Command::new(executable);
        command.env("COCKPIT_DEV_TEST_MODE", "exact-input");
        command.arg(OsString::from_vec(vec![0xff, b'X']));
        let output = invoke_planner(
            command,
            cwd.path(),
            Some(b"opaque input"),
            Instant::now() + Duration::from_secs(5),
        )
        .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"\xffXopaque input");
    }

    #[test]
    fn package_plan_summary_distinguishes_selection_from_execution() {
        let plan = json!({
            "selectedPackages": ["alpha", "beta", "gamma"],
            "allPackages": ["alpha", "beta", "gamma", "unrelated"],
        });
        assert_eq!(
            package_plan_summary(&plan),
            json!({
                "selectedForTesting": ["alpha", "beta", "gamma"],
                "outsideImpactSelection": ["unrelated"],
            })
        );
        assert!(package_plan_summary(&Value::Null).is_null());
    }
}
