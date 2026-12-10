use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use cockpit_release::acceptance::ReleasePhase;
use serde::Serialize;
use serde_json::{Value, json};
use thiserror::Error;

use crate::staged_attempt_validation::file_sha256;
use crate::{
    adopter_phase_progress as phase, adopter_platform,
    adopter_runtime_command::{append_step, install},
    adopter_scaffold, adopter_source_integrity,
};

mod assets;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) repository: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) output: PathBuf,
    #[arg(long)]
    pub(crate) source_repo: PathBuf,
    #[arg(long)]
    pub(crate) source_repository_id: String,
    #[arg(long)]
    pub(crate) run_root: PathBuf,
    #[arg(long)]
    pub(crate) rustup_home: PathBuf,
    #[arg(long)]
    pub(crate) rustup_toolchain: String,
    #[arg(long)]
    pub(crate) candidate_dir: Option<PathBuf>,
    #[arg(long)]
    pub(crate) publish_handoff: Option<PathBuf>,
    #[arg(long)]
    pub(crate) selected_release_handoff: Option<PathBuf>,
    #[arg(long)]
    pub(crate) resume: bool,
    #[arg(long, default_value_t = 1)]
    pub(crate) attempt: u32,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    release_published: bool,
    staged_candidate: bool,
    runtime_version: Option<String>,
    runtime_digest: Option<String>,
    current_phase: Option<&'static str>,
    failure_reason: Option<String>,
}

#[derive(Debug, Error)]
#[error("{reason}")]
pub(crate) struct InterruptedPhase {
    reason: String,
    pub(crate) code: u8,
}

#[derive(Debug, Error)]
#[error("install acceptance child failed")]
struct ChildExit(u8);

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    run_observed(inputs, || Ok(None)).map(ExitCode::from)
}

pub(crate) fn run_observed(
    inputs: Inputs,
    verify_original_source: impl FnOnce() -> Result<Option<Value>>,
) -> Result<u8> {
    let root = &inputs.run_root;
    ensure!(
        root.is_absolute()
            && root.file_name().is_some_and(|name| name
                .as_encoded_bytes()
                .starts_with(b"ai-cockpit-adopter-acceptance."))
            && fs::symlink_metadata(root)?.is_dir(),
        "install acceptance requires the isolated adopter run root"
    );
    #[cfg(unix)]
    let _interruption = cockpit_verification::composition::OwnerInterruptionGuard::install()?;
    let mut progress = Progress::default();
    let completed = execute(&inputs, &mut progress, verify_original_source);
    let status = match checkpoint().and(completed) {
        Ok(()) => 0,
        Err(error) => {
            if let Some(failure) = error.downcast_ref::<install::RuntimeFailure>() {
                progress.failure_reason = Some(failure.to_string());
                u8::try_from(failure.code).unwrap_or(1)
            } else if let Some(failure) = error.downcast_ref::<install::ChildFailure>() {
                u8::try_from(failure.code).unwrap_or(1)
            } else if let Some(failure) = error.downcast_ref::<InterruptedPhase>() {
                progress.failure_reason = Some(failure.reason.clone());
                failure.code
            } else if let Some(failure) = error.downcast_ref::<ChildExit>() {
                failure.0
            } else {
                eprintln!("adopter acceptance failed: {error:#}");
                progress.failure_reason = Some(error.to_string());
                1
            }
        }
    };
    save_progress(&inputs, &progress)?;
    Ok(status)
}

fn save_progress(inputs: &Inputs, progress: &Progress) -> Result<()> {
    let file = tempfile::NamedTempFile::new_in(&inputs.run_root)?;
    serde_json::to_writer(file.as_file(), progress)?;
    file.persist(inputs.run_root.join("install-acceptance-progress.json"))?;
    Ok(())
}

