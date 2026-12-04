use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};
use thiserror::Error;

use crate::staged_attempt_validation::{file_sha256, prefixed_digest};

use super::{
    RuntimeEnvironment, Step, append_step, command_for_executable, exit_code, host_executable_name,
    isolate_environment,
};

const LIFECYCLE: &str = "release-adopter-lifecycle";
const FIRST_SMOKE: &str = "first-adopter-smoke";
const PROVIDER: &str = "release-adopter-harness";

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) run_root: PathBuf,
    #[arg(long)]
    pub(crate) output: PathBuf,
    #[arg(long)]
    pub(crate) rustup_home: PathBuf,
    #[arg(long)]
    pub(crate) rustup_toolchain: String,
    #[arg(long)]
    pub(crate) runtime_version: String,
    #[arg(long)]
    pub(crate) runtime_digest: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long, value_enum)]
    pub(crate) mode: Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Mode {
    Candidate,
    Public,
}

enum CaptureMode {
    CandidateSmoke,
    CandidateVerify,
    Direct,
}

#[derive(Debug, Error)]
#[error("{name} failed")]
pub(crate) struct RuntimeFailure {
    name: &'static str,
    pub(crate) code: i32,
}

#[derive(Debug, Error)]
#[error("{operation} exited with status {code}")]
pub(crate) struct ChildFailure {
    operation: &'static str,
    pub(crate) code: i32,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Handoff {
    pub(crate) repository_id: Option<String>,
    pub(crate) lifecycle_base_revision: Option<String>,
    pub(crate) failure_reason: Option<String>,
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    let mut handoff = Handoff::default();
    let status = match prepare_archive(&inputs, &mut handoff) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let code = if let Some(failure) = error.downcast_ref::<RuntimeFailure>() {
                handoff.failure_reason = Some(failure.to_string());
                failure.code
            } else if let Some(failure) = error.downcast_ref::<ChildFailure>() {
                failure.code
            } else {
                eprintln!("adopter acceptance failed: {error:#}");
                handoff.failure_reason = Some(error.to_string());
                1
            };
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
    };
    println!("{}", serde_json::to_string(&handoff)?);
    Ok(status)
}

pub(crate) fn prepare_archive(inputs: &Inputs, handoff: &mut Handoff) -> Result<()> {
    let root = &inputs.run_root;
    ensure!(
        root.is_absolute()
            && root.file_name().is_some_and(|name| {
                name.as_encoded_bytes()
                    .starts_with(b"ai-cockpit-adopter-acceptance.")
            })
            && fs::symlink_metadata(root)?.is_dir(),
        "install acceptance requires the isolated adopter run root"
    );
    let repo = root.join("adopter");
    ensure!(
        fs::symlink_metadata(&repo)?.is_dir() && fs::symlink_metadata(repo.join(".git"))?.is_dir(),
        "install acceptance requires a scaffolded adopter checkout"
    );
    let runtime = super::Inputs {
        run_root: root.to_path_buf(),
        rustup_home: inputs.rustup_home.clone(),
        rustup_toolchain: inputs.rustup_toolchain.clone(),
        step: Step::CandidateSmoke,
        output: Some(inputs.output.clone()),
        runtime_version: Some(inputs.runtime_version.clone()),
        runtime_digest: Some(inputs.runtime_digest.clone()),
    };
    ensure!(
        fs::symlink_metadata(root.join("runtime"))?.is_dir(),
        "invalid adopter isolation directory: runtime"
    );
    let target = cockpit_release::archive::ArchiveTarget::from_rust_target(&inputs.target)?;
    let executable_name = match inputs.mode {
        Mode::Candidate => host_executable_name(),
        Mode::Public => target.executable_name,
    };
    let binary = root.join("runtime").join(executable_name);
    ensure!(
        fs::symlink_metadata(&binary)?.is_file(),
        "pinned Runtime must be a regular file"
    );
    for (directory, evidence) in [
        ("home", "home-before.manifest"),
        ("xdg-config", "xdg-before.manifest"),
        ("tmp", "tmp-before.manifest"),
        ("cargo-home", "cargo-before.manifest"),
    ] {
        ensure!(
            fs::symlink_metadata(root.join(directory))?.is_dir(),
            "invalid adopter isolation directory: {directory}"
        );
        crate::adopter_install_acceptance::checkpoint()?;
        let status = crate::adopter_platform::status(
            crate::isolation_fallback::tree_manifest_command(
                &binary,
                &root.join(directory),
                &root.join(evidence),
            )
            .stdout(Stdio::null()),
        )?;
        if !status.success() {
            return Err(ChildFailure {
                operation: "isolation manifest",
                code: exit_code(status),
            }
            .into());
        }
    }
    let repository_id = match smoke(&runtime, inputs.mode, executable_name) {
        Ok(repository_id) => repository_id,
        Err(error) if inputs.mode == Mode::Candidate && !error.is::<RuntimeFailure>() => {
            return Err(error.context("isolated adopter Runtime smoke checks failed"));
        }
        Err(error) => return Err(error),
    };
    handoff.repository_id = Some(repository_id);
    let partial = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(partial.as_file(), &handoff)?;
    partial.persist_noclobber(root.join("install-handoff.json"))?;
    let context = Lifecycle {
        inputs,
        repo,
        binary,
        executable_name,
        path: env::var_os("PATH").context("PATH is unavailable for isolated Runtime")?,
    };
    context.commit_all("attach adopter governance state")?;
    context.verify_reuse(&runtime)?;
    handoff.lifecycle_base_revision = Some(context.archive_lifecycle()?);
    Ok(())
}

