use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use cockpit_release::{
    acceptance::ReleasePhase,
    archive::{ArchiveKind, ArchiveTarget},
};
use serde_json::Value;
use thiserror::Error;

use crate::{
    adopter_cleanup,
    adopter_cleanup_evidence::CleanupScope,
    adopter_download,
    adopter_install_acceptance::{self as install, InterruptedPhase, checkpoint},
    adopter_install_entry::{
        canonical_file, default_temporary_parent, git_top, now, read_value, regular,
        require_command, rustup,
    },
    adopter_phase_progress as phase, adopter_platform,
    adopter_result_summary::{valid_repository, valid_tag},
    adopter_runtime_command::{
        n_minus_one_predecessor as predecessor, n_minus_one_upgrade as upgrade,
    },
    staged_attempt_validation::prefixed_digest,
};

mod assets;
mod finish;

const RUN_PREFIX: &str = "ai-cockpit-n-minus-one.";

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    repository: String,
    #[arg(long)]
    from_tag: String,
    #[arg(long)]
    to_tag: String,
    #[arg(long)]
    target: String,
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    source_repo: Option<PathBuf>,
    #[arg(long)]
    to_candidate_dir: Option<PathBuf>,
    #[arg(long)]
    publish_handoff: Option<PathBuf>,
    #[arg(long)]
    selected_release_handoff: Option<PathBuf>,
    #[arg(long)]
    resume: bool,
}

struct Entry {
    inputs: Inputs,
    source: PathBuf,
    source_id: String,
    temp_parent: PathBuf,
    started: String,
    attempt: u32,
    extension: &'static str,
    scope: CleanupScope,
}

#[derive(Default)]
struct State {
    root: Option<RunTarget>,
    recovery: Recovery,
    phase: Option<String>,
    early: Option<EarlyFailure>,
    rust_toolchain: String,
    from: assets::RuntimePin,
    to: assets::RuntimePin,
    release_published: bool,
    staged_candidate: bool,
    repository_id: String,
    close_binding: Value,
    close_ready: bool,
}

#[derive(Default)]
struct Recovery {
    status: &'static str,
    reason: String,
    target: Option<RunTarget>,
}

struct EarlyFailure {
    phase: &'static str,
    kind: &'static str,
    code: &'static str,
}

struct RunTarget {
    path: PathBuf,
    parent: PathBuf,
    name: String,
    identity: String,
}

#[derive(Debug, Error)]
#[error("{reason}")]
struct ChildFailure {
    code: u8,
    reason: String,
}

#[cfg(target_os = "linux")]
pub(crate) fn run_staged(
    run_request: crate::staged_attempt_artifact::StagedExecution,
    from_tag: String,
) -> Result<ExitCode> {
    run(Inputs {
        repository: run_request.repository,
        from_tag,
        to_tag: run_request.tag,
        target: run_request.target,
        output: run_request.output,
        source_repo: Some(run_request.source),
        to_candidate_dir: Some(run_request.directory),
        publish_handoff: None,
        selected_release_handoff: None,
        resume: run_request.resume,
    })
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    #[cfg(windows)]
    let _native = adopter_platform::NativeAcceptance::enter()?;
    let entry = match Entry::new(inputs) {
        Ok(entry) => entry,
        Err(error) => {
            eprintln!("adopter upgrade acceptance failed: {error:#}");
            return Ok(ExitCode::from(
                adopter_platform::interruption_status().unwrap_or(1),
            ));
        }
    };
    #[cfg(unix)]
    let _owner = cockpit_verification::composition::OwnerInterruptionGuard::install()?;
    let mut state = State::default();
    let (mut status, reason) = match entry.execute(&mut state) {
        Ok(()) => (0, String::new()),
        Err(error) => {
            eprintln!("adopter upgrade acceptance failed: {error:#}");
            let status = if let Some(error) = error.downcast_ref::<InterruptedPhase>() {
                error.code
            } else if let Some(error) = error.downcast_ref::<ChildFailure>() {
                error.code
            } else if let Some(error) =
                error.downcast_ref::<adopter_download::ReleaseAssetFailure>()
            {
                error.code()
            } else {
                1
            };
            (status, error.to_string())
        }
    };
    if let Some(interrupted) = adopter_platform::interruption_status() {
        status = interrupted;
    }
    Ok(finish::finish(&entry, &mut state, status, reason))
}