fn execute(
    inputs: &Inputs,
    progress: &mut Progress,
    verify_original_source: impl FnOnce() -> Result<Option<Value>>,
) -> Result<()> {
    checkpoint()?;
    validate_inputs(inputs)?;
    let source_before =
        adopter_source_integrity::InstallSourceObservation::capture(&inputs.source_repo)?;
    let prepared = assets::prepare(inputs, progress)?;
    source_before.require_release_revision(&prepared.commit)?;
    source_before.require_current(&inputs.source_repo)?;
    progress.runtime_version = Some(prepared.version.clone());
    progress.runtime_digest = Some(prepared.digest.clone());
    save_progress(inputs, progress)?;
    let scope = if progress.staged_candidate {
        "candidate"
    } else {
        "public"
    };
    let acceptance = if progress.staged_candidate {
        ReleasePhase::CandidateAcceptance
    } else {
        ReleasePhase::PublicAcceptance
    };
    let state = Phases { inputs, scope };
    state
        .refresh()
        .context("identity-bound acceptance plan rejected the current receipt store")?;
    state.record(ReleasePhase::Prepare, "release-manifest.json", progress)?;

    checkpoint()?;
    let baseline = inputs.run_root.join("source-before.manifest");
    let (source_status, status) =
        adopter_source_integrity::source_status(&inputs.source_repo, true)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
    success(status)?;
    let scanner_status = crate::isolation_fallback::run_code(
        &inputs.source_repo,
        &prepared.binary,
        Some(&inputs.output),
        Some(&baseline),
        None,
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    success(scanner_status)?;
    source_before.require_current(&inputs.source_repo)?;
    let source_report = json!({
            "schemaVersion": 1,
            "phase": "source_verification_build",
            "source": {"repository": inputs.source_repo, "repositoryId": inputs.source_repository_id,
                "commit": prepared.commit, "status": source_status,
                "manifestDigest": format!("sha256:{}", file_sha256(&baseline)?)},
            "runtime": {"version": prepared.version, "digest": prepared.digest},
    });
    let report_path = inputs.output.join("source-verification.json");
    if !inputs.resume || !matches_existing_report(&report_path, &source_report)? {
        write_json(&report_path, &source_report)?;
    }
    state.record(
        ReleasePhase::SourceVerificationBuild,
        "source-verification.json",
        progress,
    )?;
    if !progress.staged_candidate {
        state.record(ReleasePhase::Publish, "runtime.json", progress)?;
    }
    if !state.should_run(acceptance)? {
        state.record(acceptance, "isolation.json", progress)?;
        return state.validate_persisted(acceptance);
    }

    checkpoint()?;
    adopter_scaffold::scaffold(
        adopter_scaffold::Inputs {
            run_root: inputs.run_root.clone(),
            rustup_home: inputs.rustup_home.clone(),
            rustup_toolchain: inputs.rustup_toolchain.clone(),
        },
        progress.staged_candidate,
    )?;
    mark(inputs, "adopter-scaffold")?;
    let native = install::Inputs {
        run_root: inputs.run_root.clone(),
        output: inputs.output.clone(),
        rustup_home: inputs.rustup_home.clone(),
        rustup_toolchain: inputs.rustup_toolchain.clone(),
        runtime_version: prepared.version.clone(),
        runtime_digest: prepared.digest.clone(),
        tag: inputs.tag.clone(),
        target: inputs.target.clone(),
        mode: if progress.staged_candidate {
            install::Mode::Candidate
        } else {
            install::Mode::Public
        },
    };
    let mut handoff = install::Handoff::default();
    install::prepare_archive(&native, &mut handoff)?;
    let repository = handoff
        .repository_id
        .context("install Runtime did not report adopter identity")?;
    let base = handoff
        .lifecycle_base_revision
        .context("install lifecycle did not report its base revision")?;
    checkpoint()?;
    let adopter = install::complete_archive(&native, &repository, &base)?;

    checkpoint()?;
    success(
        adopter_source_integrity::run_install(
            adopter_source_integrity::Inputs {
                source_repository: inputs.source_repo.clone(),
                source_before_status: source_status,
                source_before_manifest: baseline,
                source_output: inputs.output.clone(),
                source_repository_id: inputs.source_repository_id.clone(),
                source_ai_digest: String::new(),
                source_scanner: prepared.binary.clone(),
                run_root: inputs.run_root.clone(),
                home_root: inputs.run_root.join("home"),
                xdg_root: inputs.run_root.join("xdg-config"),
                tmp_root: inputs.run_root.join("tmp"),
                cargo_root: inputs.run_root.join("cargo-home"),
                manifest_scanner: prepared.binary.clone(),
                containment_scanner: prepared.binary,
                adopter_repository: adopter.to_string_lossy().into_owned(),
                repository_identity: inputs.output.join("agent-doctor.json"),
                output: inputs.output.clone(),
            },
            &source_before,
            verify_original_source,
        )
        .map_err(|error| anyhow::anyhow!("{error}"))?,
    )?;
    mark(inputs, "isolation-assertion")?;
    let head = git_text(&adopter, &["rev-parse", "HEAD"])?;
    let roots = git_text(&adopter, &["rev-list", "--max-parents=0", "HEAD"])?;
    let initial = roots.lines().last().unwrap_or_default();
    write_json(
        &inputs.output.join("repository.json"),
        &json!({
            "schemaVersion": 1, "repositoryId": repository,
            "sourceRepositoryId": inputs.source_repository_id, "adopterPath": adopter,
            "initialHead": initial, "head": head, "runtimeVersion": prepared.version,
            "runtimeDigest": prepared.digest, "distinctFromSource": repository != inputs.source_repository_id,
        }),
    )?;
    ensure!(
        repository != inputs.source_repository_id,
        "adopter repository identity is not distinct from source"
    );
    mark(inputs, "repository-identity")?;
    state.record(acceptance, "isolation.json", progress)
}

struct Phases<'a> {
    inputs: &'a Inputs,
    scope: &'static str,
}

