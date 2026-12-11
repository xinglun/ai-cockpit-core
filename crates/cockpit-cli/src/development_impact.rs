use anyhow::{Context, Result, bail};
use clap::Parser;
use serde_json::{Value, json};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf, absolute};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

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
    #[arg(long, default_value = "300", value_parser = crate::native_gate_execution::parse_local_gate_timeout, help = "Per-gate timeout in seconds, up to 900")]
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
}

fn normalized_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str() {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest);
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

fn invoke(command: &mut Command, location: &Path, input: Option<&[u8]>) -> std::io::Result<Output> {
    command.current_dir(location);
    if let Some(input) = input {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(input));
            let output = child.wait_with_output()?;
            if let Err(error) = writer.join().expect("write planner input")
                && error.kind() != std::io::ErrorKind::BrokenPipe
            {
                return Err(error);
            }
            Ok(output)
        })
    } else {
        command.output()
    }
}

#[cfg(unix)]
fn invoke_gates(command: &mut Command, repository: &Path) -> Result<Output> {
    use cockpit_verification::composition::OwnerInterruptionGuard;
    use rustix::process::{Pid, Signal, kill_process};
    use std::io::{ErrorKind, Read, Seek};
    use std::os::unix::process::CommandExt;

    let interruption = OwnerInterruptionGuard::install()?;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut child = command
        .current_dir(repository)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?))
        .process_group(0)
        .spawn()?;
    let mut relayed = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("poll development gate owner");
            }
        }
        if !relayed && interruption.signal().is_some() {
            let pid = i32::try_from(child.id())
                .ok()
                .and_then(Pid::from_raw)
                .context("resolve development gate owner PID")?;
            match kill_process(pid, Signal::TERM) {
                Ok(()) | Err(rustix::io::Errno::SRCH) => relayed = true,
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error).context("relay cancellation to development gate owner");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut captured_stdout = Vec::new();
    let mut captured_stderr = Vec::new();
    stdout.rewind()?;
    stderr.rewind()?;
    stdout.read_to_end(&mut captured_stdout)?;
    stderr.read_to_end(&mut captured_stderr)?;
    Ok(Output {
        status,
        stdout: captured_stdout,
        stderr: captured_stderr,
    })
}

#[cfg(not(unix))]
fn invoke_gates(command: &mut Command, repository: &Path) -> Result<Output> {
    #[cfg(windows)]
    crate::local_repository_gates::install_interrupt_handler()?;
    Ok(invoke(command, repository, None)?)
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

fn required<'a>(value: &'a Value, field: &str) -> Result<&'a Value> {
    value.get(field).with_context(|| format!("'{field}'"))
}

impl Route {
    fn git(&self, args: &[&str]) -> Result<Output> {
        Ok(invoke(
            Command::new("git").args(args),
            &self.repository,
            None,
        )?)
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
            invoke(&mut route, &self.repository, None)?,
            if package { "package route" } else { "route" },
        )?;
        let mut impact = runtime_args("impact-plan");
        impact
            .arg("--route-receipt")
            .arg(&self.route)
            .arg("--receipt")
            .arg(&self.impact);
        succeeded(
            invoke(&mut impact, &self.repository, None)?,
            if package { "package impact" } else { "impact" },
        )?;
        Ok(())
    }

    fn select_package(&self, impact: &Value, result: &mut Value) -> Result<Option<Value>> {
        let mut planner = Command::new(&self.binary);
        planner.args(["__workspace-package-selection", "--development-plan"]);
        let output = succeeded(
            invoke(
                &mut planner,
                &self.repository,
                Some(&serde_json::to_vec(impact)?),
            )?,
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
        let mut output = invoke_gates(&mut gates, &self.repository)?;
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
    };
    let head = route.git(&["rev-parse", "HEAD"])?;
    let mut result = json!({
        "schemaVersion": 1,
        "coverage": "development_partial",
        "complete": false,
        "headRevision": head.status.success().then(|| stdout(&head)),
        "passed": false,
        "gateReport": route.gates,
        "omittedScope": ["other platforms", "final pull request and main CI", "release validation"]
    });
    let outcome = if !head.status.success() {
        Err(anyhow::anyhow!("cannot resolve current HEAD"))
    } else {
        route.execute(&stdout(&head), &options.base, &manifest, &mut result)
    };
    if let Err(error) = outcome {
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

#[cfg(test)]
mod tests {
    use super::*;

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
