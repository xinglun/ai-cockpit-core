use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{Context, Result, ensure};
use clap::Args;

use crate::{
    adopter_cleanup::directory_identity, adopter_cleanup_evidence::CleanupScope,
    adopter_install_acceptance as install, adopter_platform, adopter_result_summary as summary,
};

mod finish;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    repository: String,
    #[arg(long)]
    tag: String,
    #[arg(long)]
    target: String,
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    source_repo: Option<PathBuf>,
    #[cfg(windows)]
    #[arg(long, requires = "source_repo", conflicts_with = "resume")]
    unc_source_repo: Option<PathBuf>,
    #[arg(long)]
    candidate_dir: Option<PathBuf>,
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
    source_repository_id: String,
    #[cfg(windows)]
    unc_source: Option<UncInstallSource>,
    temporary_parent: PathBuf,
    scope: CleanupScope,
    attempt: u32,
    started_at: String,
}

#[cfg(windows)]
struct UncInstallSource {
    path: PathBuf,
    before: cockpit_repository::UncCheckoutObservation,
}

#[cfg(windows)]
impl UncInstallSource {
    fn open(path: PathBuf, local: &Path) -> Result<Self> {
        let before = cockpit_repository::observe_unc_checkout(&path)
            .context("observe original UNC checkout before install")?;
        let observation = Self { path, before };
        observation.require_bound_local_checkout(local)?;
        Ok(observation)
    }

    fn stage(&self, run_root: &Path) -> Result<PathBuf> {
        let local = run_root.join("source-checkout");
        fs::create_dir(&local)?;
        let mut git = Command::new("git");
        git.env_clear();
        if let Some(path) = env::var_os("PATH") {
            git.env("PATH", path);
        }
        adopter_platform::isolate_platform(&mut git, run_root, run_root, run_root);
        let format = if self.before.revision.len() == 40 {
            "--object-format=sha1"
        } else {
            "--object-format=sha256"
        };
        git.env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&local)
            .args(["init", "--quiet", "--template=", format]);
        let initialized = adopter_platform::output(&mut git)?;
        ensure!(
            initialized.status.success(),
            "could not initialize the private Git checkout: {}",
            String::from_utf8_lossy(&initialized.stderr)
        );
        cockpit_repository::copy_unc_install_checkout(&self.path, &local, &self.before)?;
        self.require_bound_local_checkout(&local)?;
        let (_, status) = crate::adopter_source_integrity::source_status(&local, true)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        ensure!(status == 0, "staged checkout status could not be verified");
        Ok(local)
    }

    fn require_bound_local_checkout(&self, local: &Path) -> Result<()> {
        ensure!(
            cockpit_repository::read_pinned_directory_identity(local)?
                != self.before.source_identity,
            "local install checkout must be distinct from the original UNC directory"
        );
        let local_before =
            crate::adopter_source_integrity::InstallSourceObservation::capture(local)?;
        local_before.require_release_revision(&self.before.revision)?;
        ensure!(
            cockpit_repository::observe_local_install_worktree(local)?
                == self.before.worktree_content_digest,
            "local install checkout does not match the original UNC worktree contents"
        );
        local_before.require_current(local)
    }

    fn require_original_checkout(&self) -> Result<cockpit_repository::UncCheckoutObservation> {
        let current = cockpit_repository::observe_unc_checkout(&self.path)
            .context("recheck original UNC checkout after install")?;
        ensure!(
            current == self.before,
            "original UNC checkout identity or contents changed during acceptance"
        );
        Ok(current)
    }

    fn proof(
        &self,
        local: &Path,
        output: &Path,
        output_identity: &str,
    ) -> Result<serde_json::Value> {
        self.require_bound_local_checkout(local)?;
        let after = self.require_original_checkout()?;
        ensure!(
            directory_identity(output)? == output_identity,
            "acceptance output changed before the UNC observation could be recorded"
        );
        Ok(serde_json::json!({
            "schemaVersion": 1,
            "sourceRepository": self.path,
            "installSourceRepository": local,
            "sourceIdentity": self.before.source_identity,
            "sourceRevision": self.before.revision,
            "worktreeContentDigest": self.before.worktree_content_digest,
            "beforeDigest": self.before.tree_digest,
            "afterDigest": after.tree_digest,
            "sourceUnchanged": true,
        }))
    }
}

