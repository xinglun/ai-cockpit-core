use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

#[path = "hosted_active_availability.rs"]
mod hosted_active_availability;
use hosted_active_availability::{HOSTED_ACTIVE_AVAILABILITY, HostedActiveAvailability};

pub(crate) const COMMAND: &str = "__hosted-runtime-verification";

pub(crate) const BOOTSTRAP_COMMAND: &str = "__hosted-task-authorization-bootstrap";

pub(crate) fn run_blocked_bootstrap(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments: Vec<_> = arguments.collect();
    let reason = if let [repository, contract] = arguments.as_slice() {
        hosted_bootstrap_reason(Path::new(repository), Path::new(contract))
    } else {
        "usage: __hosted-task-authorization-bootstrap <repository> <contract>"
    };
    eprintln!("task_authorization_bootstrap_blocked: {reason}");
    1
}

fn hosted_bootstrap_reason(repository: &Path, contract: &Path) -> &'static str {
    let record = repository.canonicalize().ok().and_then(|repository| {
        let path = crate::local_repository_gates::resolve_repo_file(
            &repository,
            contract,
            "active route Contract",
        )
        .ok()?;
        crate::local_repository_gates::read_json_regular::<Value>(&path, "active route Contract")
            .ok()
    });
    let Some(record) = record else {
        return "active route has no readable Contract policy";
    };
    if !record["governanceProfile"]["taskAuthorization"].is_object() {
        return "Contract has no taskAuthorization policy";
    }
    if !record["requiredRuntimeCapabilities"]
        .as_array()
        .is_some_and(|capabilities| {
            capabilities
                .iter()
                .any(|value| value == "bounded-task-authorization")
        })
    {
        return "Contract does not require bounded task authorization";
    }
    let HostedActiveAvailability::Unavailable(reason) = HOSTED_ACTIVE_AVAILABILITY;
    reason
}

struct Invocation {
    runtime: PathBuf,
    source: PathBuf,
    contract: PathBuf,
    contract_relative: PathBuf,
    artifact: PathBuf,
    caller: Option<PathBuf>,
}

struct Orchestrator {
    invocation: Invocation,
    work_item_id: String,
    runtime_digest: String,
    execution: PathBuf,
    worktree: Option<PathBuf>,
    source_head: String,
    preparation_attempted: bool,
    isolation_state: String,
    preflight_state: String,
    verification_state: String,
    failure_reason: String,
    initial_actions: Value,
    refreshed_actions: Value,
    execution_output: Value,
    execution_cargo_context: Value,
}

struct OutputStatus {
    success: bool,
    code: i32,
}

impl From<ExitStatus> for OutputStatus {
    fn from(status: ExitStatus) -> Self {
        #[cfg(unix)]
        let code = status.code().unwrap_or_else(|| {
            use std::os::unix::process::ExitStatusExt;
            128 + status.signal().unwrap_or(0)
        });
        #[cfg(not(unix))]
        let code = status.code().unwrap_or(1);
        Self {
            success: status.success(),
            code,
        }
    }
}

impl Invocation {
    fn parse(arguments: &[OsString]) -> Result<Self> {
        if arguments.len() != 4 && arguments.len() != 6 {
            bail!(
                "usage: __hosted-runtime-verification <runtime-bin> <repository> <contract> <artifact-dir> [--task-caller <file>]"
            );
        }
        if arguments.len() == 6 && arguments[4] != OsStr::new("--task-caller") {
            bail!(
                "usage: __hosted-runtime-verification <runtime-bin> <repository> <contract> <artifact-dir> [--task-caller <file>]"
            );
        }
        let source = PathBuf::from(&arguments[1])
            .canonicalize()
            .context("resolve source repository")?;
        if !source.is_dir() {
            bail!("source repository is not a directory");
        }
        let resolve = |value: &OsStr| {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                source.join(path)
            }
        };
        let runtime = resolve(&arguments[0])
            .canonicalize()
            .context("resolve candidate Runtime")?;
        let metadata = fs::metadata(&runtime).context("inspect candidate Runtime")?;
        if !metadata.is_file() || !is_executable(&metadata) {
            bail!("candidate Runtime is not executable: {}", runtime.display());
        }
        let contract_input = resolve(&arguments[2]);
        let parent = contract_input
            .parent()
            .context("Work Item Contract has no parent directory")?
            .canonicalize()
            .context("resolve Work Item Contract directory")?;
        let contract = parent.join(
            contract_input
                .file_name()
                .context("Work Item Contract has no filename")?,
        );
        let metadata = fs::symlink_metadata(&contract).context("inspect Work Item Contract")?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            bail!(
                "Work Item Contract is missing or not a regular file: {}",
                contract.display()
            );
        }
        let contract_relative = contract
            .strip_prefix(&source)
            .context("Work Item Contract must be inside the source repository")?
            .to_path_buf();
        let artifact = resolve(&arguments[3]);
        fs::create_dir_all(&artifact).context("create hosted Runtime artifact directory")?;
        let caller = if arguments.len() == 6 {
            Some(resolve(&arguments[5]))
        } else {
            None
        };
        Ok(Self {
            runtime,
            source,
            contract,
            contract_relative,
            artifact,
            caller,
        })
    }
}

