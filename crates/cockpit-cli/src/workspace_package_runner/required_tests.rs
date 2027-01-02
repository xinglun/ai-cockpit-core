use super::required_tests_rule::{judge_name, name_verdict, obligation_met};
use super::target_plan::TestGroup;
use anyhow::{Context as _, Result, bail};
use cockpit_verification::VerificationExecutionRecord;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

pub(crate) const TABLE_PATH: &str = "tests/ci/workspace_required_tests.json";
pub(crate) const NOT_CARRIED: [&str; 6] = [
    "ci_hci_work_item_retry_summary",
    "ci_hci_human_takeover_outcome",
    "ci_hci_published_predecessor_exit",
    "ci_hci_workspace_timeout_cli",
    "ci_retired_feature_policy_regression",
    "release_adopter_receipt_schema",
];

#[derive(Clone, Copy)]
enum TargetState {
    Absent,
    NotStarted,
    Unlaunched,
    Started,
}

name_verdict!();

#[derive(Clone, Copy)]
enum Attribution {
    Release,
    Formal,
    Unattributed,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Context {
    Release,
    Formal,
}

const _: () = {
    assert!(obligation_met!(
        NameVerdict::Passed,
        Attribution::Release,
        Context::Release
    ));
    assert!(obligation_met!(
        NameVerdict::Passed,
        Attribution::Formal,
        Context::Formal
    ));
    assert!(!obligation_met!(
        NameVerdict::Passed,
        Attribution::Release,
        Context::Formal
    ));
};

#[derive(Deserialize)]
struct Table {
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    gate: String,
    target: String,
    name: String,
    platforms: Vec<Platform>,
}

#[derive(Deserialize)]
struct Platform {
    context: Context,
    target: String,
}

#[derive(PartialEq)]
struct Source {
    revision: String,
    tree: String,
    clean: bool,
}

pub(super) struct RequiredTests {
    table_sha256: String,
    rows: Vec<Row>,
    source: Source,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Execution {
    pub(super) argv: Vec<String>,
    pub(super) working_directory: Option<PathBuf>,
    pub(super) started_unix_ms: Option<u128>,
    pub(super) elapsed_ms: u128,
    pub(super) exit_code: Option<i32>,
    pub(super) termination_signal: Option<i32>,
    pub(super) stdout_bytes: Option<usize>,
    pub(super) stdout_sha256: Option<String>,
    pub(super) truncated: bool,
    pub(super) spawned: bool,
    pub(super) timed_out: bool,
    pub(super) cleanup_uncertainty: Option<Value>,
    pub(super) failure_reason: Value,
    #[serde(skip)]
    pub(super) stdout: Option<String>,
}

pub(super) struct Invocation {
    pub(super) argv: Vec<String>,
    pub(super) working_directory: Option<PathBuf>,
    pub(super) dependencies: Vec<String>,
}

pub(super) fn invocations(
    commands: &[cockpit_verification::VerificationCommand],
    required: bool,
) -> BTreeMap<String, Invocation> {
    commands
        .iter()
        .filter(|_| required)
        .map(|command| {
            let mut argv = vec![command.program.clone()];
            argv.extend(command.args.iter().cloned());
            let invocation = Invocation {
                argv,
                working_directory: command.current_dir.clone(),
                dependencies: command.dependencies.clone(),
            };
            (command.id.clone(), invocation)
        })
        .collect()
}

pub(super) fn start_gate(
    starts: &std::sync::Arc<std::sync::Mutex<BTreeMap<String, u128>>>,
) -> cockpit_verification::ProcessStartGate {
    let observed_starts = std::sync::Arc::clone(starts);
    std::sync::Arc::new(
        move |id: &str,
              spawn: &mut dyn FnMut() -> std::result::Result<std::process::Child, String>| {
            if let (Ok(mut starts), Ok(now)) = (
                observed_starts.lock(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH),
            ) {
                starts.insert(id.to_owned(), now.as_millis());
            }
            spawn()
        },
    )
}

impl Execution {
    pub(super) fn attempted(
        invocation: Option<&Invocation>,
        record: Option<&VerificationExecutionRecord>,
        started_unix_ms: Option<u128>,
        failure_reason: Value,
    ) -> Self {
        Self {
            argv: invocation.map(|run| run.argv.clone()).unwrap_or_default(),
            working_directory: invocation.and_then(|run| run.working_directory.clone()),
            started_unix_ms,
            elapsed_ms: record.map_or(0, |record| record.elapsed_ms),
            exit_code: record.and_then(|record| record.exit_code),
            termination_signal: record.and_then(|record| record.termination_signal),
            stdout_bytes: None,
            stdout_sha256: None,
            truncated: true,
            spawned: record.is_some_and(|record| record.spawned),
            timed_out: record.is_some_and(|record| record.timed_out),
            cleanup_uncertainty: record
                .and_then(|record| record.cleanup_uncertainty.as_ref())
                .map(|uncertainty| json!(uncertainty)),
            failure_reason,
            stdout: None,
        }
    }