#[derive(Default)]
struct State {
    root: Option<CleanupTarget>,
    prior: PriorRecovery,
    rust_toolchain: Option<String>,
    early_failure: Option<EarlyFailure>,
}

struct EarlyFailure {
    phase: &'static str,
    kind: &'static str,
    code: &'static str,
}

#[derive(Default)]
struct PriorRecovery {
    failed: bool,
    state: &'static str,
    reason: String,
    target: Option<CleanupTarget>,
}

struct CleanupTarget {
    path: PathBuf,
    parent: PathBuf,
    basename: String,
    device_inode: String,
}

#[cfg(target_os = "linux")]
pub(crate) fn run_staged(
    run_request: crate::staged_attempt_artifact::StagedExecution,
) -> Result<ExitCode> {
    run(Inputs {
        repository: run_request.repository,
        tag: run_request.tag,
        target: run_request.target,
        output: run_request.output,
        source_repo: Some(run_request.source),
        candidate_dir: Some(run_request.directory),
        publish_handoff: None,
        selected_release_handoff: None,
        resume: run_request.resume,
    })
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    #[cfg(windows)]
    let _native = adopter_platform::NativeAcceptance::enter()?;
    let mut state = State::default();
    let entry = match Entry::new(inputs, &mut state) {
        Ok(entry) => entry,
        Err(error) => {
            eprintln!("adopter acceptance failed: {error:#}");
            finish::remove_current(&state);
            return Ok(ExitCode::from(
                adopter_platform::interruption_status().unwrap_or(1),
            ));
        }
    };
    #[cfg(unix)]
    let _interruption = cockpit_verification::composition::OwnerInterruptionGuard::install()?;
    let result = entry.execute(&mut state);
    #[cfg(windows)]
    let result = {
        if !matches!(&result, Ok(0))
            && let Some(original) = &entry.unc_source
            && let Err(error) = original.require_original_checkout()
        {
            eprintln!("UNC source verification failed: {error:#}");
        }
        install::checkpoint().and(result)
    };
    let (mut status, reason) = match result {
        Ok(status) => (status, None),
        Err(error) => {
            eprintln!("adopter acceptance failed: {error:#}");
            (1, Some(error.to_string()))
        }
    };
    if let Some(interrupted) = adopter_platform::interruption_status() {
        status = interrupted;
    }
    Ok(ExitCode::from(finish::finish(
        &entry, &state, status, reason,
    )))
}