impl Orchestrator {
    fn new(invocation: Invocation, work_item_id: String, runtime_digest: String) -> Self {
        let execution = invocation.source.clone();
        Self {
            invocation,
            work_item_id,
            runtime_digest,
            execution,
            worktree: None,
            source_head: String::new(),
            preparation_attempted: false,
            isolation_state: "not_needed_fresh_receipt".to_string(),
            preflight_state: "not_started".to_string(),
            verification_state: "not_started".to_string(),
            failure_reason: String::new(),
            initial_actions: json!([]),
            refreshed_actions: json!([]),
            execution_output: Value::Null,
            execution_cargo_context: Value::Null,
        }
    }

    fn artifact(&self, name: &str) -> PathBuf {
        self.invocation.artifact.join(name)
    }

    fn status_path(&self, name: &str) -> PathBuf {
        self.artifact(&format!("hosted-runtime-status-{name}.json"))
    }

    fn status_stderr(&self, name: &str) -> PathBuf {
        self.artifact(&format!("hosted-runtime-status-{name}.stderr"))
    }

    fn run_native(&self, arguments: &[OsString]) -> Result<OutputStatus> {
        let status = Command::new(&self.invocation.runtime)
            .args(arguments)
            .status()
            .context("start candidate Runtime native operation")?;
        Ok(OutputStatus::from(status))
    }

    fn run_command(
        &self,
        operation: &str,
        repository: &Path,
        stdout: &Path,
        stderr: &Path,
        contract: Option<&Path>,
        timeout_seconds: Option<u64>,
    ) -> Result<OutputStatus> {
        let mut arguments = vec![
            OsString::from("__hosted-runtime-command"),
            OsString::from(operation),
            self.invocation.runtime.as_os_str().to_owned(),
            repository.as_os_str().to_owned(),
            OsString::from(&self.work_item_id),
            stdout.as_os_str().to_owned(),
            stderr.as_os_str().to_owned(),
        ];
        if let Some(contract) = contract {
            arguments.extend([
                OsString::from("--contract"),
                contract.as_os_str().to_owned(),
            ]);
        }
        if matches!(operation, "preflight" | "verify")
            && let Some(caller) = &self.invocation.caller
        {
            arguments.extend([
                OsString::from("--task-caller"),
                caller.as_os_str().to_owned(),
            ]);
        }
        if let Some(seconds) = timeout_seconds {
            arguments.extend([
                OsString::from("--timeout-seconds"),
                OsString::from(seconds.to_string()),
            ]);
        }
        self.run_native(&arguments)
    }

    fn query_status(&self, repository: &Path, name: &str) -> Result<OutputStatus> {
        self.run_command(
            "status",
            repository,
            &self.status_path(name),
            &self.status_stderr(name),
            None,
            None,
        )
    }

    fn query_validation(&self, repository: &Path, name: &str) -> Result<OutputStatus> {
        self.run_command(
            "validate",
            repository,
            &self.artifact(&format!("hosted-runtime-validation-{name}.json")),
            &self.artifact(&format!("hosted-runtime-validation-{name}.stderr")),
            None,
            None,
        )
    }

    fn read_json(path: &Path) -> Result<Value> {
        Self::read_json_with_status_shape(path, false)
    }