    fn defect(&self) -> Option<&'static str> {
        if self.argv.is_empty() {
            Some("command was not recorded")
        } else if self.working_directory.is_none() {
            Some("working directory was not recorded")
        } else if !self.spawned {
            Some("process launch was not observed")
        } else if self.started_unix_ms.is_none() {
            Some("start time was not recorded")
        } else if self.timed_out {
            Some("group timed out without a confirmed terminal state")
        } else if self.cleanup_uncertainty.is_some() {
            Some("process cleanup is uncertain")
        } else if self.exit_code.is_none() && self.termination_signal.is_none() {
            Some("terminal state was not recorded")
        } else if self.truncated
            || self.stdout.is_none()
            || self.stdout_bytes.is_none()
            || self.stdout_sha256.is_none()
        {
            Some("complete standard output was not captured")
        } else {
            None
        }
    }

    pub(super) fn capture(&mut self, stdout: Option<String>) {
        self.stdout_bytes = stdout.as_ref().map(String::len);
        self.stdout_sha256 = stdout
            .as_ref()
            .map(|text| format!("{:x}", Sha256::digest(text.as_bytes())));
        self.truncated = stdout.is_none();
        self.stdout = stdout;
    }
}

pub(super) struct Judgement {
    pub(super) report: Value,
    pub(super) failed: Option<(String, String)>,
}

fn git(repository: &Path, arguments: &[&str]) -> Result<Output> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    cockpit_agent::run_bounded_probe(command, Duration::from_secs(60), 4 * 1024 * 1024, 64 * 1024)
        .map_err(|error| anyhow::anyhow!("required test source observation failed: {error}"))
}

fn git_line(repository: &Path, arguments: &[&str]) -> Result<String> {
    let output = git(repository, arguments)?;
    if !output.status.success() {
        bail!("required test source observation failed")
    }
    Ok(String::from_utf8(output.stdout)
        .context("required test source observation is not UTF-8")?
        .trim_end()
        .to_owned())
}

fn source(repository: &Path) -> Result<Source> {
    Ok(Source {
        revision: git_line(repository, &["rev-parse", "HEAD"])?,
        tree: git_line(repository, &["rev-parse", "HEAD^{tree}"])?,
        clean: git_line(
            repository,
            &["status", "--porcelain", "--untracked-files=no"],
        )?
        .is_empty(),
    })
}

pub(super) fn load(repository: &Path) -> Result<Option<RequiredTests>> {
    let inside = git(repository, &["rev-parse", "--is-inside-work-tree"])?;
    if !inside.status.success() {
        if String::from_utf8_lossy(&inside.stderr).contains("not a git repository") {
            return Ok(None);
        }
        bail!("required test source observation failed")
    }
    if !git(repository, &["rev-parse", "--verify", "--quiet", "HEAD"])?
        .status
        .success()
        || git_line(repository, &["ls-tree", "HEAD", "--", TABLE_PATH])?.is_empty()
    {
        return Ok(None);
    }
    let source = source(repository)?;
    let object = format!("{}:./{TABLE_PATH}", source.revision);
    let blob = git(repository, &["cat-file", "blob", &object])?;
    if !blob.status.success() {
        bail!("required test table cannot be read")
    }
    let table: Table =
        serde_json::from_slice(&blob.stdout).context("decode required test table")?;
    if table.rows.is_empty() {
        bail!("required test table has no rows")
    }
    Ok(Some(RequiredTests {
        table_sha256: format!("{:x}", Sha256::digest(&blob.stdout)),
        rows: table.rows,
        source,
    }))
}