impl Entry {
    fn new(mut inputs: Inputs, _state: &mut State) -> Result<Self> {
        ensure!(
            summary::valid_repository(&inputs.repository),
            "repository must be OWNER/REPOSITORY"
        );
        ensure!(
            summary::valid_tag(&inputs.tag),
            "tag must be a canonical vX.Y.Z tag"
        );
        cockpit_release::archive::ArchiveTarget::from_rust_target(&inputs.target)?;
        #[cfg(windows)]
        ensure!(
            inputs.target == "x86_64-pc-windows-msvc",
            "native Windows acceptance requires the x86_64-pc-windows-msvc target"
        );
        ensure!(
            !inputs.output.as_os_str().is_empty(),
            "--output is required"
        );
        let temporary = env::var_os("TMPDIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_temporary_parent);
        #[cfg(windows)]
        if !inputs.resume
            && inputs.candidate_dir.is_none()
            && inputs.publish_handoff.is_none()
            && inputs.selected_release_handoff.is_none()
        {
            adopter_platform::require_local_path(&inputs.output)
                .context("validate native Windows install acceptance output directory")?;
            adopter_platform::require_local_path(&temporary)
                .context("validate native Windows install acceptance temporary directory")?;
        }
        for command in ["curl", "git", "cargo"] {
            require_command(command)?;
        }
        if let Some(path) = &mut inputs.selected_release_handoff {
            ensure!(
                inputs.candidate_dir.is_none()
                    && inputs.publish_handoff.is_none()
                    && !inputs.resume,
                "selected release handoff requires a fresh public acceptance"
            );
            ensure!(
                cfg!(all(target_os = "macos", target_arch = "x86_64"))
                    && inputs.target == "x86_64-apple-darwin",
                "selected public acceptance requires an Intel Mac"
            );
            *path = canonical_file(
                path,
                "selected release handoff must be a regular, non-symlinked file",
            )?;
        }
        let temporary_parent =
            adopter_platform::canonical_command_path(&temporary).with_context(|| {
                format!("TMPDIR is not a usable directory: {}", temporary.display())
            })?;
        ensure!(temporary_parent.is_dir(), "TMPDIR is not a directory");
        let source = match inputs.source_repo.take() {
            Some(path) => path,
            None => {
                #[cfg(windows)]
                if let Ok(current) = env::current_dir()
                    && unc_path(&current)
                {
                    current
                } else {
                    git_top(None).context("source repository is unavailable; pass --source-repo")?
                }
                #[cfg(not(windows))]
                git_top(None).context("source repository is unavailable; pass --source-repo")?
            }
        };
        #[cfg(windows)]
        let (source, unc_source) = if unc_path(&source) {
            ensure!(
                !inputs.resume && inputs.unc_source_repo.is_none(),
                "a single UNC source requires a fresh run and cannot be combined with --unc-source-repo"
            );
            adopter_platform::require_local_path(&inputs.output)
                .context("validate native Windows install acceptance output directory")?;
            let original = UncInstallSource {
                before: cockpit_repository::observe_unc_checkout(&source)
                    .context("observe original UNC checkout before staging")?,
                path: source,
            };
            let run_root = create_run_root(&temporary_parent, _state)?;
            let local = original.stage(&run_root)?;
            (local, Some(original))
        } else {
            let original = inputs.unc_source_repo.take();
            let source = adopter_platform::canonical_command_path(&source)?;
            let original = original
                .map(|path| UncInstallSource::open(path, &source))
                .transpose()?;
            (source, original)
        };
        ensure!(
            source.is_dir(),
            "source repository is unavailable; pass --source-repo"
        );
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
        let project =
            read_value(&project).context("source repositoryId is missing or malformed")?;
        let source_repository_id = project["repositoryId"]
            .as_str()
            .filter(|id| crate::staged_attempt_validation::prefixed_digest(id))
            .context("source repositoryId is missing or malformed")?
            .to_owned();
        if let Some(path) = &mut inputs.candidate_dir {
            ensure!(
                fs::symlink_metadata(&*path).is_ok_and(|meta| meta.is_dir()),
                "candidate directory must be a regular directory"
            );
            *path = adopter_platform::canonical_command_path(path)?;
        }
        if let Some(path) = &mut inputs.publish_handoff {
            *path = canonical_file(
                path,
                "publish handoff must be a regular, non-symlinked file",
            )?;
        }
        fs::create_dir_all(&inputs.output)?;
        inputs.output = adopter_platform::canonical_command_path(&inputs.output)?;
        ensure!(
            inputs.resume || fs::read_dir(&inputs.output)?.next().is_none(),
            "output directory must be empty: {}",
            inputs.output.display()
        );
        #[cfg(windows)]
        if inputs.resume {
            require_native_resume(&inputs.output, NativeResume::Install)?;
        }
        fs::create_dir_all(inputs.output.join("work-items"))?;
        let attempt = env::var("ACCEPTANCE_ATTEMPT")
            .ok()
            .filter(|value| !value.is_empty())
            .map(|value| value.parse::<u32>())
            .transpose()
            .context("invalid acceptance attempt")?
            .unwrap_or(1);
        let scope = if inputs.candidate_dir.is_some() {
            CleanupScope::Candidate
        } else {
            CleanupScope::Public
        };
        Ok(Self {
            inputs,
            source,
            source_repository_id,
            #[cfg(windows)]
            unc_source,
            temporary_parent,
            scope,
            attempt,
            started_at: now(),
        })
    }

    fn execute(&self, state: &mut State) -> Result<u8> {
        install::checkpoint()?;
        #[cfg(windows)]
        if let Some(original) = self.unc_source.as_ref() {
            original.require_bound_local_checkout(&self.source)?;
            original.require_original_checkout()?;
        }
        if self.inputs.resume {
            for (name, code, reason) in [
                (
                    "phase-identity.json",
                    "resume_identity_missing",
                    "resume phase identity is missing or symlinked; refusing to create an empty recovery plan",
                ),
                (
                    "phase-receipts.json",
                    "resume_receipt_missing",
                    "resume phase receipt is missing or symlinked; refusing to create an empty recovery plan",
                ),
            ] {
                if !regular(&self.inputs.output.join(name)) {
                    state.early_failure = Some(EarlyFailure {
                        phase: "prepare",
                        kind: "validation",
                        code,
                    });
                    anyhow::bail!("{reason}");
                }
            }
            state.prior = finish::recover_prior(self);
            if state.prior.failed {
                state.early_failure = Some(EarlyFailure {
                    phase: "close",
                    kind: "cleanup",
                    code: "cleanup_target_unrecoverable",
                });
                anyhow::bail!("{}", state.prior.reason);
            }
        }
        install::checkpoint()?;
        let root = match &state.root {
            Some(root) => {
                ensure!(
                    directory_identity(&root.path)? == root.device_inode,
                    "run_root identity changed before installation"
                );
                root.path.clone()
            }
            None => create_run_root(&self.temporary_parent, state)?,
        };
        for name in [
            "runtime",
            "downloads",
            "home",
            "xdg-config",
            "tmp",
            "cargo-home",
        ] {
            fs::create_dir(root.join(name))?;
        }
        fs::File::create(root.join("steps.jsonl"))?;
        let rustup_home = env::var_os("RUSTUP_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| rustup("home").map(PathBuf::from))
            .filter(|path| path.is_dir())
            .context("RUSTUP_HOME could not be resolved; refusing implicit toolchain download")?;
        let toolchain = rustup("active-toolchain")
            .and_then(|line| line.split_whitespace().next().map(str::to_owned))
            .context(
                "active Rust toolchain could not be resolved; refusing implicit toolchain download",
            )?;
        state.rust_toolchain = Some(toolchain.clone());
        #[cfg(windows)]
        let output_identity = self
            .unc_source
            .as_ref()
            .map(|_| directory_identity(&self.inputs.output))
            .transpose()?;
        install::run_observed(
            install::Inputs {
                repository: self.inputs.repository.clone(),
                tag: self.inputs.tag.clone(),
                target: self.inputs.target.clone(),
                output: self.inputs.output.clone(),
                source_repo: self.source.clone(),
                source_repository_id: self.source_repository_id.clone(),
                run_root: root,
                rustup_home,
                rustup_toolchain: toolchain,
                candidate_dir: self.inputs.candidate_dir.clone(),
                publish_handoff: self.inputs.publish_handoff.clone(),
                selected_release_handoff: self.inputs.selected_release_handoff.clone(),
                resume: self.inputs.resume,
                attempt: self.attempt,
            },
            || {
                #[cfg(windows)]
                if let (Some(original), Some(identity)) =
                    (&self.unc_source, output_identity.as_deref())
                {
                    return original
                        .proof(&self.source, &self.inputs.output, identity)
                        .map(Some);
                }
                Ok(None)
            },
        )
    }

    fn scope_name(&self) -> &'static str {
        match self.scope {
            CleanupScope::Candidate => "candidate",
            CleanupScope::Public => "public",
        }
    }
}

#[cfg(windows)]
fn unc_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
}