    fn read_json_with_status_shape(
        path: &Path,
        reject_duplicate_status_fields: bool,
    ) -> Result<Value> {
        let metadata = fs::symlink_metadata(path)
            .with_context(|| format!("inspect JSON artifact {}", path.display()))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            bail!("JSON artifact is not a regular file: {}", path.display());
        }
        let bytes =
            fs::read(path).with_context(|| format!("read JSON artifact {}", path.display()))?;
        if reject_duplicate_status_fields {
            cockpit_protocol::strict_json::reject_duplicate_json_keys(&bytes)
                .map_err(|error| anyhow::anyhow!("ambiguous Work Item status artifact: {error}"))?;
        }
        let value: Value = serde_json::from_slice(&bytes)
            .with_context(|| format!("parse JSON artifact {}", path.display()))?;
        if !value.is_object() {
            bail!("JSON artifact is not an object: {}", path.display());
        }
        Ok(value)
    }

    fn valid_status(&self, path: &Path) -> Result<Value> {
        let value = Self::read_json_with_status_shape(path, true)?;
        if crate::managed_verification::managed_status_decision_for_value(
            &value,
            &self.work_item_id,
        ) == crate::managed_verification::ManagedStatusDecision::Invalid
        {
            bail!("candidate Runtime returned an invalid Work Item status projection");
        }
        Ok(value)
    }

    fn status_allows(status: &Value, action: &str) -> bool {
        status["safeActions"]
            .as_array()
            .is_some_and(|actions| actions.iter().any(|value| value == action))
    }

    fn stop_for_prepared_retry_hold(&mut self, status: &Value) -> bool {
        if crate::managed_verification::managed_status_decision_for_value(
            status,
            &self.work_item_id,
        ) != crate::managed_verification::ManagedStatusDecision::Held
        {
            return false;
        }
        self.failure_reason = cockpit_protocol::PREPARED_START_RETRY_HOLD_BLOCKER.into();
        self.verification_state = "held".into();
        let _ = self.report();
        eprintln!(
            "Prepared start is paused; resolve the reported blocker before explicitly retrying this Work Item"
        );
        true
    }

    fn report(&self) -> Result<OutputStatus> {
        let arguments = vec![
            OsString::from("__hosted-runtime-artifacts"),
            OsString::from("report"),
            self.artifact("hosted-runtime-orchestration.json")
                .into_os_string(),
            self.artifact("hosted-runtime-verification.json")
                .into_os_string(),
            OsString::from(&self.work_item_id),
            OsString::from(&self.runtime_digest),
            self.execution.as_os_str().to_owned(),
            OsString::from(&self.preflight_state),
            OsString::from(&self.verification_state),
            OsString::from(&self.failure_reason),
            OsString::from(serde_json::to_string(&self.initial_actions)?),
            OsString::from(serde_json::to_string(&self.refreshed_actions)?),
            OsString::from(serde_json::to_string(&self.execution_output)?),
        ];
        self.run_native(&arguments)
    }

    fn prepare(&mut self) -> Result<bool> {
        self.isolation_state = "preparing".to_string();
        self.preparation_attempted = true;
        let output_path = self.artifact("hosted-runtime-worktree-prepare.json");
        let stderr_path = self.artifact("hosted-runtime-worktree-prepare.stderr");
        let arguments = [
            OsString::from("__hosted-worktree-prepare"),
            self.invocation.source.as_os_str().to_owned(),
            self.artifact("hosted-runtime-worktree-cleanup.json")
                .into_os_string(),
            self.artifact("hosted-runtime-worktree-create.log")
                .into_os_string(),
        ];
        let stdout =
            File::create(&output_path).context("create hosted worktree preparation output")?;
        let stderr =
            File::create(&stderr_path).context("create hosted worktree preparation stderr")?;
        let status = Command::new(&self.invocation.runtime)
            .args(arguments)
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .status()
            .context("start hosted worktree preparation")?;
        if !status.success() {
            self.isolation_state = fs::read(&output_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|value| value["state"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "failed".to_string());
            print_file_to_stderr(&stderr_path);
            print_file_to_stderr(&self.artifact("hosted-runtime-worktree-create.log"));
            return Ok(false);
        }
        let prepared = Self::read_json(&output_path)?;
        if prepared["state"] != "created"
            || !nonblank(prepared["isolatedRepository"].as_str())
            || !nonblank(prepared["sourceHead"].as_str())
        {
            self.isolation_state = "failed".to_string();
            eprintln!("native hosted worktree preparation returned an invalid receipt");
            return Ok(false);
        }
        let worktree = PathBuf::from(prepared["isolatedRepository"].as_str().unwrap());
        self.source_head = prepared["sourceHead"].as_str().unwrap().to_string();
        self.worktree = Some(worktree.clone());
        self.execution = worktree;
        self.isolation_state = "created".to_string();
        if !self
            .query_status(&self.execution.clone(), "before")?
            .success
        {
            self.failure_reason = "isolated_initial_status_query_failed".to_string();
            eprintln!("candidate Runtime status query failed in the isolated worktree");
            return Ok(false);
        }
        match self.valid_status(&self.status_path("before")) {
            Ok(status) => self.initial_actions = status["safeActions"].clone(),
            Err(_) => {
                self.failure_reason =
                    "isolated_initial_status_identity_or_shape_invalid".to_string();
                eprintln!(
                    "candidate Runtime returned an invalid isolated Work Item status projection"
                );
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn run_flow(&mut self) -> i32 {
        let contract: Value = match fs::read(&self.invocation.contract)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        {
            Some(value) => value,
            None => {
                eprintln!("could not read or parse Work Item Contract");
                return 2;
            }
        };
        if !self
            .work_item_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "work_item_id_path_invalid".to_string();
            eprintln!("Work Item ID is unsafe for the canonical evidence path");
            return 1;
        }
        if self
            .invocation
            .caller
            .as_ref()
            .is_some_and(|caller| !valid_caller(caller))
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "task_caller_invalid".to_string();
            eprintln!(
                "explicit task caller must be a readable regular JSON file with the exact schemaVersion/actor/authoritySource/assurance fields"
            );
            return 1;
        }
        if !self
            .query_status(&self.invocation.source.clone(), "source")
            .is_ok_and(|status| status.success)
        {
            self.failure_reason = "initial_status_query_failed".to_string();
            let _ = self.report();
            eprintln!(
                "candidate Runtime status query failed; see {}",
                self.status_stderr("before").display()
            );
            return 1;
        }
        let source_status = match self.valid_status(&self.status_path("source")) {
            Ok(status) => status,
            Err(_) => {
                self.failure_reason = "initial_status_identity_or_shape_invalid".to_string();
                let _ = self.report();
                eprintln!("candidate Runtime returned an invalid Work Item status projection");
                return 1;
            }
        };
        self.initial_actions = source_status["safeActions"].clone();
        if self.stop_for_prepared_retry_hold(&source_status) {
            return 1;
        }
        if !self
            .query_validation(&self.invocation.source.clone(), "before")
            .is_ok_and(|status| status.success)
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "initial_validation_query_failed".to_string();
            let _ = self.report();
            eprintln!(
                "candidate Runtime Work Item validation query failed; see {}",
                self.artifact("hosted-runtime-validation-before.stderr")
                    .display()
            );
            return 1;
        }
        if !valid_validation(
            &self.artifact("hosted-runtime-validation-before.json"),
            &self.invocation.contract,
        )
        .unwrap_or(false)
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "validation_report_invalid".to_string();
            let _ = self.report();
            eprintln!("candidate Runtime returned an invalid Work Item validation report");
            return 1;
        }

        let mut exit_code = 0;
        if status_is_fresh(&source_status) {
            self.preflight_state = "not_required_existing_fresh_receipt".to_string();
            self.refreshed_actions = self.initial_actions.clone();
            let formal = self
                .invocation
                .source
                .join(".ai/evidence")
                .join(format!("{}.verification.json", self.work_item_id));
            if !safe_receipt_path(&self.invocation.source, &formal) {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "existing_fresh_receipt_missing_or_unsafe".to_string();
                exit_code = 1;
            } else {
                match Self::read_json(&formal) {
                    Ok(receipt)
                        if valid_existing_receipt(
                            &receipt,
                            &self.work_item_id,
                            &self.runtime_digest,
                            &source_status,
                        ) =>
                    {
                        if self.archive(&formal).is_ok_and(|status| status.success) {
                            self.verification_state = "reused".to_string();
                        } else {
                            self.verification_state = "invalidated".to_string();
                            self.failure_reason =
                                "formal_verification_evidence_copy_failed".to_string();
                            exit_code = 1;
                        }
                    }
                    _ => {
                        self.verification_state = "invalidated".to_string();
                        self.failure_reason =
                            "existing_fresh_receipt_identity_mismatch".to_string();
                        exit_code = 1;
                    }
                }
            }
        } else {
            if self.invocation.caller.is_none()
                && contract["governanceProfile"]["taskAuthorization"].is_object()
            {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "task_caller_required".to_string();
                let _ = self.report();
                eprintln!(
                    "task-authorized Work Item verification requires an explicit --task-caller file"
                );
                return 1;
            }
            if !matches!(self.prepare(), Ok(true)) {
                if self.failure_reason.is_empty() {
                    self.failure_reason = "isolated_worktree_preparation_failed".to_string();
                }
                self.verification_state = "failed".to_string();
                let _ = self.report();
                return 1;
            }
            let execution_contract = self.execution.join(&self.invocation.contract_relative);
            let before_path = self.status_path("before");
            let before = self.valid_status(&before_path).unwrap_or(Value::Null);
            if self.stop_for_prepared_retry_hold(&before) {
                return 1;
            }
            if Self::status_allows(&before, "run_preflight") {
                self.preflight_state = "admitted".to_string();
                let preflight = self
                    .run_command(
                        "preflight",
                        &self.execution.clone(),
                        &self.artifact("hosted-runtime-preflight.json"),
                        &self.artifact("hosted-runtime-preflight.stderr"),
                        Some(&execution_contract),
                        None,
                    )
                    .map(|status| status.code)
                    .unwrap_or(1);
                if preflight != 0 {
                    self.preflight_state = "failed".to_string();
                    self.failure_reason = "preflight_failed".to_string();
                    if self
                        .query_status(&self.execution.clone(), "after")
                        .is_ok_and(|status| status.success)
                    {
                        self.refreshed_actions = Self::read_json(&self.status_path("after"))
                            .ok()
                            .map(|status| status["safeActions"].clone())
                            .filter(Value::is_array)
                            .unwrap_or_else(|| json!([]));
                    }
                    let _ = self.report();
                    eprintln!("candidate Runtime preflight failed with exit {preflight}");
                    return preflight;
                }
                self.preflight_state = "passed".to_string();
            } else if Self::status_allows(&before, "run_verification") {
                self.preflight_state = "not_admitted_and_not_required".to_string();
            } else {
                self.failure_reason = "no_admitted_preflight_or_verification_action".to_string();
                let _ = self.report();
                eprintln!("candidate Runtime admits neither run_preflight nor run_verification");
                return 1;
            }
            if !self
                .query_status(&self.execution.clone(), "after")
                .is_ok_and(|status| status.success)
            {
                self.failure_reason = "refreshed_status_query_failed".to_string();
                let _ = self.report();
                eprintln!(
                    "candidate Runtime status refresh failed; see {}",
                    self.status_stderr("after").display()
                );
                return 1;
            }
            let status_after = match self.valid_status(&self.status_path("after")) {
                Ok(status) => status,
                Err(_) => {
                    self.failure_reason = "refreshed_status_identity_or_shape_invalid".to_string();
                    let _ = self.report();
                    eprintln!(
                        "candidate Runtime returned an invalid refreshed Work Item status projection"
                    );
                    return 1;
                }
            };
            self.refreshed_actions = status_after["safeActions"].clone();
            if self.stop_for_prepared_retry_hold(&status_after) {
                return 1;
            }
            if !Self::status_allows(&status_after, "run_verification") {
                self.failure_reason = "run_verification_not_admitted_after_refresh".to_string();
                let _ = self.report();
                eprintln!(
                    "candidate Runtime no longer admits run_verification after status refresh"
                );
                return 1;
            }
            if !self
                .query_validation(&self.execution.clone(), "after")
                .is_ok_and(|status| status.success)
            {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "validation_query_failed".to_string();
                let _ = self.report();
                eprintln!(
                    "candidate Runtime Work Item validation refresh failed; see {}",
                    self.artifact("hosted-runtime-validation-after.stderr")
                        .display()
                );
                return 1;
            }
            if !valid_validation(
                &self.artifact("hosted-runtime-validation-after.json"),
                &execution_contract,
            )
            .unwrap_or(false)
            {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "validation_report_invalid".to_string();
                let _ = self.report();
                eprintln!(
                    "candidate Runtime returned an invalid refreshed Work Item validation report"
                );
                return 1;
            }
            if !self.run_prechecks() {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "repository_prechecks_failed".to_string();
                let _ = self.report();
                print_file_to_stderr(&self.artifact("hosted-runtime-prechecks.log"));
                return 1;
            }
            let timeout = match verification_timeout(&execution_contract) {
                Ok(timeout) => timeout,
                Err(()) => {
                    self.verification_state = "invalidated".to_string();
                    self.failure_reason = "verification_timeout_request_invalid".to_string();
                    let _ = self.report();
                    return 1;
                }
            };
            self.execution_cargo_context =
                crate::workspace_package_runner::capture_hosted_cargo_context(
                    &self.execution,
                    &self.invocation.source,
                );
            let verify = self
                .run_command(
                    "verify",
                    &self.execution.clone(),
                    &self.artifact("hosted-runtime-execution.json"),
                    &self.artifact("hosted-runtime-verification.stderr"),
                    None,
                    timeout,
                )
                .map(|status| status.code)
                .unwrap_or(1);
            if verify != 0 {
                self.verification_state = "failed".to_string();
                self.failure_reason = "verification_failed".to_string();
                exit_code = verify;
            } else if !self.verify_new_receipt() {
                exit_code = 1;
            }
        }
        let final_digest = match file_digest(&self.invocation.runtime) {
            Ok(value) => value,
            Err(_) => {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "candidate_runtime_digest_failed".to_string();
                return 1;
            }
        };
        if final_digest != self.runtime_digest {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "candidate_runtime_changed_during_verification".to_string();
            exit_code = 1;
        }
        if self.verification_state == "passed" {
            let final_context = crate::workspace_package_runner::capture_hosted_cargo_context(
                &self.execution,
                &self.invocation.source,
            );
            let context = if final_context == self.execution_cargo_context {
                self.execution_cargo_context.clone()
            } else {
                Value::Null
            };
            match self.seal(context) {
                Ok(seal) => self.execution_output = seal,
                Err(_) => {
                    self.verification_state = "invalidated".to_string();
                    self.failure_reason = "execution_output_binding_invalid".to_string();
                    exit_code = 1;
                }
            }
        }
        let _ = self.report();
        exit_code
    }

    fn run_prechecks(&self) -> bool {
        let Ok(log) = File::create(self.artifact("hosted-runtime-prechecks.log")) else {
            return false;
        };
        let Ok(stderr) = log.try_clone() else {
            return false;
        };
        Command::new("cargo")
            .args([
                "run",
                "--locked",
                "--offline",
                "--quiet",
                "--manifest-path",
                "tests/ci/repository-prechecks/Cargo.toml",
                "--",
                "--repo",
            ])
            .arg(&self.execution)
            .current_dir(&self.invocation.source)
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(stderr))
            .status()
            .is_ok_and(|status| status.success())
    }

    fn verify_new_receipt(&mut self) -> bool {
        let formal = self
            .execution
            .join(".ai/evidence")
            .join(format!("{}.verification.json", self.work_item_id));
        if !safe_receipt_path(&self.invocation.source, &formal) {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "formal_verification_evidence_missing_or_unsafe".to_string();
            return false;
        }
        let receipt = match Self::read_json(&formal) {
            Ok(value) if valid_new_receipt(&value, &self.work_item_id, &self.runtime_digest) => {
                value
            }
            _ => {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "formal_verification_evidence_identity_mismatch".to_string();
                return false;
            }
        };
        if !self
            .query_status(&self.execution.clone(), "verified")
            .is_ok_and(|status| status.success)
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "post_verification_status_query_failed".to_string();
            return false;
        }
        let status = match self.valid_status(&self.status_path("verified")) {
            Ok(status) => status,
            Err(_) => {
                self.verification_state = "invalidated".to_string();
                self.failure_reason = "post_verification_status_mismatch".to_string();
                return false;
            }
        };
        if status["verification"] != "verified"
            || status["evidenceFreshness"]["state"] != "fresh"
            || status["sourceDigests"]["contract"] != receipt["contractDigest"]
            || status["sourceDigests"]["repositorySnapshot"] != receipt["repositorySnapshotDigest"]
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "post_verification_status_mismatch".to_string();
            return false;
        }
        if !self
            .sync(&formal, &self.status_path("verified"))
            .is_ok_and(|status| status.success)
        {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "workspace_formal_verification_sync_failed".to_string();
            return false;
        }
        if self.archive(&formal).is_err() {
            self.verification_state = "invalidated".to_string();
            self.failure_reason = "formal_verification_evidence_copy_failed".to_string();
            return false;
        }
        self.verification_state = "passed".to_string();
        true
    }

    fn sync(&self, formal: &Path, verified: &Path) -> Result<OutputStatus> {
        let arguments = vec![
            OsString::from("__hosted-runtime-artifacts"),
            OsString::from("sync"),
            self.invocation.runtime.as_os_str().to_owned(),
            self.invocation.source.as_os_str().to_owned(),
            self.execution.as_os_str().to_owned(),
            formal.as_os_str().to_owned(),
            verified.as_os_str().to_owned(),
            self.status_path("source").into_os_string(),
            OsString::from(&self.work_item_id),
            OsString::from(&self.runtime_digest),
            self.status_path("workspace").into_os_string(),
            self.artifact("hosted-runtime-status-workspace.stderr")
                .into_os_string(),
        ];
        self.run_native(&arguments)
    }

    fn archive(&self, formal: &Path) -> Result<OutputStatus> {
        self.run_native(&[
            OsString::from("__hosted-runtime-artifacts"),
            OsString::from("archive"),
            formal.as_os_str().to_owned(),
            self.artifact("hosted-runtime-verification.json")
                .into_os_string(),
        ])
    }

    fn seal(&self, cargo_context: Value) -> Result<Value> {
        let output = Command::new(&self.invocation.runtime)
            .args([
                OsString::from("__hosted-runtime-artifacts"),
                OsString::from("seal"),
                self.artifact("hosted-runtime-execution.json")
                    .into_os_string(),
                self.artifact("hosted-runtime-verification.json")
                    .into_os_string(),
                OsString::from(&self.source_head),
                OsString::from(serde_json::to_string(&cargo_context)?),
            ])
            .output()
            .context("start hosted Runtime output seal")?;
        if !output.status.success() {
            bail!("hosted Runtime output seal failed");
        }
        serde_json::from_slice(&output.stdout).context("parse hosted Runtime output seal")
    }

    fn cleanup(&self, command_status: i32) -> i32 {
        let cleanup_record = self.artifact("hosted-runtime-worktree-cleanup.json");
        let defer = std::env::var("AI_COCKPIT_DEFER_WORKTREE_CLEANUP").as_deref() == Ok("true")
            && command_status == 0
            && self.verification_state == "passed"
            && self.worktree.is_some();
        if defer && self.cleanup_command(true) {
            return command_status;
        }
        let mut cleanup_status = 0;
        if defer {
            cleanup_status = 1;
        }
        let native_cleanup = self.preparation_attempted || defer;
        if !native_cleanup {
            let cleanup_state = if self.worktree.is_none() {
                self.isolation_state.as_str()
            } else {
                "removed"
            };
            let isolated = self.worktree.as_ref().and_then(|path| path.to_str());
            let value = json!({
                "schemaVersion":1,
                "state":cleanup_state,
                "sourceRepository":self.invocation.source,
                "isolatedRepository":isolated,
                "cleanupExitCode":0,
            });
            if fs::symlink_metadata(&cleanup_record)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
                || fs::write(
                    cleanup_record,
                    serde_json::to_vec_pretty(&value).unwrap_or_default(),
                )
                .is_err()
            {
                cleanup_status = 1;
            }
        }
        if native_cleanup && !self.cleanup_command(false) {
            cleanup_status = 1;
        }
        if cleanup_status != 0 {
            eprintln!(
                "failed to clean hosted Runtime worktree (exit {cleanup_status}): {}",
                self.worktree
                    .as_ref()
                    .map_or_else(String::new, |path| path.display().to_string())
            );
            1
        } else {
            command_status
        }
    }

    fn cleanup_command(&self, defer: bool) -> bool {
        let mut args = vec![OsString::from("__hosted-worktree-cleanup")];
        if defer {
            args.push(OsString::from("--defer"));
        }
        args.extend([
            self.invocation.source.as_os_str().to_owned(),
            self.artifact("hosted-runtime-worktree-cleanup.json")
                .into_os_string(),
        ]);
        self.run_native(&args).is_ok_and(|status| status.success)
    }
}