pub(super) fn smoke(inputs: &super::Inputs, mode: Mode, executable_name: &str) -> Result<String> {
    let output = inputs
        .output
        .as_deref()
        .context("candidate smoke requires --output")?;
    let version = inputs
        .runtime_version
        .as_deref()
        .context("candidate smoke requires --runtime-version")?;
    let digest = inputs
        .runtime_digest
        .as_deref()
        .context("candidate smoke requires --runtime-digest")?;
    let root = crate::adopter_platform::canonical_command_path(&inputs.run_root)?;
    let journal = root.join("steps.jsonl");
    ensure!(
        fs::symlink_metadata(&journal)?.is_file(),
        "adopter step log must be a regular file"
    );
    let capture =
        |step: Step, name| run_fixed(inputs, mode, executable_name, &root, output, step, name);

    capture(Step::Attach, "attach.json")?;
    let inspect_path = capture(Step::Inspect, "inspect.json")?;
    let inspect = read_json(&inspect_path)?;
    ensure!(
        inspect["runtimeVersion"] == version && inspect["runtimeDigest"] == digest,
        "inspect Runtime identity does not match downloaded binary"
    );
    append_step(&journal, "inspect-runtime-identity", "passed", None, false)?;
    File::create(root.join("adopter/AGENTS.md"))?;
    capture(Step::ProfileConfirm, "profile-confirm.json")?;
    capture(Step::AgentList, "agent-list.json")?;
    capture(Step::AgentInstall, "agent-install.json")?;
    let doctor = read_json(&capture(Step::AgentDoctor, "agent-doctor.json")?)?;
    let repository_id = doctor["repositoryId"]
        .as_str()
        .filter(|value| !value.is_empty());
    ensure!(
        doctor["state"] == "VERIFIED"
            && repository_id.is_some()
            && match mode {
                Mode::Candidate => doctor["problems"].as_array().is_some_and(Vec::is_empty),
                Mode::Public => has_zero_length(&doctor["problems"]),
            },
        "Agent doctor did not verify the fresh adopter"
    );
    append_step(&journal, "agent-doctor-assertion", "passed", None, false)?;
    Ok(repository_id
        .context("Agent doctor returned no repository identity")?
        .to_owned())
}