fn create_run_root(parent: &Path, state: &mut State) -> Result<PathBuf> {
    let temporary = tempfile::Builder::new()
        .prefix("ai-cockpit-adopter-acceptance.")
        .tempdir_in(parent)?;
    let root = adopter_platform::canonical_command_path(temporary.path())?;
    state.root = Some(CleanupTarget::created(parent, &root)?);
    let _ = temporary.keep();
    Ok(root)
}

impl CleanupTarget {
    fn created(parent: &Path, root: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(root)?;
        ensure!(
            metadata.is_dir(),
            "run_root is not the original regular directory"
        );
        Ok(Self {
            path: root.to_path_buf(),
            parent: parent.to_path_buf(),
            basename: root
                .file_name()
                .and_then(|name| name.to_str())
                .context("run_root basename is missing")?
                .to_owned(),
            device_inode: directory_identity(root)?,
        })
    }
}

#[cfg(windows)]
pub(super) enum NativeResume {
    Install,
    Upgrade,
}

#[cfg(windows)]
pub(super) fn require_native_resume(output: &Path, mode: NativeResume) -> Result<()> {
    let receipt = output.join("cleanup.json");
    if matches!(&mode, NativeResume::Upgrade)
        && matches!(fs::symlink_metadata(&receipt), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(());
    }
    ensure!(
        regular(&receipt),
        "native Windows resume requires the prior cleanup receipt"
    );
    let record = read_value(&receipt)?;
    if matches!(&mode, NativeResume::Upgrade)
        && record["target"].is_null()
        && record["state"] == "passed"
        && record["removed"] == true
        && record["validated"] == true
    {
        return Ok(());
    }
    let identity = record["target"]["deviceInode"]
        .as_str()
        .context("native Windows cleanup receipt has no directory identity")?;
    if crate::adopter_windows_cleanup::valid_device_inode(identity) {
        match mode {
            NativeResume::Install => anyhow::bail!(
                "prior Windows install cleanup receipt uses a numeric directory identity; this version cannot resume it. If an older version created it, use that version's original Git Bash install harness with the original output directory"
            ),
            NativeResume::Upgrade => anyhow::bail!(
                "prior Windows upgrade receipt uses a legacy Git Bash directory identity; resume with the original Git Bash upgrade harness from the version that created this receipt"
            ),
        }
    }
    ensure!(
        crate::adopter_cleanup::is_windows_identity(identity),
        "native Windows cleanup receipt has a malformed directory identity"
    );
    let state = record["state"].as_str();
    ensure!(
        matches!(state, Some("passed" | "failed")),
        "native Windows resume requires a completed cleanup report"
    );
    if state == Some("failed") {
        let origin = record["nativeWindowsOutput"]
            .as_str()
            .context("failed native Windows cleanup receipt has no output binding")?;
        let origin = adopter_platform::canonical_command_path(Path::new(origin)).context(
            "failed native Windows cleanup receipt is outside its original output directory",
        )?;
        ensure!(
            origin == output,
            "failed native Windows cleanup receipt is outside its original output directory"
        );
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn default_temporary_parent() -> PathBuf {
    env::temp_dir()
}

#[cfg(not(windows))]
pub(super) fn default_temporary_parent() -> PathBuf {
    PathBuf::from("/tmp")
}

pub(super) fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return false;
            }
        }
        meta.is_file()
    })
}