fn valid_validation(path: &Path, contract_path: &Path) -> Result<bool> {
    let report = Orchestrator::read_json(path)?;
    let contract = Orchestrator::read_json(contract_path)?;
    if !report["state"].is_string()
        || !report["unknowns"].is_array()
        || !report["findings"].is_array()
        || !report["unknowns"]
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))
        || !report["findings"].as_array().is_some_and(|items| {
            items.iter().all(|finding| {
                finding.is_object()
                    && finding["code"].is_string()
                    && finding["severity"].is_string()
            })
        })
    {
        return Ok(false);
    }
    let findings = report["findings"].as_array().unwrap();
    if findings.iter().all(|item| item["severity"] != "error") {
        return Ok(true);
    }
    let errors = findings
        .iter()
        .filter(|item| item["severity"] == "error")
        .collect::<Vec<_>>();
    let unknowns = report["unknowns"].as_array().unwrap();
    let coverage = contract["scenarioCoverage"].as_array();
    if report["state"] != "blocked"
        || report["scenarioCoverage"] != "blocked"
        || !coverage.is_some_and(|items| items.iter().all(Value::is_object))
        || errors.is_empty()
        || errors.iter().any(|item| {
            item["code"] != "required_scenario_unverified" || !nonblank(item["message"].as_str())
        })
        || unknowns.iter().any(|item| {
            !item
                .as_str()
                .is_some_and(|s| s.starts_with("required_scenario_unverified:"))
        })
    {
        return Ok(false);
    }
    let planned = coverage
        .unwrap()
        .iter()
        .filter(|item| item["required"] == true && item["status"] == "unverified")
        .collect::<Vec<_>>();
    let mut names = Vec::new();
    for item in planned {
        let scenario = item["scenario"].as_str();
        let expected = item
            .get("expected")
            .or_else(|| item.get("expectedResult"))
            .and_then(Value::as_str);
        if !nonblank(scenario)
            || !nonblank(expected)
            || !nonblank(item["verificationPlan"].as_str())
        {
            return Ok(false);
        }
        names.push(scenario.unwrap().to_string());
    }
    let mut reported = unknowns
        .iter()
        .filter_map(Value::as_str)
        .map(|s| {
            s.trim_start_matches("required_scenario_unverified:")
                .to_string()
        })
        .collect::<Vec<_>>();
    let mut messages = errors
        .iter()
        .filter_map(|item| item["message"].as_str())
        .map(str::to_string)
        .collect::<Vec<_>>();
    names.sort();
    reported.sort();
    messages.sort();
    let unique = reported.windows(2).all(|pair| pair[0] != pair[1]);
    let mut expected_messages = names
        .iter()
        .map(|name| format!("required scenario {name} is unverified"))
        .collect::<Vec<_>>();
    expected_messages.sort();
    Ok(!names.is_empty()
        && names.len() == errors.len()
        && names == reported
        && unique
        && messages == expected_messages)
}

