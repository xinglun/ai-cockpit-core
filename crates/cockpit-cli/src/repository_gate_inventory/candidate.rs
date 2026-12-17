mod assessment;
mod registration;
mod scheduling;

use anyhow::{Context, Result, anyhow, bail, ensure};
use assessment::BatchReport;
use clap::Parser;
use cockpit_core::Digest;
use cockpit_verification::gate_plan::{
    GateDefinition, GateManifest, GatePlan, GatePlanInput, RUNTIME_SHADOW_GATE_COMMAND,
    RUNTIME_SHADOW_GATE_ID, RUNTIME_SHADOW_POLICY_BIN, full_gate_inventory, validate_gate_plan,
};
use cockpit_verification::{
    VerificationCommand, VerificationReusePolicy, task_output_capture_paths,
};
use registration::PlannedGate;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const FORMAT_GATE: &str = "workspace_format";
pub(super) use cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST as REGISTERED_GATES;

#[derive(Parser)]
struct CandidateRequest {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    receipt: PathBuf,
    #[arg(long)]
    head: String,
    #[arg(long)]
    receipt_digest: String,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS))]
    timeout_seconds: u64,
}

pub(super) struct ShadowPolicy<'a> {
    pub(super) binary: &'a Path,
    pub(super) digest: &'a str,
}

impl ShadowPolicy<'_> {
    fn executable(&self) -> Result<&str> {
        ensure!(
            self.binary.is_absolute()
                && self.binary.file_name().is_some_and(|name| {
                    name == RUNTIME_SHADOW_POLICY_BIN
                        || (cfg!(windows)
                            && name.to_str() == Some("cockpit-runtime-shadow-policy.exe"))
                }),
            "runtime shadow policy requires an absolute cockpit-runtime-shadow-policy path"
        );
        let metadata =
            fs::symlink_metadata(self.binary).context("inspect runtime shadow policy binary")?;
        ensure!(
            metadata.is_file(),
            "runtime shadow policy binary must be a regular file"
        );
        #[cfg(unix)]
        ensure!(
            rustix::fs::access(self.binary, rustix::fs::Access::EXEC_OK).is_ok(),
            "runtime shadow policy binary is not executable"
        );
        ensure!(
            cockpit_release::manifest::sha256_file(self.binary)? == self.digest,
            "runtime shadow policy binary SHA-256 does not match the trusted build"
        );
        self.binary
            .to_str()
            .context("runtime shadow policy path is not UTF-8")
    }
}

#[derive(Parser)]
struct ShadowCommandRequest {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    binary: PathBuf,
    #[arg(long)]
    digest: String,
}

pub(super) fn resolve_shadow_command(arguments: impl IntoIterator<Item = OsString>) -> Result<()> {
    let options = ShadowCommandRequest::try_parse_from(
        std::iter::once(OsString::from("__runtime-shadow-policy-command")).chain(arguments),
    )?;
    let command: Vec<String> = serde_json::from_reader(std::io::stdin().lock())?;
    let repository = options
        .repo
        .canonicalize()
        .context("resolve runtime shadow policy repository")?;
    println!(
        "{}",
        json!(shadow_command(
            &repository,
            &command,
            &options.binary,
            &options.digest
        )?)
    );
    Ok(())
}

pub(crate) fn shadow_command(
    repository: &Path,
    command: &[String],
    binary: &Path,
    digest: &str,
) -> Result<[String; 2]> {
    ensure!(
        command
            .iter()
            .map(String::as_str)
            .eq(RUNTIME_SHADOW_GATE_COMMAND),
        "runtime shadow policy gate command differs from the canonical regression"
    );
    let policy = ShadowPolicy { binary, digest };
    let program = policy.executable()?;
    Ok([
        program.into(),
        repository
            .to_str()
            .context("repository path is not UTF-8")?
            .into(),
    ])
}

pub(super) struct CandidatePlan {
    repo: PathBuf,
    route: GatePlan,
    gates: Vec<PlannedGate>,
}

pub(super) fn read_checkout_manifest(repo: &Path, requested: Option<&Path>) -> Result<Vec<u8>> {
    let repo = repo.canonicalize().context("resolve candidate checkout")?;
    let path = repo.join(MANIFEST);
    if let Some(requested) = requested {
        ensure!(
            repo.join(requested).canonicalize()? == path,
            "candidate manifest must be the registered checkout path"
        );
    }
    ensure!(
        fs::symlink_metadata(&path)?.is_file() && path.canonicalize()? == path,
        "candidate gate manifest must be a regular file in the checkout"
    );
    fs::read(path).context("read candidate gate manifest")
}