fn belongs(group: &TestGroup, target: &str) -> bool {
    let mut parts = target.splitn(3, '/');
    let package = parts.next();
    let kind = parts.next();
    let name = parts.next();
    package == Some(group.package.as_str())
        && kind == Some(group.kind.as_str())
        && (group.kind == "lib" && name.is_none() || name == Some(group.name.as_str()))
}

impl RequiredTests {
    pub(super) fn judge(
        &self,
        repository: &Path,
        host: &str,
        complete: &[TestGroup],
        executions: &BTreeMap<String, Execution>,
    ) -> Result<Judgement> {
        let binding = self.source.clean && source(repository)? == self.source;
        Ok(self.evaluate(binding, host, complete, executions))
    }

    fn evaluate(
        &self,
        binding: bool,
        host: &str,
        complete: &[TestGroup],
        executions: &BTreeMap<String, Execution>,
    ) -> Judgement {
        let mut defects = executions
            .iter()
            .filter_map(|(id, execution)| {
                let planned = complete.iter().filter(|group| &group.id == id).count() == 1;
                let defect = execution.defect().or_else(|| {
                    (!planned).then_some("group is not exactly once in the complete target plan")
                });
                defect.map(|defect| format!("{id}: {defect}"))
            })
            .collect::<Vec<_>>();
        if !binding {
            defects.push("source is not the clean unchanged revision".to_owned());
        }
        let usable = defects.is_empty();
        let mut occurrences = BTreeMap::new();
        for row in &self.rows {
            *occurrences
                .entry((&row.gate, &row.target, &row.name))
                .or_insert(0_usize) += 1;
        }
        let (mut passed, mut failed, mut not_run) = (Vec::new(), Vec::new(), Vec::new());
        let (mut unproven, mut not_applicable) = (Vec::new(), Vec::new());
        let mut first_failure = None;
        for row in &self.rows {
            let groups = complete
                .iter()
                .filter(|group| belongs(group, &row.target))
                .collect::<Vec<_>>();
            let attempted = groups
                .iter()
                .filter_map(|group| executions.get(&group.id))
                .collect::<Vec<_>>();
            let state = if groups.is_empty() {
                TargetState::Absent
            } else if attempted.is_empty() {
                TargetState::NotStarted
            } else if attempted.iter().all(|execution| !execution.spawned) {
                TargetState::Unlaunched
            } else {
                TargetState::Started
            };
            let unique = occurrences[&(&row.gate, &row.target, &row.name)] == 1;
            let complete_record = usable && attempted.len() == groups.len();
            let expected = format!("test {} ... ok", row.name);
            let prefix = format!("test {} ", row.name);
            let lines = attempted
                .iter()
                .filter_map(|execution| execution.stdout.as_deref())
                .flat_map(str::lines);
            let ok = lines.clone().filter(|line| *line == expected).count();
            let other = lines
                .filter(|line| line.starts_with(&prefix) && *line != expected)
                .count();
            let obligations = row
                .platforms
                .iter()
                .filter(|platform| platform.target == host)
                .map(|platform| platform.context)
                .collect::<Vec<_>>();
            let verdict = judge_name!(
                !obligations.is_empty(),
                unique,
                state,
                binding,
                complete_record,
                ok,
                other
            );
            let unmet = obligations
                .into_iter()
                .filter(|context| !obligation_met!(verdict, Attribution::Unattributed, *context))
                .collect::<Vec<_>>();
            let mut entry = json!({
                "gate": row.gate,
                "target": row.target,
                "name": row.name,
                "carried": !NOT_CARRIED.contains(&row.gate.as_str()),
                "unmetObligations": unmet,
            });
            match verdict {
                NameVerdict::Passed => passed.push(entry),
                NameVerdict::Failed => {
                    let reason = if !unique {
                        "name is listed more than once"
                    } else if matches!(state, TargetState::Absent) {
                        "target is absent from the complete target plan"
                    } else if ok == 0 {
                        "no passing result line"
                    } else {
                        "repeated or different result line"
                    };
                    entry["reason"] = json!(reason);
                    first_failure.get_or_insert_with(|| {
                        (
                            row.target.split('/').next().unwrap_or_default().to_owned(),
                            format!("required test {} {}: {reason}", row.target, row.name),
                        )
                    });
                    failed.push(entry);
                }
                NameVerdict::Unproven => {
                    entry["reason"] = json!(if binding {
                        "execution record is incomplete"
                    } else {
                        "source is not the clean unchanged revision"
                    });
                    unproven.push(entry);
                }
                NameVerdict::NotRun => {
                    entry["reason"] = json!("target was not started in this run");
                    not_run.push(entry);
                }
                NameVerdict::NotApplicable => {
                    entry["reason"] = json!("no obligation is recorded for this host");
                    not_applicable.push(entry);
                }
            }
        }
        if let Some(defect) = defects.first() {
            first_failure.get_or_insert_with(|| {
                (
                    "cockpit-cli".to_owned(),
                    format!("required test execution record is unusable: {defect}"),
                )
            });
        }
        let not_started = complete
            .iter()
            .filter(|group| !executions.contains_key(&group.id))
            .map(|group| &group.id)
            .collect::<Vec<_>>();
        Judgement {
            report: json!({
                "tableSha256": self.table_sha256,
                "revision": self.source.revision,
                "tree": self.source.tree,
                "sourceUnchanged": binding,
                "host": host,
                "context": "unattributed",
                "taskIdentity": "unknown",
                "rowPreservationChecked": false,
                "recordComplete": usable,
                "recordDefects": defects,
                "counts": {
                    "passed": passed.len(),
                    "failed": failed.len(),
                    "notRun": not_run.len(),
                    "unproven": unproven.len(),
                    "notApplicable": not_applicable.len(),
                },
                "passed": passed,
                "failed": failed,
                "notRun": not_run,
                "unproven": unproven,
                "notApplicable": not_applicable,
                "executions": executions,
                "notStartedGroups": not_started,
            }),
            failed: first_failure,
        }
    }
}