impl Entry {
    fn new(mut inputs: Inputs) -> Result<Self> {
        ensure!(
            valid_repository(&inputs.repository),
            "repository must be OWNER/REPOSITORY"
        );
        ensure!(valid_tag(&inputs.from_tag), "from-tag must be vX.Y.Z");
        ensure!(valid_tag(&inputs.to_tag), "to-tag must be vX.Y.Z");
        ensure!(
            inputs.from_tag != inputs.to_tag,
            "from-tag and to-tag must be distinct immutable Releases"
        );
        let target = ArchiveTarget::from_rust_target(&inputs.target)?;
        #[cfg(windows)]
        ensure!(
            inputs.target == "x86_64-pc-windows-msvc",
            "native Windows acceptance requires the x86_64-pc-windows-msvc target"
        );
        let extension = match target.kind {
            ArchiveKind::TarGz => "tar.gz",
            ArchiveKind::Zip => "zip",
        };
        ensure!(
            !inputs.output.as_os_str().is_empty(),
            "--output is required"
        );
        for command in ["curl", "git", "cargo"] {
            require_command(command)?;
        }
        if let Some(selected) = &mut inputs.selected_release_handoff {
            ensure!(
                inputs.to_candidate_dir.is_none()
                    && inputs.publish_handoff.is_none()
                    && !inputs.resume,
                "selected release handoff requires a fresh public upgrade"
            );
            ensure!(
                cfg!(all(target_os = "macos", target_arch = "x86_64"))
                    && inputs.target == "x86_64-apple-darwin",
                "selected public upgrade requires an Intel Mac"
            );
            *selected = canonical_file(
                selected,
                "selected release handoff must be a regular, non-symlinked file",
            )?;
        }
        let source = match inputs.source_repo.take() {
            Some(path) => path,
            None => {
                git_top(None).context("source repository is unavailable; pass --source-repo")?
            }
        };
        #[cfg(windows)]
        adopter_platform::require_local_path(&source)?;
        ensure!(source.is_dir(), "source repository is unavailable");
        let source = adopter_platform::canonical_command_path(&source)?;
        let top = git_top(Some(&source)).context("source repository is not a Git checkout")?;
        ensure!(
            adopter_platform::canonical_command_path(&top)? == source,
            "--source-repo must identify the Git top-level directory"
        );
        let project = source.join(".ai/project.json");
        ensure!(
            regular(&project),
            "source repository .ai/project.json is missing or symlinked"
        );
        let source_id = read_value(&project)?["repositoryId"]
            .as_str()
            .filter(|id| prefixed_digest(id))
            .context("source repositoryId is missing or malformed")?
            .to_owned();
        if let Some(candidate) = &mut inputs.to_candidate_dir {
            #[cfg(windows)]
            adopter_platform::require_local_path(candidate)?;
            ensure!(
                fs::symlink_metadata(&*candidate).is_ok_and(|meta| meta.is_dir()),
                "to-candidate directory must be a regular directory"
            );
            *candidate = adopter_platform::canonical_command_path(candidate)?;
        }
        if let Some(handoff) = &mut inputs.publish_handoff {
            #[cfg(windows)]
            adopter_platform::require_local_path(handoff)?;
            *handoff = canonical_file(
                handoff,
                "publish handoff must be a regular, non-symlinked file",
            )?;
        }
        #[cfg(windows)]
        adopter_platform::require_local_path(&inputs.output)?;
        fs::create_dir_all(&inputs.output)?;
        inputs.output = adopter_platform::canonical_command_path(&inputs.output)?;
        ensure!(
            inputs.resume || fs::read_dir(&inputs.output)?.next().is_none(),
            "output directory must be empty: {}",
            inputs.output.display()
        );
        #[cfg(windows)]
        if inputs.resume {
            crate::adopter_install_entry::require_native_resume(
                &inputs.output,
                crate::adopter_install_entry::NativeResume::Upgrade,
            )?;
        }
        fs::create_dir_all(inputs.output.join("work-items"))?;
        ensure!(
            fs::symlink_metadata(inputs.output.join("work-items"))?.is_dir(),
            "upgrade work-item evidence directory must be a regular directory"
        );
        let temporary = env::var_os("TMPDIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        #[cfg(windows)]
        if let Some(path) = &temporary {
            adopter_platform::require_local_path(path)?;
        }
        let temp_parent = temporary
            .filter(|path| path.is_dir())
            .unwrap_or_else(default_temporary_parent);
        let temp_parent = adopter_platform::canonical_command_path(&temp_parent)?;
        ensure!(
            adopter_cleanup::safe_run_parent(&temp_parent),
            "run_root safety boundary rejected the path"
        );
        let attempt = env::var("ACCEPTANCE_ATTEMPT")
            .ok()
            .filter(|value| !value.is_empty())
            .map(|value| value.parse())
            .transpose()
            .context("invalid acceptance attempt")?
            .unwrap_or(1);
        let scope = if inputs.to_candidate_dir.is_some() {
            CleanupScope::Candidate
        } else {
            CleanupScope::Public
        };
        Ok(Self {
            inputs,
            source,
            source_id,
            temp_parent,
            started: now(),
            attempt,
            extension,
            scope,
        })
    }

    fn execute(&self, state: &mut State) -> Result<()> {
        checkpoint()?;
        if self.inputs.resume {
            for (path, code, label) in [
                (self.identity(), "resume_identity_missing", "identity"),
                (self.receipts(), "resume_receipt_missing", "receipt"),
            ] {
                if !regular(&path) {
                    state.early = Some(EarlyFailure {
                        phase: "prepare",
                        kind: "validation",
                        code,
                    });
                    anyhow::bail!(
                        "resume phase {label} is missing or symlinked; refusing to create an empty recovery plan"
                    );
                }
            }
            if let Err(error) = finish::recover_prior(self, &mut state.recovery) {
                state.recovery.status = "blocked";
                state.recovery.reason = error.to_string();
                state.early = Some(EarlyFailure {
                    phase: "close",
                    kind: "cleanup",
                    code: "cleanup_target_unrecoverable",
                });
                return Err(error);
            }
        }

        checkpoint()?;
        let temporary = tempfile::Builder::new()
            .prefix(RUN_PREFIX)
            .tempdir_in(&self.temp_parent)?;
        let root = adopter_platform::canonical_command_path(temporary.path())?;
        let target = RunTarget {
            path: root.clone(),
            parent: self.temp_parent.clone(),
            name: root
                .file_name()
                .and_then(|name| name.to_str())
                .context("run_root basename is missing")?
                .to_owned(),
            identity: adopter_cleanup::directory_identity(&root)?,
        };
        let _ = temporary.keep();
        state.root = Some(target);
        for directory in ["downloads", "from", "to", "home", "xdg", "tmp", "cargo"] {
            fs::create_dir(root.join(directory))?;
        }
        fs::File::create(root.join("steps.jsonl"))?;
        let home = env::var_os("RUSTUP_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| rustup("home").map(PathBuf::from))
            .filter(|path| path.is_dir())
            .context("RUSTUP_HOME could not be resolved; refusing implicit toolchain download")?;
        #[cfg(windows)]
        let home = adopter_platform::canonical_command_path(&home)?;
        state.rust_toolchain = rustup("active-toolchain")
            .and_then(|value| value.split_whitespace().next().map(str::to_owned))
            .context(
                "active Rust toolchain could not be resolved; refusing implicit toolchain download",
            )?;
        let path = env::var_os("PATH").context("PATH is unavailable")?;

        let handoffs = assets::prepare(self, &root, state)?;
        let scanner = root
            .join("to")
            .join(ArchiveTarget::from_rust_target(&self.inputs.target)?.executable_name);
        let (status, source) = phase::source_verification_with(
            phase::SourceVerificationInputs {
                source_repository: self.source.clone(),
                source_repository_id: self.source_id.clone(),
                target_manifest: self.inputs.output.join("to-release-manifest.json"),
                scanner,
                source_manifest: root.join("source-before.manifest"),
                source_verification_output: self.inputs.output.join("source-verification.json"),
                from_tag: self.inputs.from_tag.clone(),
                from_version: state.from.version.clone(),
                from_manifest: self.inputs.output.join("from-release-manifest.json"),
                to_tag: self.inputs.to_tag.clone(),
                to_version: state.to.version.clone(),
                target: self.inputs.target.clone(),
                archive_extension: self.extension.into(),
                runtime_digest: state.to.digest.clone(),
                formula_digest: handoffs.formula,
                handoff_digest: handoffs.digest,
                handoff_asset: handoffs.asset.into(),
                output_dir: self.inputs.output.clone(),
                phase_identity: self.identity(),
                scope: self.scope_name().into(),
                receipts: self.receipts(),
                plan: root.join("phase-plan.json"),
                prepare_evidence: self.inputs.output.join("to-release-manifest.json"),
                runtime_evidence: self.inputs.output.join("to-runtime.json"),
                steps_jsonl: root.join("steps.jsonl"),
                attempt: self.attempt,
            },
            |input| record(state, input),
        )?;
        check_child(status, "source verification")?;
        let source = source.context("source verification did not produce its snapshot")?;
        let acceptance = match self.scope {
            CleanupScope::Candidate => ReleasePhase::CandidateAcceptance,
            CleanupScope::Public => ReleasePhase::PublicAcceptance,
        };
        let evidence = self.inputs.output.join("isolation.json");
        let plan = root.join("phase-plan.json");
        if phase::phase_should_run(&phase::read_plan(&plan)?, acceptance)? {
            let status = predecessor::run(predecessor::Inputs {
                run_root: root.clone(),
                output: self.inputs.output.clone(),
                rustup_home: home.clone(),
                rustup_toolchain: state.rust_toolchain.clone(),
                path: path.clone(),
                from_tag: self.inputs.from_tag.clone(),
                from_version: state.from.version.clone(),
                from_digest: state.from.digest.clone(),
                to_digest: state.to.digest.clone(),
            })?;
            let predecessor = read_optional(&root.join("predecessor-stage.json"));
            state.repository_id = text(&predecessor, "repositoryId");
            check_child_reason(
                status,
                "predecessor stage",
                &text(&predecessor, "failureReason"),
            )?;
            ensure!(
                !state.repository_id.is_empty(),
                "predecessor stage did not produce its handoff"
            );
            checkpoint()?;
            let status = upgrade::run(upgrade::Inputs {
                run_root: root.clone(),
                output: self.inputs.output.clone(),
                rustup_home: home,
                rustup_toolchain: state.rust_toolchain.clone(),
                path,
                from_tag: self.inputs.from_tag.clone(),
                from_version: state.from.version.clone(),
                from_digest: state.from.digest.clone(),
                to_tag: self.inputs.to_tag.clone(),
                to_version: state.to.version.clone(),
                to_digest: state.to.digest.clone(),
                source_repository: self.source.clone(),
                source_before_status: source.source_status,
                source_repository_id: self.source_id.clone(),
                source_ai_digest: source.source_ai_digest,
            })?;
            let result = read_optional(&root.join("upgrade-result.json"));
            finish::load_close_binding(state)?;
            check_child_reason(status, "upgrade lifecycle", &text(&result, "failureReason"))?;
            ensure!(
                state.close_binding["validated"] == true
                    && state.close_binding["workItemId"] == "n-minus-one-post-migration",
                "upgrade lifecycle did not produce a bound successor close decision"
            );
        } else {
            record(
                state,
                self.record_inputs(&root, plan, acceptance, evidence.clone()),
            )?;
            install::validate_persisted_acceptance(&self.receipts(), &evidence, acceptance)?;
            state.close_ready = true;
            return Ok(());
        }
        record(state, self.record_inputs(&root, plan, acceptance, evidence))?;
        state.close_ready = true;
        Ok(())
    }

    fn scope_name(&self) -> &'static str {
        match self.scope {
            CleanupScope::Candidate => "candidate",
            CleanupScope::Public => "public",
        }
    }

    fn identity(&self) -> PathBuf {
        self.inputs.output.join("phase-identity.json")
    }
    fn receipts(&self) -> PathBuf {
        self.inputs.output.join("phase-receipts.json")
    }

    fn record_inputs(
        &self,
        root: &Path,
        plan: PathBuf,
        phase: ReleasePhase,
        evidence: PathBuf,
    ) -> phase::RecordSuccessInputs {
        phase::RecordSuccessInputs {
            scope: self.scope_name().into(),
            identity: self.identity(),
            receipts: self.receipts(),
            plan: plan.clone(),
            plan_output: plan,
            phase: phase.as_str().into(),
            evidence,
            attempt: self.attempt,
            steps_jsonl: root.join("steps.jsonl"),
        }
    }
}

fn record(state: &mut State, input: phase::RecordSuccessInputs) -> Result<()> {
    checkpoint()?;
    let phase =
        crate::parse_release_phase(&input.phase).map_err(|error| anyhow::anyhow!("{error}"))?;
    state.phase = Some(input.phase.clone());
    let outcome = phase::record_success_with(input, || {
        install::fail_if_injected("BEFORE", "before", phase, 96)
    })?;
    if outcome == "recorded" {
        install::fail_if_injected("AFTER", "after", phase, 97)?;
    }
    Ok(())
}

fn check_child(status: ExitCode, label: &str) -> Result<()> {
    check_child_reason(status, label, "")
}

fn check_child_reason(status: ExitCode, label: &str, reason: &str) -> Result<()> {
    if status != ExitCode::SUCCESS {
        let code = (1..=u8::MAX)
            .find(|code| ExitCode::from(*code) == status)
            .unwrap_or(1);
        return Err(ChildFailure {
            code,
            reason: if reason.is_empty() {
                format!("command exited with status {code}: {label}")
            } else {
                reason.into()
            },
        }
        .into());
    }
    Ok(())
}

fn read_optional(path: &Path) -> Value {
    if regular(path) {
        read_value(path).unwrap_or_default()
    } else {
        Value::Null
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn git_source_head(source: &Path) -> Result<String> {
    let output = adopter_platform::output(
        Command::new("git")
            .arg("-C")
            .arg(source)
            .args(["rev-parse", "HEAD^{commit}"]),
    )?;
    ensure!(
        output.status.success(),
        "cannot resolve source checkout HEAD"
    );
    Ok(String::from_utf8(output.stdout)?
        .trim_end_matches(['\r', '\n'])
        .into())
}