fn valid_new_receipt(formal: &Value, work_item_id: &str, runtime_digest: &str) -> bool {
    let receipt = &formal["receipt"];
    formal["workItemId"] == work_item_id
        && formal["passed"] == true
        && formal["runtimeDigest"] == runtime_digest
        && nonblank(formal["runtimeVersion"].as_str())
        && valid_digest(&formal["contractDigest"])
        && valid_digest(&formal["repositoryId"])
        && valid_digest(&formal["repositorySnapshotDigest"])
        && receipt.is_object()
        && receipt["workItemId"] == work_item_id
        && receipt["passed"] == true
        && receipt["runtimeDigest"] == runtime_digest
        && receipt["runtimeVersion"] == formal["runtimeVersion"]
        && receipt["repositoryId"] == formal["repositoryId"]
        && receipt["planReceipt"]["repositorySnapshotDigest"] == formal["repositorySnapshotDigest"]
}

fn valid_existing_receipt(
    formal: &Value,
    work_item_id: &str,
    runtime_digest: &str,
    status: &Value,
) -> bool {
    let receipt = &formal["receipt"];
    let plan = &receipt["planReceipt"];
    let Some(results) = receipt["results"].as_array() else {
        return false;
    };
    let ids = results
        .iter()
        .filter_map(|item| item["nodeId"].as_str())
        .collect::<Vec<_>>();
    let mut unique_ids = ids.clone();
    unique_ids.sort_unstable();
    unique_ids.dedup();
    let mut plan_ids = plan["executedNodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    plan_ids.extend(plan["reusedNodes"].as_array().cloned().unwrap_or_default());
    plan_ids.sort_by_key(Value::to_string);
    let mut result_ids = ids
        .iter()
        .map(|id| Value::String((*id).to_string()))
        .collect::<Vec<_>>();
    result_ids.sort_by_key(Value::to_string);
    formal["workItemId"] == work_item_id
        && formal["passed"] == true
        && formal["runtimeDigest"] == runtime_digest
        && nonblank(formal["runtimeVersion"].as_str())
        && valid_digest(&formal["contractDigest"])
        && valid_digest(&formal["repositoryId"])
        && valid_digest(&formal["repositorySnapshotDigest"])
        && formal["repositoryId"] == status["repositoryId"]
        && formal["contractDigest"] == status["sourceDigests"]["contract"]
        && formal["repositorySnapshotDigest"] == status["sourceDigests"]["repositorySnapshot"]
        && receipt.is_object()
        && receipt["workItemId"] == work_item_id
        && receipt["passed"] == true
        && receipt["runtimeDigest"] == runtime_digest
        && receipt["runtimeVersion"] == formal["runtimeVersion"]
        && receipt["repositoryId"] == formal["repositoryId"]
        && !results.is_empty()
        && receipt["nodesPlanned"].as_u64() == Some(results.len() as u64)
        && receipt["nodesExecuted"]
            .as_u64()
            .unwrap_or(u64::MAX)
            .saturating_add(receipt["nodesReused"].as_u64().unwrap_or(u64::MAX))
            == results.len() as u64
        && results
            .iter()
            .all(|item| item["passed"] == true && nonblank(item["nodeId"].as_str()))
        && unique_ids.len() == ids.len()
        && plan.is_object()
        && plan["workItemId"] == work_item_id
        && plan["repositoryId"] == formal["repositoryId"]
        && plan["baseRevision"] == status["baseCommit"]
        && plan["stage"] == "task"
        && plan["repositorySnapshotDigest"] == formal["repositorySnapshotDigest"]
        && plan["executedNodes"].is_array()
        && plan["reusedNodes"].is_array()
        && plan_ids == result_ids
        && plan["coverageManifest"]["nodeIds"]
            .as_array()
            .is_some_and(|nodes| {
                !nodes.is_empty()
                    && nodes
                        .iter()
                        .all(|node| ids.contains(&node.as_str().unwrap_or_default()))
            })
}

fn verification_timeout(contract_path: &Path) -> std::result::Result<Option<u64>, ()> {
    let contract: Value =
        serde_json::from_slice(&fs::read(contract_path).map_err(|_| ())?).map_err(|_| ())?;
    let Some(policy) = contract
        .get("governancePolicy")
        .filter(|value| !value.is_null())
    else {
        return Ok(None);
    };
    let rules = policy["rules"].as_array().ok_or(())?;
    let operation = cockpit_repository::verification_operation_for_contract_fields(
        contract["operation"].as_str(),
        contract["risk"].as_str().unwrap_or_default(),
    );
    let requirement = rules
        .iter()
        .find(|rule| rule["operation"] == operation)
        .map(|rule| &rule["verificationRequirement"]);
    match requirement.and_then(|value| value.get("maxTimeoutSeconds")) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .filter(|value| *value > 0)
            .map(Some)
            .ok_or(()),
        Some(_) => Err(()),
    }
}