impl Phases<'_> {
    fn plan(&self) -> PathBuf {
        self.inputs.run_root.join("phase-plan.json")
    }
    fn identity(&self) -> PathBuf {
        self.inputs.output.join("phase-identity.json")
    }
    fn receipts(&self) -> PathBuf {
        self.inputs.output.join("phase-receipts.json")
    }

    fn refresh(&self) -> Result<()> {
        phase::refresh(phase::RefreshInputs {
            scope: self.scope.into(),
            identity: self.identity(),
            receipts: self.receipts(),
            output: self.plan(),
        })
    }

    fn should_run(&self, phase: ReleasePhase) -> Result<bool> {
        phase::phase_should_run(&phase::read_plan(&self.plan())?, phase)
    }

    fn record(&self, phase: ReleasePhase, evidence: &str, progress: &mut Progress) -> Result<()> {
        checkpoint()?;
        progress.current_phase = Some(phase.as_str());
        save_progress(self.inputs, progress)?;
        let outcome = phase::record_success_with(
            phase::RecordSuccessInputs {
                scope: self.scope.into(),
                identity: self.identity(),
                receipts: self.receipts(),
                plan: self.plan(),
                plan_output: self.plan(),
                phase: phase.as_str().into(),
                evidence: self.inputs.output.join(evidence),
                attempt: self.inputs.attempt,
                steps_jsonl: self.inputs.run_root.join("steps.jsonl"),
            },
            || fail_if_injected("BEFORE", "before", phase, 96),
        )
        .with_context(|| {
            format!(
                "could not persist identity-bound phase receipt: {}",
                phase.as_str()
            )
        })?;
        if outcome == "recorded" {
            fail_if_injected("AFTER", "after", phase, 97)?;
        }
        Ok(())
    }

    fn validate_persisted(&self, phase: ReleasePhase) -> Result<()> {
        validate_persisted_acceptance(
            &self.receipts(),
            &self.inputs.output.join("isolation.json"),
            phase,
        )
    }
}

pub(crate) fn validate_persisted_acceptance(
    receipts: &Path,
    evidence: &Path,
    phase: ReleasePhase,
) -> Result<()> {
    ensure!(
        fs::symlink_metadata(evidence).is_ok_and(|m| m.is_file()),
        "persisted acceptance evidence is missing or symlinked: {}",
        evidence.display()
    );
    let receipts = read_json(receipts)?;
    let rows = receipts["results"]
        .as_array()
        .context("persisted phase receipts must be an array")?;
    let matches = rows
        .iter()
        .filter(|row| {
            row["phase"] == phase.as_str()
                && row["status"] == "succeeded"
                && row["evidence"]["path"]
                    .as_str()
                    .is_some_and(|path| Path::new(path).file_name() == evidence.file_name())
        })
        .count();
    ensure!(
        matches == 1,
        "persisted {} receipt does not bind its acceptance evidence",
        phase.as_str()
    );
    let proof = read_json(evidence)?;
    ensure!(
        proof["schemaVersion"] == 2
            && proof["sourceUnchanged"] == true
            && proof["roots"]["HOME"]["unchanged"] == true
            && proof["roots"]["XDG_CONFIG_HOME"]["unchanged"] == true
            && proof["repositoryIsolation"] == true,
        "persisted {} evidence failed its isolation/source checks",
        phase.as_str()
    );
    Ok(())
}