pub(super) fn withdraw_passed(judgement: &mut Value, reason: &str) {
    let Some(passed) = judgement["passed"].as_array_mut().map(std::mem::take) else {
        return;
    };
    let moved = passed.len();
    if let Some(unproven) = judgement["unproven"].as_array_mut() {
        unproven.extend(passed.into_iter().map(|mut entry| {
            entry["reason"] = json!(reason);
            entry
        }));
    }
    judgement["counts"]["passed"] = json!(0);
    judgement["counts"]["unproven"] =
        json!(judgement["counts"]["unproven"].as_u64().unwrap_or_default() + moved as u64);
    judgement["recordComplete"] = json!(false);
    if let Some(defects) = judgement["recordDefects"].as_array_mut() {
        defects.push(json!(reason));
    }
}

use super::owed_checks_rule::{judge_check, plan_check};
use cockpit_verification::{
    gate_plan::GateDefinition, incremental_impact::DevelopmentImpactReceipt,
};

pub(crate) struct Observed {
    pub(crate) prerequisites: bool,
    pub(crate) argv: Vec<String>,
    pub(crate) repository: PathBuf,
    pub(crate) status: Option<i32>,
    pub(crate) timed_out: bool,
    pub(crate) complete: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

enum OwedPlan {
    NotOwed,
    LeftToPackageRun,
    RunExact,
    NotRun,
}
enum CheckVerdict {
    Covered,
    Failed,
    NotRun,
}
fn all_passed(names: &[NameVerdict]) -> bool {
    !names.is_empty() && names.iter().all(|v| *v == NameVerdict::Passed)
}

pub(crate) fn binding(
    bytes: &[u8],
    plan: &Value,
    impact: &DevelopmentImpactReceipt,
) -> Result<String> {
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(plan, impact))?);
    hash.update(bytes);
    Ok(format!("{}:{:x}\n", bytes.len(), hash.finalize()))
}