pub(super) fn canonical_file(path: &Path, message: &str) -> Result<PathBuf> {
    ensure!(regular(path), "{message}");
    Ok(adopter_platform::canonical_command_path(path)?)
}

pub(super) fn read_value(path: &Path) -> Result<serde_json::Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub(super) fn require_command(name: &str) -> Result<()> {
    let path = env::var_os("PATH").context("PATH is unavailable")?;
    #[cfg(windows)]
    let windows_executable = format!("{name}.exe");
    #[cfg(windows)]
    let executable = windows_executable.as_str();
    #[cfg(not(windows))]
    let executable = name;
    ensure!(
        env::split_paths(&path).any(|dir| executable_file(&dir.join(executable))),
        "required command is unavailable: {name}"
    );
    Ok(())
}

#[cfg(windows)]
fn executable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

#[cfg(not(windows))]
fn executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub(super) fn git_top(directory: Option<&Path>) -> Result<PathBuf> {
    let mut git = Command::new("git");
    if let Some(directory) = directory {
        git.arg("-C").arg(directory);
    }
    let output = adopter_platform::output(git.args(["rev-parse", "--show-toplevel"]))?;
    ensure!(output.status.success(), "Git checkout is unavailable");
    Ok(PathBuf::from(
        String::from_utf8(output.stdout)?.trim_end_matches(['\r', '\n']),
    ))
}

pub(super) fn rustup(argument: &str) -> Option<String> {
    let output = adopter_platform::output(Command::new("rustup").args(["show", argument])).ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout)
        .ok()?
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    (!value.is_empty()).then_some(value)
}

pub(super) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