fn run_fixed(
    inputs: &super::Inputs,
    mode: Mode,
    executable_name: &str,
    root: &Path,
    output: &Path,
    step: Step,
    name: &'static str,
) -> Result<PathBuf> {
    let mut child = command_for_executable(inputs, step, executable_name)?;
    let capture_mode = match (mode, step) {
        (Mode::Public, _) => {
            child.stdin(Stdio::inherit());
            CaptureMode::Direct
        }
        (Mode::Candidate, Step::VerifyFirst | Step::VerifyReuse) => CaptureMode::CandidateVerify,
        (Mode::Candidate, _) => CaptureMode::CandidateSmoke,
    };
    capture(&mut child, root, output, name, capture_mode)
}

fn capture(
    child: &mut Command,
    root: &Path,
    output: &Path,
    name: &'static str,
    mode: CaptureMode,
) -> Result<PathBuf> {
    crate::adopter_install_acceptance::checkpoint()?;
    let evidence = output.join(name);
    let diagnostic_name = format!("{}.stderr", name.trim_end_matches(".json"));
    let diagnostic = root.join(&diagnostic_name);
    let stdout = File::create(&evidence)?;
    let stderr = File::create(&diagnostic)?;
    let code = match crate::adopter_platform::status(child.stdout(stdout).stderr(stderr)) {
        Ok(status) => exit_code(status),
        Err(error) => {
            let (code, message) = match mode {
                CaptureMode::CandidateSmoke => return Err(error.into()),
                CaptureMode::CandidateVerify => (1, format!("cockpit-release: {error}")),
                CaptureMode::Direct => (
                    spawn_exit_code(&error),
                    format!("env: {}: {error}", Path::new(child.get_program()).display()),
                ),
            };
            let _ = fs::write(&diagnostic, format!("{message}\n"));
            code
        }
    };
    let journal = root.join("steps.jsonl");
    if code != 0 {
        let _ = fs::copy(&diagnostic, output.join(diagnostic_name));
        append_step(
            &journal,
            name,
            "failed",
            Some(&format!("runtime command exited with status {code}")),
            false,
        )?;
        return Err(RuntimeFailure { name, code }.into());
    }
    append_step(&journal, name, "passed", None, false)?;
    Ok(evidence)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FinalizationContext<'a> {
    branch: &'static str,
    worktree: &'a Path,
    base_branch: &'static str,
    base_remote: &'static str,
    provider: &'static str,
    pull_request: String,
}

struct Lifecycle<'a> {
    inputs: &'a Inputs,
    repo: PathBuf,
    binary: PathBuf,
    executable_name: &'static str,
    path: OsString,
}