pub(crate) fn validate_committed_checkout_manifest(
    repo: &Path,
    expected_head: &str,
    manifest_bytes: &[u8],
) -> Result<(PathBuf, String)> {
    let repo = repo.canonicalize().context("resolve candidate checkout")?;
    let root = crate::run_git_bytes(&repo, &["rev-parse".into(), "--show-toplevel".into()])?;
    let root = Path::new(std::str::from_utf8(&root)?.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .context("resolve candidate Git root")?;
    ensure!(
        repo == root,
        "candidate repository is not its checkout root"
    );
    let head = crate::resolve_git_revision(&repo, "HEAD")?;
    ensure!(
        head == expected_head,
        "candidate route headRevision does not match checkout HEAD"
    );
    let status = crate::run_git_bytes(
        &repo,
        &[
            "status".into(),
            "--porcelain=v1".into(),
            "-z".into(),
            "--untracked-files=all".into(),
        ],
    )?;
    ensure!(
        status.is_empty(),
        "candidate plan requires a clean committed checkout"
    );
    let committed = crate::run_git_bytes(&repo, &["show".into(), format!("{head}:{MANIFEST}")])?;
    ensure!(
        committed == manifest_bytes && read_checkout_manifest(&repo, None)? == manifest_bytes,
        "candidate manifestDigest does not match the committed gate manifest"
    );
    Ok((repo, head))
}

pub(super) fn validate_checkout(
    repo: &Path,
    manifest_bytes: &[u8],
    manifest: &GateManifest,
    route: &GatePlan,
) -> Result<Vec<PlannedGate>> {
    let (repo, head) =
        validate_committed_checkout_manifest(repo, &route.head_revision, manifest_bytes)?;
    let base = crate::resolve_git_revision(&repo, &route.base_revision)?;
    let changed_paths = crate::git_changed_paths(&repo, &base, &head)?;
    let contract = route
        .contract_path
        .as_ref()
        .map(|path| crate::load_contract_fact(&repo, Path::new(path)))
        .transpose()?;
    let input = GatePlanInput {
        base_revision: base,
        head_revision: head,
        stage: "release".into(),
        risk: route.requested_risk.clone(),
        requested_profile: route.requested_profile.clone(),
        changed_paths,
        manifest_digest: Digest::sha256_bytes(manifest_bytes).to_string(),
        contract_path: contract.as_ref().map(|fact| fact.relative_path.clone()),
        contract_digest: contract.as_ref().map(|fact| fact.digest.clone()),
        contract_risk: contract.map(|fact| fact.risk),
    };
    validate_gate_plan(manifest, &input, route)
        .map_err(|error| anyhow!(error))
        .context("validate candidate route against the committed checkout")?;
    registered_plan(manifest, route)
}

fn registered_plan(manifest: &GateManifest, route: &GatePlan) -> Result<Vec<PlannedGate>> {
    let registry = super::parse_manifest(REGISTERED_GATES)?;
    registration::registered_plan(&registry, manifest, route)
}

impl CandidatePlan {
    pub(super) fn validate(
        repo: &Path,
        receipt: &Path,
        head: &str,
        expected_digest: Option<&str>,
    ) -> Result<Self> {
        let route = super::read_candidate_receipt(receipt)?;
        if let Some(expected) = expected_digest {
            ensure!(
                route.receipt_digest == expected,
                "candidate route receiptDigest changed before execution"
            );
        }
        let repo = repo.canonicalize().context("resolve candidate checkout")?;
        let bytes = read_checkout_manifest(&repo, None)?;
        let manifest = super::parse_manifest(&bytes)?;
        let (required, order) = full_gate_inventory(&manifest)?;
        super::validate_candidate_receipt(
            &route,
            head,
            &Digest::sha256_bytes(&bytes),
            &manifest,
            &required,
            &order,
        )?;
        let gates = validate_checkout(&repo, &bytes, &manifest, &route)?;
        Ok(Self { repo, route, gates })
    }

    fn execute_gate(
        &self,
        gate: &GateDefinition,
        timeout: Duration,
        shadow: Option<&ShadowPolicy<'_>>,
    ) -> Result<scheduling::GateResult> {
        let (program, arguments) = gate
            .command
            .split_first()
            .context("trusted candidate command is empty")?;
        let governance =
            crate::native_governance_integrity::is_registered_gate(&gate.id, &gate.command)
                .then(std::env::current_exe)
                .transpose()
                .context("resolve the candidate governance Runtime")?;
        let (program, arguments) = if let Some(binary) = governance.as_deref() {
            let scope = crate::native_governance_integrity::local_scope(&self.repo)?;
            (
                binary
                    .to_str()
                    .context("candidate governance Runtime path is not UTF-8")?,
                crate::native_governance_integrity::registered_arguments(scope)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            )
        } else if let Some(shadow) = shadow.filter(|_| gate.id == RUNTIME_SHADOW_GATE_ID) {
            match shadow.executable() {
                Ok(binary) => (
                    binary,
                    vec![
                        self.repo
                            .to_str()
                            .context("candidate checkout path is not UTF-8")?
                            .into(),
                    ],
                ),
                Err(error) => return Ok((false, vec![format!("{error:#}")], false, None)),
            }
        } else {
            (program.as_str(), arguments.to_vec())
        };
        let environment = [
            ("AI_COCKPIT_GATE_ID", gate.id.as_str()),
            ("AI_COCKPIT_GATE_STAGE", self.route.stage.as_str()),
            (
                "AI_COCKPIT_GATE_MANIFEST_DIGEST",
                self.route.manifest_digest.as_str(),
            ),
            (
                "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
                self.route.receipt_digest.as_str(),
            ),
        ]
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect();
        let command = VerificationCommand::new(
            &gate.id,
            program,
            arguments,
            VerificationReusePolicy::NeverReuse,
        )
        .with_current_dir(&self.repo)
        .with_environment(environment)
        .with_nonreusable_timeout(timeout)
        .map_err(anyhow::Error::msg)?;
        let capture = tempfile::tempdir().context("create candidate gate capture directory")?;
        let result = crate::native_gate_execution::run_supervised_command(command, capture.path())?;
        let [record] = result.execution_records.as_slice() else {
            bail!("candidate gate runner did not return one execution record");
        };
        ensure!(
            record.node_id == gate.id,
            "candidate gate execution record does not match the plan"
        );
        let (passed, tail, diagnostic) = if record.timed_out {
            let seconds = crate::native_gate_execution::format_local_gate_timeout(timeout);
            let seconds = seconds.trim_end_matches('0').trim_end_matches('.');
            (false, vec![format!("timed out after {seconds}s")], None)
        } else if !record.spawned {
            (
                false,
                vec!["could not start registered candidate gate".into()],
                None,
            )
        } else if record.cleanup_uncertainty.is_some() {
            (
                false,
                vec!["candidate gate process cleanup is uncertain".into()],
                None,
            )
        } else {
            let output = record.task_output_capture.as_ref().with_context(|| {
                let detail = hex::decode(&record.stderr_hex).unwrap_or_default();
                format!(
                    "candidate gate {} has no supervisor capture record: {}",
                    gate.id,
                    String::from_utf8_lossy(&detail).trim()
                )
            })?;
            ensure!(
                output.complete,
                "candidate gate {} output capture is incomplete (stdout: {:?}, stderr: {:?})",
                gate.id,
                output.stdout.failure,
                output.stderr.failure
            );
            let (stdout, stderr) = task_output_capture_paths(capture.path(), &gate.id);
            let stdout = crate::native_gate_execution::read_capture(
                &stdout,
                &output.stdout,
                output.max_bytes,
            )?;
            let stderr = crate::native_gate_execution::read_capture(
                &stderr,
                &output.stderr,
                output.max_bytes,
            )?;
            let issue = if record.passed {
                let stdout =
                    std::str::from_utf8(&stdout).context("candidate gate stdout is not UTF-8")?;
                crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, stdout).err()
            } else {
                None
            };
            let passed = record.passed && issue.is_none();
            let tail = candidate_capture_tail(&stdout, &stderr, passed)?;
            (passed, tail, issue)
        };
        Ok((passed, tail, record.spawned, diagnostic))
    }

    pub(super) fn route(&self) -> &GatePlan {
        &self.route
    }

    fn execute_format(&self, timeout_seconds: u64) -> Result<Value> {
        let planned = self
            .gates
            .iter()
            .find(|planned| planned.gate.id == FORMAT_GATE && planned.deferral.is_none())
            .context("candidate format gate was not selected")?;
        let (passed, tail, _, _) =
            self.execute_gate(&planned.gate, Duration::from_secs(timeout_seconds), None)?;
        Ok(json!({"result": if passed { "passed" } else { "failed" }, "tail": tail}))
    }

    pub(super) fn execute(
        &self,
        timeout: Duration,
        shadow: Option<&ShadowPolicy<'_>>,
    ) -> Result<BatchReport> {
        if shadow.is_some() {
            ensure!(
                self.gates
                    .iter()
                    .filter(|planned| planned.gate.id == RUNTIME_SHADOW_GATE_ID)
                    .all(
                        |planned| planned.gate.command == RUNTIME_SHADOW_GATE_COMMAND
                            && planned.deferral.is_none()
                    ),
                "runtime shadow policy requires the canonical runtime shadow gate command"
            );
        }
        use cockpit_verification::composition::OwnerInterruptionGuard;

        let interruption = OwnerInterruptionGuard::install()
            .context("install the candidate gate interruption handler")?;
        let overlap = std::thread::available_parallelism().is_ok_and(|count| count.get() > 1);
        let report = scheduling::execute(&self.gates, overlap, |gate| {
            if let Some(signal) = OwnerInterruptionGuard::received_signal() {
                bail!("candidate gate batch interrupted by signal {signal}");
            }
            self.execute_gate(gate, timeout, shadow)
        });
        if let Some(signal) = interruption.signal() {
            bail!("candidate gate batch interrupted by signal {signal}");
        }
        report
    }
}