pub(crate) fn checkpoint() -> Result<()> {
    if let Some(code) = adopter_platform::interruption_status() {
        return Err(InterruptedPhase {
            reason: format!("command exited with status {code}"),
            code,
        }
        .into());
    }
    Ok(())
}

pub(crate) fn fail_if_injected(
    variable: &str,
    position: &str,
    phase: ReleasePhase,
    code: u8,
) -> Result<()> {
    if env::var(format!("AI_COCKPIT_ACCEPTANCE_FAIL_{variable}_PHASE")).as_deref()
        == Ok(phase.as_str())
    {
        let tail = if code == 96 { "execution" } else { "receipt" };
        return Err(InterruptedPhase {
            reason: format!("injected failure {position} {} {tail}", phase.as_str()),
            code,
        }
        .into());
    }
    Ok(())
}

fn validate_inputs(inputs: &Inputs) -> Result<()> {
    let source = &inputs.source_repo;
    let git_metadata = fs::symlink_metadata(source.join(".git"))?;
    ensure!(
        git_metadata.is_dir() || git_metadata.is_file(),
        "--source-repo must identify the Git top-level directory"
    );
    let project = source.join(".ai/project.json");
    ensure!(
        fs::symlink_metadata(&project)?.is_file(),
        "source repository .ai/project.json is missing or symlinked"
    );
    ensure!(
        crate::staged_attempt_validation::prefixed_digest(&inputs.source_repository_id)
            && read_json(&project)?["repositoryId"] == inputs.source_repository_id.as_str(),
        "source repositoryId is missing or malformed"
    );
    for name in [
        "runtime",
        "downloads",
        "home",
        "xdg-config",
        "tmp",
        "cargo-home",
    ] {
        ensure!(
            fs::symlink_metadata(inputs.run_root.join(name))?.is_dir(),
            "invalid adopter isolation directory: {name}"
        );
    }
    if let Some(handoff) = &inputs.selected_release_handoff {
        ensure!(
            inputs.candidate_dir.is_none() && inputs.publish_handoff.is_none() && !inputs.resume,
            "selected release handoff requires a fresh public acceptance"
        );
        ensure!(
            cfg!(all(target_os = "macos", target_arch = "x86_64"))
                && inputs.target == "x86_64-apple-darwin",
            "selected public acceptance requires an Intel Mac"
        );
        ensure!(
            fs::symlink_metadata(handoff)?.is_file(),
            "selected release handoff must be a regular, non-symlinked file"
        );
    }
    if let Some(handoff) = &inputs.publish_handoff {
        ensure!(
            fs::symlink_metadata(handoff)?.is_file(),
            "publish handoff must be a regular, non-symlinked file"
        );
    }
    if inputs.resume {
        for (name, reason) in [
            (
                "phase-identity.json",
                "resume phase identity is missing or symlinked; refusing to rebuild phase identity",
            ),
            (
                "phase-receipts.json",
                "resume phase receipt is missing or symlinked; refusing to create an empty recovery plan",
            ),
        ] {
            ensure!(
                fs::symlink_metadata(inputs.output.join(name)).is_ok_and(|m| m.is_file()),
                "{reason}"
            );
        }
    }
    Ok(())
}

fn success(status: u8) -> Result<()> {
    if status != 0 {
        return Err(ChildExit(status).into());
    }
    Ok(())
}

fn git_text(root: &Path, args: &[&str]) -> Result<String> {
    let output =
        crate::adopter_platform::output(Command::new("git").arg("-C").arg(root).args(args))?;
    if !output.status.success() {
        std::io::stderr().lock().write_all(&output.stderr)?;
        return Err(ChildExit(crate::isolation_fallback::status_code(output.status)).into());
    }
    Ok(String::from_utf8(output.stdout)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

fn mark(inputs: &Inputs, name: &str) -> Result<()> {
    append_step(
        &inputs.run_root.join("steps.jsonl"),
        name,
        "passed",
        None,
        false,
    )
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| format!("parse {}", path.display()))
}

pub(crate) fn matches_existing_report(path: &Path, report: &impl Serialize) -> Result<bool> {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return Ok(false);
    }
    let expected = serde_json::to_value(report)?;
    Ok(read_json(path).is_ok_and(|existing| existing == expected))
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = fs::File::create(path)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    Ok(())
}