pub(super) fn writer_binding(
    root: &Path,
    report: &Path,
    impact: &Value,
    plan: &Value,
    bytes: &[u8],
) -> Option<String> {
    let impact: DevelopmentImpactReceipt = serde_json::from_value(impact.clone()).ok()?;
    let output = report.parent()?;
    let executable = std::env::current_exe().ok()?;
    if std::env::var("AI_COCKPIT_GATE_ID").ok()? != super::WORKSPACE_PACKAGE_GATE_ID
        || std::env::var("AI_COCKPIT_GATE_STAGE").ok()? != "pre_ci"
        || std::env::var("AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST").ok()?
            != impact.route_receipt_digest
        || std::env::var("AI_COCKPIT_GATE_MANIFEST_DIGEST").ok()? != impact.manifest_digest
        || impact.final_candidate
        || impact.mode != cockpit_verification::incremental_impact::SelectionMode::Incremental
        || !std::env::args_os().eq(super::development_subset_command(
            executable.to_str()?,
            root,
            output,
        )
        .into_iter()
        .map(std::ffi::OsString::from))
    {
        return None;
    }
    binding(bytes, plan, &impact).ok()
}

fn line_verdict(row: &Row, output: &str, unique: bool, complete: bool) -> NameVerdict {
    let expected = format!("test {} ... ok", row.name);
    let prefix = format!("test {} ", row.name);
    let ok = output.lines().filter(|s| *s == expected).count();
    let other = output
        .lines()
        .filter(|s| s.starts_with(&prefix) && *s != expected)
        .count();
    judge_name!(
        true,
        unique,
        TargetState::Started,
        true,
        complete,
        ok,
        other
    )
}

fn target_matches(id: &str, target: &str) -> bool {
    if target.ends_with("/lib") {
        id.strip_prefix(target)
            .and_then(|s| s.strip_prefix('/'))
            .is_some_and(|s| !s.is_empty() && !s.contains('/'))
    } else {
        id == target
    }
}