fn candidate_capture_tail(stdout: &[u8], stderr: &[u8], passed: bool) -> Result<Vec<String>> {
    let lines = |text: &str, limit| {
        let mut tail = text
            .trim()
            .lines()
            .rev()
            .take(limit)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        tail.reverse();
        tail
    };
    let stdout = std::str::from_utf8(stdout).context("candidate gate stdout is not UTF-8")?;
    let stderr = std::str::from_utf8(stderr).context("candidate gate stderr is not UTF-8")?;
    if passed {
        return Ok(lines(&format!("{stdout}{stderr}"), 6));
    }
    let mut tail = lines(stdout, 12);
    tail.extend(lines(stderr, 6));
    Ok(tail)
}

pub(super) fn run_format(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = std::iter::once(OsString::from("candidate-format")).chain(arguments);
    let request = CandidateRequest::parse_from(arguments);
    match CandidatePlan::validate(
        &request.repo,
        &request.receipt,
        &request.head,
        Some(&request.receipt_digest),
    )
    .and_then(|plan| plan.execute_format(request.timeout_seconds))
    {
        Ok(report) => {
            println!("{report}");
            0
        }
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{PENDING_PARITY_REGRESSION_ID, plan_gate_route};
    use std::collections::BTreeSet;

    fn route(manifest: &GateManifest) -> GatePlan {
        plan_gate_route(
            manifest,
            &GatePlanInput {
                base_revision: "a".repeat(40),
                head_revision: "b".repeat(40),
                stage: "release".into(),
                risk: "low".into(),
                requested_profile: None,
                changed_paths: Vec::new(),
                manifest_digest: Digest::sha256_bytes(REGISTERED_GATES).to_string(),
                contract_path: None,
                contract_digest: None,
                contract_risk: None,
            },
        )
        .expect("plan strict candidate fixture")
    }

    #[test]
    fn candidate_failure_keeps_assertion_even_when_cargo_writes_stderr() {
        let cargo =
            b"compiling\ncompiling\ncompiling\ncompiling\nfinished\nrunning\nerror: test failed\n";
        let tail =
            candidate_capture_tail(b"assertion failed: documentation budgets\n", cargo, false)
                .unwrap();
        assert_eq!(
            tail.first().unwrap(),
            "assertion failed: documentation budgets"
        );
        assert_eq!(tail.last().unwrap(), "error: test failed");
        assert_eq!(tail.len(), 7);
    }

    #[test]
    fn strict_candidate_inventory_keeps_the_precheck_barrier() {
        let manifest = super::super::parse_manifest(REGISTERED_GATES).expect("registered manifest");
        let route = route(&manifest);
        let planned = registered_plan(&manifest, &route).expect("registered candidate plan");
        assert_eq!(planned.len(), manifest.gates.len());
        assert_eq!(
            planned
                .iter()
                .filter(|gate| gate.deferral.is_none())
                .count(),
            18
        );

        assert!(planned.iter().any(|entry| {
            entry.gate.id == PENDING_PARITY_REGRESSION_ID && entry.deferral.is_none()
        }));
        let mut drift = manifest.clone();
        drift
            .gates
            .iter_mut()
            .find(|gate| gate.id == PENDING_PARITY_REGRESSION_ID)
            .expect("registered pending parity gate")
            .command
            .push("unexpected".into());
        assert!(registered_plan(&drift, &route).is_err());

        let mut truncated = manifest.clone();
        let command = &mut truncated
            .gates
            .iter_mut()
            .find(|gate| gate.id == cockpit_verification::gate_plan::MANIFEST_REGRESSION_ID)
            .expect("registered manifest regression")
            .command;
        assert_eq!(command.pop().as_deref(), Some("--test-threads=1"));
        assert!(command.pop().is_some());
        command.push("--test-threads=1".into());
        let error = registered_plan(&truncated, &route)
            .err()
            .expect("reject truncated command");
        assert_eq!(
            error.to_string(),
            "candidate gate ci_manifest_regression differs from the trusted local gate registration"
        );

        let mut downstream = BTreeSet::new();
        for PlannedGate { gate, .. } in &planned {
            if gate.id == "ci_repository_prechecks" {
                assert!(gate.depends_on.is_empty());
            } else {
                assert!(
                    gate.depends_on.iter().any(|id| downstream.contains(id)),
                    "{} lacks a dependency chain through ci_repository_prechecks",
                    gate.id
                );
            }
            downstream.insert(gate.id.clone());
        }
    }
}