fn safe_receipt_path(root: &Path, formal: &Path) -> bool {
    for component in [
        root.join(".ai"),
        root.join(".ai/evidence"),
        formal.to_path_buf(),
    ] {
        let Ok(metadata) = fs::symlink_metadata(&component) else {
            return false;
        };
        if metadata.file_type().is_symlink() {
            return false;
        }
        if component == formal && !metadata.is_file() || component != formal && !metadata.is_dir() {
            return false;
        }
    }
    true
}

fn valid_caller(path: &Path) -> bool {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return false;
    };
    let Some(object) = value.as_object() else {
        return false;
    };
    let mut keys = object.keys().map(String::as_str).collect::<Vec<_>>();
    keys.sort_unstable();
    keys == ["actor", "assurance", "authoritySource", "schemaVersion"]
        && value["schemaVersion"] == 1
        && value["actor"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
        && value["authoritySource"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
        && value["assurance"] == "self_declared"
}

fn status_is_fresh(status: &Value) -> bool {
    status["verification"] == "verified" && status["evidenceFreshness"]["state"] == "fresh"
}

fn valid_digest(value: &Value) -> bool {
    value.as_str().is_some_and(cockpit_core::Digest::is_valid)
}

fn file_digest(path: &Path) -> Result<String> {
    let bytes =
        fs::read(path).with_context(|| format!("read candidate Runtime {}", path.display()))?;
    Ok(format!("sha256:{}", hex::encode(Sha256::digest(bytes))))
}

fn nonblank(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.trim().is_empty())
}