pub(crate) fn reconcile(
    location: (&Path, &[u8]),
    gates: &[GateDefinition],
    impact: &DevelopmentImpactReceipt,
    package: (&Value, &Value),
    prior: &BTreeMap<String, Observed>,
    passed: impl Fn(&str) -> bool,
    workspace_ok: bool,
) -> Result<Value> {
    let (plan, canonical) = package;
    let (repository, bytes) = location;
    let required: Table = serde_json::from_slice(bytes)?;
    let table_sha256 = format!("{:x}", Sha256::digest(bytes));
    let tests = &canonical["requiredTests"];
    let host = tests["host"].as_str().context("missing observed host")?;
    let (selected, all) =
        super::strict_subset_members(plan)?.context("missing original package subset")?;
    anyhow::ensure!(
        tests["sourceUnchanged"] == true
            && tests["revision"] == impact.head_revision
            && tests["tree"].as_str().is_some_and(|s| !s.is_empty())
            && tests["tableSha256"] == table_sha256
            && !host.is_empty()
            && NOT_CARRIED
                .iter()
                .all(|id| gates.iter().filter(|g| g.id == *id).count() == 1)
            && tests["context"] == "unattributed"
            && tests["recordComplete"] == true
            && canonical["planned"] == plan["selectedPackages"],
        "unconfirmed source, run or table"
    );
    let executions = tests["executions"]
        .as_object()
        .context("missing executions")?;
    let unstarted = tests["notStartedGroups"]
        .as_array()
        .context("missing target inventory")?;
    let mut observations = Vec::new();
    for gate in gates
        .iter()
        .filter(|g| NOT_CARRIED.contains(&g.id.as_str()))
    {
        let rows = required
            .rows
            .iter()
            .filter(|r| r.gate == gate.id)
            .collect::<Vec<_>>();
        let target = &rows.first().context("missing gate rows")?.target;
        let package = target.split('/').next().context("missing package")?;
        anyhow::ensure!(
            rows.iter().all(|r| r.target == *target) && all.iter().any(|v| v == package),
            "inconsistent target"
        );
        let applicable = rows
            .iter()
            .all(|r| r.platforms.iter().any(|p| p.target == host));
        let matched = impact
            .changed_paths
            .iter()
            .any(|path| gate.matches_impact_input(&path.path));
        let selected_package = selected.iter().any(|v| v == package);
        let seen = prior.get(&gate.id);
        let prerequisites = if selected_package {
            !gate.depends_on.is_empty() && gate.depends_on.iter().all(|id| passed(id))
        } else {
            seen.is_some_and(|v| v.prerequisites)
        };
        let source = plan_check!(matched, selected_package, prerequisites, applicable);
        if matches!(source, OwedPlan::NotOwed) {
            continue;
        }
        let mut targets = executions
            .keys()
            .map(String::as_str)
            .chain(unstarted.iter().filter_map(Value::as_str))
            .filter(|id| target_matches(id, target));
        let first = targets.next();
        let present = first.is_some() && targets.next().is_none();
        let mut names = Vec::new();
        let mut observation = Value::Null;
        let (proven, started, succeeded) = if selected_package {
            let execution = first.and_then(|id| executions.get(id));
            for row in &rows {
                let hits = tests["passed"]
                    .as_array()
                    .context("missing name verdicts")?
                    .iter()
                    .filter(|v| {
                        v["gate"] == gate.id
                            && v["target"] == *target
                            && v["name"] == row.name
                            && v["carried"] == false
                    })
                    .count();
                names.push(if hits == 1 {
                    NameVerdict::Passed
                } else {
                    NameVerdict::Failed
                });
            }
            (
                prerequisites && applicable && matches!(source, OwedPlan::LeftToPackageRun),
                execution.is_some_and(|e| e["spawned"] == true),
                workspace_ok
                    && canonical["state"] == "passed"
                    && canonical["executed"] == plan["selectedPackages"]
                    && execution.is_some_and(|e| e["exitCode"] == 0),
            )
        } else if let Some(run) = seen {
            for row in &rows {
                let unique = rows.iter().filter(|other| other.name == row.name).count() == 1;
                names.push(line_verdict(row, &run.stdout, unique, run.complete));
            }
            observation = json!({"argv":run.argv,"workingDirectory":run.repository,"exitCode":run.status,
              "timedOut":run.timed_out,"complete":run.complete,
              "stdoutBytes":run.stdout.len(),"stdoutSha256":format!("{:x}",Sha256::digest(run.stdout.as_bytes())),
              "stderrBytes":run.stderr.len(),"stderrSha256":format!("{:x}",Sha256::digest(run.stderr.as_bytes()))});
            (
                matches!(source, OwedPlan::RunExact)
                    && run.repository == repository
                    && run.argv == gate.command,
                true,
                run.complete && run.status == Some(0) && passed(&gate.id),
            )
        } else {
            (false, false, false)
        };
        let verdict = judge_check!(present, proven, started, succeeded, &names, all_passed);
        observations.push(json!({"gateId":gate.id,"target":target,"selectedPackage":selected_package,
            "priorExecution":observation,"prerequisitesProven":proven,
            "state":match verdict { CheckVerdict::Covered=>"covered",CheckVerdict::Failed=>"failed",CheckVerdict::NotRun=>"not_run" }}));
    }
    Ok(
        json!({"revision":impact.head_revision,"tree":tests["tree"],"host":host,
        "impactReceiptDigest":impact.receipt_digest,"routeReceiptDigest":impact.route_receipt_digest,
        "manifestDigest":impact.manifest_digest,"tableSha256":table_sha256,"checks":observations}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "synthetic-host";

    fn required(rows: &[(&str, &str)]) -> RequiredTests {
        RequiredTests {
            table_sha256: String::new(),
            rows: rows
                .iter()
                .map(|(target, name)| Row {
                    gate: "synthetic_gate".into(),
                    target: (*target).into(),
                    name: (*name).into(),
                    platforms: vec![Platform {
                        context: Context::Release,
                        target: HOST.into(),
                    }],
                })
                .collect(),
            source: Source {
                revision: String::new(),
                tree: String::new(),
                clean: true,
            },
        }
    }

    fn plan() -> Vec<TestGroup> {
        ["alpha", "beta"]
            .map(|package| TestGroup {
                id: format!("{package}/lib/{package}"),
                package: package.into(),
                kind: "lib".into(),
                name: package.into(),
                args: Vec::new(),
            })
            .into()
    }

    fn execution(stdout: &str) -> Execution {
        let mut execution = Execution {
            argv: vec!["cargo".into()],
            working_directory: Some(PathBuf::from(".")),
            started_unix_ms: Some(1),
            elapsed_ms: 1,
            exit_code: Some(0),
            termination_signal: None,
            stdout_bytes: None,
            stdout_sha256: None,
            truncated: true,
            spawned: true,
            timed_out: false,
            cleanup_uncertainty: None,
            failure_reason: Value::Null,
            stdout: None,
        };
        execution.capture(Some(stdout.to_owned()));
        execution
    }

    fn run(second: Execution) -> BTreeMap<String, Execution> {
        BTreeMap::from([
            ("alpha/lib/alpha".to_owned(), execution("test one ... ok\n")),
            ("beta/lib/beta".to_owned(), second),
        ])
    }

    fn defects() -> Vec<fn(&mut Execution)> {
        vec![
            |run| run.argv.clear(),
            |run| run.working_directory = None,
            |run| run.started_unix_ms = None,
            |run| run.exit_code = None,
            |run| run.capture(None),
            |run| run.spawned = false,
            |run| run.timed_out = true,
            |run| run.cleanup_uncertainty = Some(json!("synthetic")),
        ]
    }

    #[test]
    fn a_complete_run_record_passes_and_a_signal_is_a_terminal_fact() {
        let table = required(&[("alpha/lib", "one")]);
        let mut second = execution("");
        second.exit_code = None;
        second.termination_signal = Some(9);
        let judged = table.evaluate(true, HOST, &plan(), &run(second));
        assert_eq!(judged.report["recordComplete"], true);
        assert_eq!(judged.report["counts"]["passed"], 1);
        assert!(judged.failed.is_none());
    }

    #[test]
    fn each_missing_item_of_any_group_fails_the_run_and_leaves_no_passed_name() {
        let table = required(&[("alpha/lib", "one")]);
        for defect in defects() {
            let mut second = execution("");
            defect(&mut second);
            let judged = table.evaluate(true, HOST, &plan(), &run(second));
            assert_eq!(judged.report["counts"]["passed"], 0);
            assert_eq!(judged.report["counts"]["unproven"], 1);
            assert_eq!(judged.report["recordComplete"], false);
            assert!(judged.failed.is_some());
        }
    }

    #[test]
    fn unstarted_unproven_inapplicable_and_failed_names_stay_apart() {
        let mut table = required(&[
            ("alpha/lib", "one"),
            ("alpha/lib", "absent_line"),
            ("beta/lib", "two"),
            ("gamma/lib", "three"),
        ]);
        let only_alpha =
            BTreeMap::from([("alpha/lib/alpha".to_owned(), execution("test one ... ok\n"))]);
        let judged = table.evaluate(true, HOST, &plan(), &only_alpha);
        assert_eq!(judged.report["notRun"][0]["name"], "two");
        assert_eq!(judged.report["counts"]["failed"], 2);
        let judged = table.evaluate(false, HOST, &plan(), &only_alpha);
        assert_eq!(judged.report["unproven"][0]["name"], "one");
        assert_eq!(judged.report["counts"]["failed"], 2);
        assert!(judged.failed.is_some());
        let mut unlaunched = execution("");
        unlaunched.spawned = false;
        let judged = table.evaluate(true, HOST, &plan(), &run(unlaunched));
        assert_eq!(judged.report["counts"]["notRun"], 0);
        assert_eq!(judged.report["unproven"][1]["name"], "two");
        let mut timed_out = execution("test two ... ok\n");
        timed_out.timed_out = true;
        let judged = table.evaluate(true, HOST, &plan(), &run(timed_out));
        assert_eq!(judged.report["counts"]["passed"], 0);
        table.rows[0].platforms.clear();
        let judged = table.evaluate(true, HOST, &plan(), &only_alpha);
        assert_eq!(judged.report["notApplicable"][0]["name"], "one");
    }

    #[test]
    fn interruption_withdraws_every_passed_name() {
        let table = required(&[("alpha/lib", "one")]);
        let mut judged = table
            .evaluate(true, HOST, &plan(), &run(execution("")))
            .report;
        withdraw_passed(&mut judged, "run was interrupted");
        assert_eq!(judged["counts"]["passed"], 0);
        assert_eq!(judged["counts"]["unproven"], 1);
        assert_eq!(judged["passed"], json!([]));
        assert_eq!(judged["recordComplete"], false);
    }
}