impl Lifecycle<'_> {
    fn verify_reuse(&self, runtime: &super::Inputs) -> Result<()> {
        let output = &self.inputs.output;
        let root = &self.inputs.run_root;
        self.runtime(
            "first-adopter-smoke.json",
            &["work-item", "new"],
            &["--id", FIRST_SMOKE, "--mode", "code"],
        )?;
        let contract = active_contract(&self.repo, FIRST_SMOKE);
        ensure!(
            contract.is_file(),
            "first-adopter-smoke contract was not created"
        );
        fs::create_dir_all(output.join("work-items"))?;
        fs::copy(
            &contract,
            output.join("work-items/first-adopter-smoke.contract.json"),
        )?;
        let contract = read_json(&contract)?;
        ensure!(
            contract["state"] == "not_ready"
                && contract["intent"] == ""
                && has_zero_length(&contract["scope"])
                && has_zero_length(&contract["acceptanceCriteria"])
                && contract["authority"] == "unknown",
            "first-adopter-smoke was not preserved as not_ready"
        );
        self.mark("first-adopter-smoke-assertion")?;
        self.commit_all("create first adopter Work Item scaffold")?;

        let verify = |step, name| {
            read_json(&run_fixed(
                runtime,
                self.inputs.mode,
                self.executable_name,
                root,
                output,
                step,
                name,
            )?)
        };
        let first = verify(Step::VerifyFirst, "verify-first.json")?;
        ensure!(
            first["passed"] == true
                && has_activity(&first["nodesExecuted"])
                && first["nodesReused"] == 0
                && has_activity(&first["processesSpawned"]),
            "first verification did not execute a process"
        );
        let reused = verify(Step::VerifyReuse, "verify-reuse.json")?;
        ensure!(
            reused["passed"] == true
                && has_activity(&reused["nodesReused"])
                && reused["nodesExecuted"] == 0
                && reused["processesSpawned"] == 0,
            "second verification did not reuse evidence with zero spawns"
        );
        self.mark("reuse-assertion")
    }

    fn archive_lifecycle(&self) -> Result<String> {
        self.git(&["switch", "-q", "-c", LIFECYCLE])?;
        self.runtime(
            "lifecycle-start.json",
            &["start"],
            &[
                "--id", LIFECYCLE,
                "--intent", "Validate the published Runtime against a real adopter change.",
                "--goal", "Demonstrate an auditable Work Item lifecycle using only the pinned public Release binary.",
                "--scope", "src/lib.rs", "--out-of-scope", "target", "--risk", "normal",
                "--authority", "authorized", "--acceptance", "cargo test passes for the adopter change",
                "--required-evidence", "verification",
            ],
        )?;
        let contract = active_contract(&self.repo, LIFECYCLE);
        ensure!(contract.is_file(), "lifecycle contract was not created");
        let record = read_json(&contract)?;
        let base_revision = record["baseRevision"]
            .as_str()
            .filter(|revision| {
                revision.len() == 40
                    && revision
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
            .context("lifecycle Contract base revision is missing or malformed")?;
        self.plan_finalization()?;
        OpenOptions::new()
            .append(true)
            .open(self.repo.join("src/lib.rs"))?
            .write_all(b"\n// release adopter acceptance mutation\n")?;
        self.git(&["add", "src/lib.rs"])?;
        self.git(&["commit", "-qm", "make deterministic adopter change"])?;

        self.runtime(
            "lifecycle-preflight.json",
            &["preflight"],
            &["--contract".as_ref(), contract.as_os_str()],
        )?;
        self.runtime(
            "lifecycle-checkpoint.json",
            &["checkpoint"],
            &["--id", LIFECYCLE],
        )?;
        self.runtime(
            "lifecycle-verify.json",
            &["verify"],
            &["--work-item", LIFECYCLE, "--workers", "1"],
        )?;
        let evidence = self
            .inputs
            .output
            .join("work-items/lifecycle.evidence.json");
        fs::copy(
            self.repo
                .join(format!(".ai/evidence/{LIFECYCLE}.verification.json")),
            &evidence,
        )?;
        let evidence = read_json(&evidence)?;
        ensure!(
            evidence["runtimeVersion"] == self.inputs.runtime_version.as_str()
                && evidence["runtimeDigest"] == self.inputs.runtime_digest.as_str()
                && evidence["passed"] == true,
            "Work Item verification evidence is not bound to the downloaded Runtime"
        );
        self.mark("lifecycle-runtime-identity")?;
        self.runtime("lifecycle-finish.json", &["finish"], &["--id", LIFECYCLE])?;
        self.runtime("lifecycle-archive.json", &["archive"], &["--id", LIFECYCLE])?;
        Ok(base_revision.to_owned())
    }

    fn plan_finalization(&self) -> Result<()> {
        let name = format!("{LIFECYCLE}.finalize-context.json");
        let path = self.inputs.run_root.join(&name);
        let context = FinalizationContext {
            branch: LIFECYCLE,
            worktree: &self.repo,
            base_branch: LIFECYCLE,
            base_remote: "local",
            provider: PROVIDER,
            pull_request: format!("acceptance://{}/{LIFECYCLE}", self.inputs.tag),
        };
        let mut file = File::create(&path)?;
        serde_json::to_writer_pretty(&mut file, &context)?;
        file.write_all(b"\n")?;
        fs::copy(&path, self.inputs.output.join("work-items").join(name))?;
        let plan = read_json(&self.runtime(
            "lifecycle-finalize-plan.json",
            &["work-item", "finalize-plan"],
            &[
                "--id".as_ref(),
                LIFECYCLE.as_ref(),
                "--input".as_ref(),
                path.as_os_str(),
            ],
        )?)?;
        ensure!(
            plan["state"] == "planned" && plan["workItemId"] == LIFECYCLE,
            "lifecycle finalize-plan did not bind the Work Item"
        );
        Ok(())
    }

    fn runtime<S: AsRef<std::ffi::OsStr>>(
        &self,
        name: &'static str,
        operation: &[&str],
        args: &[S],
    ) -> Result<PathBuf> {
        let mut child = self.isolated(&self.binary);
        child
            .args(operation)
            .arg("--repo")
            .arg(&self.repo)
            .args(args);
        capture(
            &mut child,
            &self.inputs.run_root,
            &self.inputs.output,
            name,
            CaptureMode::Direct,
        )
    }

    fn commit_all(&self, subject: &str) -> Result<()> {
        self.git(&["add", "."])?;
        self.git(&["commit", "-qm", subject])
    }

    fn git(&self, args: &[&str]) -> Result<()> {
        crate::adopter_install_acceptance::checkpoint()?;
        let status = crate::adopter_platform::status(
            self.isolated(Path::new("git"))
                .arg("-C")
                .arg(&self.repo)
                .args(args)
                .stdout(Stdio::null()),
        )?;
        if !status.success() {
            return Err(ChildFailure {
                operation: "adopter Git operation",
                code: exit_code(status),
            }
            .into());
        }
        Ok(())
    }

    fn git_text(&self, args: &[&str]) -> Result<String> {
        let output = crate::adopter_platform::output(
            self.isolated(Path::new("git"))
                .arg("-C")
                .arg(&self.repo)
                .args(args),
        )?;
        if !output.status.success() {
            io::stderr().lock().write_all(&output.stderr)?;
            return Err(ChildFailure {
                operation: "adopter Git operation",
                code: exit_code(output.status),
            }
            .into());
        }
        Ok(String::from_utf8(output.stdout)?
            .trim_end_matches(['\r', '\n'])
            .to_owned())
    }

    fn git_command(&self, args: &[&str], paths: &[&Path]) -> Result<()> {
        let status = crate::adopter_platform::status(
            self.isolated(Path::new("git"))
                .args(args)
                .args(paths)
                .stdout(Stdio::null()),
        )?;
        if !status.success() {
            return Err(ChildFailure {
                operation: "adopter Git operation",
                code: exit_code(status),
            }
            .into());
        }
        Ok(())
    }

    fn isolated(&self, program: &Path) -> Command {
        let mut child = Command::new(program);
        let root: &::std::path::Path = &self.inputs.run_root;
        isolate_environment(
            &mut child,
            RuntimeEnvironment {
                home: &root.join("home"),
                xdg_config_home: &root.join("xdg-config"),
                tmpdir: &root.join("tmp"),
                cargo_home: &root.join("cargo-home"),
                cargo_target_dir: &root.join("cargo-home/target"),
                rustup_home: &self.inputs.rustup_home,
                rustup_toolchain: &self.inputs.rustup_toolchain,
                path: &self.path,
            },
        );
        child
    }

    fn mark(&self, name: &str) -> Result<()> {
        append_step(
            &self.inputs.run_root.join("steps.jsonl"),
            name,
            "passed",
            None,
            false,
        )
    }
}

pub(crate) fn complete_archive(inputs: &Inputs, repository: &str, base: &str) -> Result<PathBuf> {
    let root = &inputs.run_root;
    let original = root.join("adopter");
    let control = root.join("adopter-control");
    let target = cockpit_release::archive::ArchiveTarget::from_rust_target(&inputs.target)?;
    let executable_name = match inputs.mode {
        Mode::Candidate => host_executable_name(),
        Mode::Public => target.executable_name,
    };
    let mut lifecycle = Lifecycle {
        inputs,
        repo: original.clone(),
        binary: root.join("runtime").join(executable_name),
        executable_name,
        path: env::var_os("PATH").context("PATH is unavailable for isolated Runtime")?,
    };
    let contract_digest = format!(
        "sha256:{}",
        file_sha256(&original.join(format!(".ai/work-items/archive/{LIFECYCLE}.contract.json")))?
    );
    lifecycle.commit_all("commit adopter lifecycle archive")?;
    let head = lifecycle.git_text(&["rev-parse", "HEAD"])?;
    lifecycle.git_command(&["clone", "-q"], &[original.as_path(), control.as_path()])?;
    lifecycle.repo = control.clone();
    lifecycle.git(&["switch", "-q", "-c", "release-adopter-control"])?;
    crate::adopter_install_acceptance::checkpoint()?;
    crate::adopter_cleanup::remove_install_worktree(root, &original)
        .context("lifecycle worktree removal failed after bounded retries")?;
    lifecycle.git(&["worktree", "prune"])?;
    lifecycle.git(&["branch", "-D", LIFECYCLE])?;
    ensure!(
        matches!(fs::symlink_metadata(&original), Err(error) if error.kind() == io::ErrorKind::NotFound),
        "lifecycle worktree was not removed before close"
    );

    let pull_request = format!("acceptance://{}/{LIFECYCLE}", inputs.tag);
    let receipt = json!({
        "schemaVersion": 1,
        "receiptId": format!("release-adopter-{LIFECYCLE}"),
        "operationId": format!("delete-{LIFECYCLE}"),
        "repositoryId": repository, "workItemId": LIFECYCLE,
        "runtimeVersion": inputs.runtime_version,"runtimeDigest": inputs.runtime_digest, "provider": PROVIDER,
        "pullRequest": {"number":1,"url":pull_request,"headRevision":head,
            "baseBranch":LIFECYCLE,"baseRemote":"local","baseRevision":base,"mergeCommit":head},
        "branch":{"name":LIFECYCLE,"remote":"local","headRevision":head},
        "worktree":{"worktreeId":LIFECYCLE,"path":original,"branch":LIFECYCLE,"headRevision":head},
        "before":{"pullRequest":"merged","branch":"present","worktree":"clean"},
        "after":{"pullRequest":"merged","branch":"deleted","worktree":"removed"},
        "result":{"disposition":"deleted","failureCodes":[],"unknownCodes":[]},
        "actor":"harness:release-adopter","authoritySource":"release-adopter-acceptance",
        "reason":"The isolated adopter lifecycle branch and worktree were removed before close.",
        "timestamp":timestamp(),"contractDigest":contract_digest,
        "resourceContext":{"branch":LIFECYCLE,"worktree":original,"baseBranch":LIFECYCLE,
            "baseRemote":"local","provider":PROVIDER,"pullRequest":pull_request}
    });
    let receipt_name = format!("{LIFECYCLE}.finalize-receipt.json");
    let receipt_path = root.join(&receipt_name);
    crate::adopter_install_acceptance::write_json(&receipt_path, &receipt)?;
    fs::copy(
        &receipt_path,
        inputs.output.join("work-items").join(&receipt_name),
    )?;

    let finalize = read_json(&lifecycle.runtime(
        "lifecycle-finalize.json",
        &["work-item", "finalize"],
        &[
            "--id".as_ref(),
            LIFECYCLE.as_ref(),
            "--input".as_ref(),
            receipt_path.as_os_str(),
        ],
    )?)?;
    ensure!(
        finalize["state"] == "recorded" && finalize["disposition"] == "deleted",
        "lifecycle finalize receipt was not recorded as deleted"
    );
    let verify = read_json(&lifecycle.runtime(
        "lifecycle-finalize-verify.json",
        &["work-item", "finalize-verify"],
        &["--id", LIFECYCLE],
    )?)?;
    ensure!(
        verify["state"] == "verified" && verify["disposition"] == "deleted",
        "lifecycle finalize verification did not pass"
    );
    lifecycle.runtime("lifecycle-close.json", &["close"], &[
        "--id", LIFECYCLE, "--human-decision", "approved", "--actor", "human:release-acceptance",
        "--authority-source", "release-adopter-acceptance", "--reason",
        "Confirm the published Runtime adopter lifecycle after the pinned Release evidence passed.",
        "--evidence-ref", &format!(".ai/evidence/{LIFECYCLE}.verification.json"),
        "--policy-ref", &format!("release-adopter-acceptance:{}", inputs.tag),
        "--decided-at", &timestamp(), "--resume-condition", "none",
    ])?;
    crate::adopter_install_acceptance::checkpoint()?;
    validate_close_decision(inputs, &control, repository)?;
    for kind in ["contract", "outcome", "summary"] {
        let name = format!("{LIFECYCLE}.{kind}.json");
        let evidence = control.join(".ai/work-items/archive").join(&name);
        ensure!(
            evidence.is_file(),
            "missing archived lifecycle evidence: {}",
            evidence.display()
        );
        fs::copy(evidence, inputs.output.join("work-items").join(name))?;
    }
    lifecycle.mark("lifecycle-assertion")?;
    Ok(control)
}

fn validate_close_decision(inputs: &Inputs, control: &Path, repository: &str) -> Result<()> {
    let binding = record_close_decision(&inputs.output, control, repository, LIFECYCLE)?;
    let partial = tempfile::NamedTempFile::new_in(&inputs.run_root)?;
    serde_json::to_writer(partial.as_file(), &binding)?;
    partial.persist_noclobber(inputs.run_root.join("install-close-binding.json"))?;
    Ok(())
}

pub(super) fn record_close_decision(
    output: &Path,
    control: &Path,
    repository: &str,
    work_item: &str,
) -> Result<Value> {
    use sha2::Digest;
    let decision_address = format!(".ai/decisions/{work_item}.close.json");
    let decision_path = control.join(&decision_address);
    ensure!(
        prefixed_digest(repository),
        "adopter repository identity is missing or malformed for close decision binding"
    );
    ensure!(
        fs::symlink_metadata(&decision_path).is_ok_and(|m| m.is_file()),
        "missing or symlinked close decision: {}",
        decision_path.display()
    );
    let decision_bytes = fs::read(&decision_path)?;
    let parse = || -> Result<()> {
        let decision: Value = serde_json::from_slice(&decision_bytes)?;
        let structured = &decision["structuredDecision"];
        ensure!(
            decision["workItemId"] == work_item
                && decision["state"] == "closed"
                && decision["decisionState"] == "confirmed"
                && decision["humanDecision"] == "approved"
                && structured["decision"] == "approved"
                && [
                    "actor",
                    "authoritySource",
                    "reason",
                    "decidedAt",
                    "resumeCondition"
                ]
                .into_iter()
                .all(|key| structured[key].as_str().is_some_and(|v| !v.is_empty()))
                && ["evidenceRefs", "policyRefs"]
                    .into_iter()
                    .all(|key| structured[key].as_array().is_some_and(|v| !v.is_empty())),
            "invalid structured close decision"
        );
        Ok(())
    };
    parse().with_context(|| format!("close decision is incomplete for Work Item {work_item}"))?;
    let artifact = format!("work-items/{work_item}.close.json");
    fs::write(output.join(&artifact), &decision_bytes)?;
    let binding = json!({"schemaVersion":1,"validated":true,"workItemId":work_item,
        "repositoryId":repository,"decisionPath":decision_address,"artifactPath":artifact,
        "decisionDigest":format!("sha256:{}",hex::encode(sha2::Sha256::digest(&decision_bytes)))});
    crate::adopter_install_acceptance::write_json(
        &output.join(format!("work-items/{work_item}.close.binding.json")),
        &binding,
    )?;
    Ok(binding)
}

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn spawn_exit_code(error: &io::Error) -> i32 {
    if error.kind() == io::ErrorKind::NotFound {
        127
    } else {
        126
    }
}

fn active_contract(repo: &Path, id: &str) -> PathBuf {
    repo.join(format!(".ai/work-items/active/{id}.contract.json"))
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_reader(File::open(path)?).with_context(|| format!("read {}", path.display()))
}

fn has_zero_length(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(items) => items.is_empty(),
        Value::String(text) => text.is_empty(),
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::Bool(_) => false,
    }
}

fn has_activity(value: &Value) -> bool {
    value.as_u64().is_some_and(|count| count >= 1)
}