fn is_executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

fn print_file_to_stderr(path: &Path) {
    if let Ok(bytes) = fs::read(path)
        && !bytes.is_empty()
    {
        eprint!("{}", String::from_utf8_lossy(&bytes));
    }
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = arguments.collect::<Vec<_>>();
    let invocation = match Invocation::parse(&arguments) {
        Ok(invocation) => invocation,
        Err(error) => {
            eprintln!("{error:#}");
            return 2;
        }
    };
    let contract: Value = match fs::read(&invocation.contract)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        Some(value) => value,
        None => {
            eprintln!("could not read or parse Work Item Contract");
            return 2;
        }
    };
    let Some(work_item_id) = contract["workItemId"]
        .as_str()
        .filter(|value| !value.is_empty())
    else {
        eprintln!("Contract does not declare a Work Item ID");
        return 2;
    };
    let runtime_digest = match file_digest(&invocation.runtime) {
        Ok(digest) => digest,
        Err(error) => {
            eprintln!("{error:#}");
            return 2;
        }
    };
    if fs::write(
        invocation.artifact.join("hosted-runtime-verification.json"),
        [],
    )
    .is_err()
    {
        eprintln!("could not initialize formal verification receipt output");
        return 2;
    }
    let mut orchestrator = Orchestrator::new(invocation, work_item_id.to_string(), runtime_digest);
    let status = orchestrator.run_flow();
    let status = orchestrator.cleanup(status);
    if orchestrator.report().is_err() {
        eprintln!("could not write hosted Runtime orchestration report");
    }
    status
}
