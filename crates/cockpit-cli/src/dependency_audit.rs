use crate::dependency_audit_verdict::{
    DependencyAuditVerdict, dependency_audit_report_verdict, dependency_audit_verdict,
};
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_git::{GitRepository, with_read_only_observation};
use serde::Deserialize;
use serde_json::json;
use std::cell::Cell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs};

mod scan_retry_rule;
use scan_retry_rule::may_retry_complete_empty_scan;

const AUDIT_PROBE_LIMIT: usize = 64 * 1024;
const AUDIT_REPORT_LIMIT: usize = 8 * 1024 * 1024;
const AUDIT_PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const AUDIT_SCAN_TIMEOUT: Duration = Duration::from_secs(300);

const AUDIT_VERSION: &str = "0.22.2";
const LOCKFILE_NOT_REGULAR: &str = "selected Cargo.lock must be a regular file";
const MAX_DATABASE_AGE_SECONDS: u64 = 7 * 24 * 60 * 60;

pub(crate) fn provision_and_run() -> i32 {
    let Some(source) = env::var_os("AUDIT_SOURCE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    else {
        return emit_pause(
            None,
            None,
            AuditPause::new(
                PauseReason::ProvisioningUnavailable,
                "audit source is missing",
            ),
            RetryRoute::Provisioned,
        );
    };
    if !fs::symlink_metadata(source.join("Cargo.lock"))
        .is_ok_and(|metadata| regular_audit_lockfile(&metadata))
    {
        return emit_pause(
            Some(&source),
            None,
            AuditPause::new(PauseReason::LockfileUnavailable, LOCKFILE_NOT_REGULAR),
            RetryRoute::Provisioned,
        );
    }
    let lock = match existing_lockfile(&source) {
        Ok(lock) => lock,
        Err(error) => {
            return emit_pause(
                Some(&source),
                None,
                AuditPause::new(PauseReason::LockfileUnavailable, format!("{error:#}")),
                RetryRoute::Provisioned,
            );
        }
    };
    match provision(&source) {
        Ok(code) => code,
        Err(pause) => emit_pause(
            Some(&source),
            Some(Digest::sha256_bytes(&lock)),
            pause,
            RetryRoute::Provisioned,
        ),
    }
}

fn prepare_provisioning_workspace() -> Result<(PathBuf, tempfile::TempDir)> {
    let runtime = PathBuf::from(env::var_os("AUDIT_RUNTIME").context("audit Runtime is missing")?);
    ensure!(
        runtime.is_absolute()
            && runtime.canonicalize().context("resolve audit Runtime")?
                == env::current_exe()?.canonicalize()?,
        "audit Runtime does not match the running executable"
    );
    let runner_temp = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let scratch = tempfile::Builder::new()
        .prefix("dependency-audit.")
        .tempdir_in(runner_temp)
        .context("prepare isolated dependency audit workspace")?;
    Ok((runtime, scratch))
}

fn provision(source: &Path) -> Result<i32, AuditPause> {
    let unavailable = |error: anyhow::Error| {
        AuditPause::new(PauseReason::ProvisioningUnavailable, format!("{error:#}"))
    };
    let (runtime, scratch) = prepare_provisioning_workspace().map_err(unavailable)?;
    let root = scratch
        .path()
        .canonicalize()
        .context("resolve isolated dependency audit workspace")
        .map_err(unavailable)?;
    let cargo_home = root.join("cargo");
    let tools = root.join("tools");
    let database = root.join("advisory-db");
    let configure = |command: &mut Command| {
        command.current_dir(&root).env("CARGO_HOME", &cargo_home);
        for key in ["RUSTFLAGS", "RUSTDOCFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
            command.env_remove(key);
        }
    };

    let mut install = Command::new("cargo");
    configure(&mut install);
    let installed = install
        .args([
            "install",
            "--locked",
            "--registry",
            "crates-io",
            "--version",
            AUDIT_VERSION,
            "--root",
        ])
        .arg(&tools)
        .arg("cargo-audit")
        .status();
    if !installed.as_ref().is_ok_and(|status| status.success()) {
        let detail = match installed {
            Ok(status) => format!("official cargo-audit installation exited with {status}"),
            Err(error) => format!("could not start official cargo-audit installation: {error}"),
        };
        return Err(AuditPause::new(PauseReason::ScannerUnavailable, detail));
    }
    let mut refresh = Command::new("git");
    configure(&mut refresh);
    let fresh = refresh
        .args([
            "clone",
            "--quiet",
            "--depth",
            "1",
            "https://github.com/RustSec/advisory-db.git",
        ])
        .arg(&database)
        .status()
        .is_ok_and(|status| status.success());
    let mut audit = Command::new(runtime);
    configure(&mut audit);
    audit
        .current_dir(source)
        .arg("__dependency-audit")
        .env("AI_COCKPIT_AUDIT_PROVISIONED", "1")
        .env(
            "AI_COCKPIT_CARGO_AUDIT_BIN",
            tools
                .join("bin")
                .join(format!("cargo-audit{}", env::consts::EXE_SUFFIX)),
        );
    if fresh {
        audit.env("AI_COCKPIT_RUSTSEC_DB", database);
    } else {
        audit.env_remove("AI_COCKPIT_RUSTSEC_DB");
        eprintln!("::warning::RustSec advisory database refresh failed");
    }
    let status = audit
        .status()
        .context("start audit Runtime")
        .map_err(unavailable)?;
    let code = status.code().unwrap_or(2);
    if code == 3 {
        println!(
            "::warning::Cargo.lock was not scanned. The operation is paused for a human decision."
        );
    }
    Ok(code)
}

#[derive(Deserialize)]
struct AuditReport {
    database: AdvisoryDatabase,
    vulnerabilities: Vulnerabilities,
}

#[derive(Deserialize)]
struct AdvisoryDatabase {
    #[serde(rename = "advisory-count")]
    advisory_count: usize,
}

#[derive(Deserialize)]
struct Vulnerabilities {
    found: bool,
    count: usize,
    list: Vec<serde_json::Value>,
}

fn configured_path(variable: &str, instructions: &str) -> Result<PathBuf> {
    let path = PathBuf::from(
        env::var_os(variable).with_context(|| format!("{variable} is required. {instructions}"))?,
    );
    ensure!(path.is_absolute(), "{variable} must be an absolute path");
    path.canonicalize()
        .with_context(|| format!("cannot access {variable} at {}", path.display()))
}

fn database_git(database: &Path, arguments: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    command.current_dir(database).args(arguments);
    let output = cockpit_agent::run_bounded_probe(
        command,
        AUDIT_PROBE_TIMEOUT,
        AUDIT_PROBE_LIMIT,
        AUDIT_PROBE_LIMIT,
    )
    .map_err(|error| anyhow::anyhow!("audit_database_git: {error}"))?;
    ensure!(
        output.status.success(),
        "cannot validate advisory database: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn fresh_database_revision(database: &Path) -> Result<Option<String>> {
    let root = database_git(database, &["rev-parse", "--show-toplevel"])?;
    ensure!(
        Path::new(&root).canonicalize()? == database && database.join("crates").is_dir(),
        "expected a RustSec advisory database Git checkout"
    );
    ensure!(
        database_git(
            database,
            &[
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored=matching"
            ]
        )?
        .is_empty(),
        "advisory database checkout is dirty"
    );
    let head = database_git(database, &["log", "-1", "--format=%H%n%ct"])?;
    let (revision, timestamp) = head
        .split_once('\n')
        .context("incomplete advisory database HEAD")?;
    let timestamp = timestamp.parse::<u64>()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let age = now
        .checked_sub(timestamp)
        .context("advisory database HEAD is future-dated")?;
    Ok((age <= MAX_DATABASE_AGE_SECONDS).then(|| revision.to_owned()))
}

enum AuditOutcome {
    Clean(serde_json::Value),
    Vulnerabilities(usize),
    Paused(Option<Digest>, AuditPause),
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    LockfileUnavailable,
    ProvisioningUnavailable,
    ScannerUnavailable,
    DatabaseMissing,
    DatabaseStale,
    DatabaseUnverifiable,
    ReportIncomplete,
    SourceSnapshotChanged,
}

impl PauseReason {
    fn exit_code(self) -> i32 {
        match self {
            Self::DatabaseMissing | Self::DatabaseStale => 3,
            _ => 2,
        }
    }

    fn action(self) -> &'static str {
        match self {
            Self::LockfileUnavailable => "restore_lockfile_and_retry",
            Self::ProvisioningUnavailable => "restore_provisioning_and_retry",
            Self::ScannerUnavailable => "provision_and_retry",
            Self::DatabaseMissing | Self::DatabaseStale | Self::DatabaseUnverifiable => {
                "refresh_and_retry"
            }
            Self::ReportIncomplete => "retry_audit",
            Self::SourceSnapshotChanged => "start_new_audit",
        }
    }

    fn recommendation(self, language: &str) -> &'static str {
        match (self, language) {
            (Self::LockfileUnavailable, "zh") => "恢复所选修订的有效 Cargo.lock。",
            (Self::LockfileUnavailable, "ja") => {
                "選択したリビジョンの有効な Cargo.lock を復元してください。"
            }
            (Self::LockfileUnavailable, _) => {
                "Restore the valid Cargo.lock for the selected revision."
            }
            (Self::ProvisioningUnavailable, "zh") => "请负责的维护者恢复报告中指出的作业前提。",
            (Self::ProvisioningUnavailable, "ja") => {
                "報告されたジョブの前提条件を担当のメンテナーに復旧してもらってください。"
            }
            (Self::ProvisioningUnavailable, _) => {
                "Have the responsible maintainer restore the reported job prerequisite."
            }
            (Self::ScannerUnavailable, "zh") => "准备门禁指定版本的 cargo-audit。",
            (Self::ScannerUnavailable, "ja") => {
                "ゲートが指定するバージョンの cargo-audit を用意してください。"
            }
            (Self::ScannerUnavailable, _) => {
                "Use the pinned cargo-audit tool, then rerun the same audit."
            }
            (Self::SourceSnapshotChanged, "zh") => "源快照已变化。对当前检出启动新扫描。",
            (Self::SourceSnapshotChanged, "ja") => {
                "ソースが変更されました。現在のチェックアウトで新しい監査を開始してください。"
            }
            (Self::SourceSnapshotChanged, _) => {
                "The source changed. Start a new audit for the current checkout."
            }
            (Self::ReportIncomplete, "zh") => {
                "使用指定版本的扫描器与当前数据库重查一次；如果报告仍不完整，将本次记录交给负责的维护者。"
            }
            (Self::ReportIncomplete, "ja") => {
                "指定バージョンのスキャナーと最新のデータベースで一度再確認してください。結果が不完全なままなら、この記録を担当のメンテナーに引き継いでください。"
            }
            (Self::ReportIncomplete, _) => {
                "Rerun the same audit once with the pinned scanner and current database. If it remains incomplete, keep the operation paused and hand off this record to the responsible maintainer."
            }
            (_, "zh") => "使用配置的可信来源提供当前、干净的 RustSec 公告数据库。",
            (_, "ja") => {
                "設定済みの信頼できる取得元から、最新で変更のない RustSec アドバイザリーデータベースを用意してください。"
            }
            (_, _) => {
                "Provide a current clean RustSec advisory database from the configured trusted source, then rerun the same audit."
            }
        }
    }
}

struct AuditPause {
    reason: PauseReason,
    detail: Box<str>,
    evidence: Option<serde_json::Value>,
    automatic_retry: Option<serde_json::Value>,
    recovery_decision: Option<serde_json::Value>,
}

impl AuditPause {
    fn new(reason: PauseReason, detail: impl Into<String>) -> Self {
        Self {
            reason,
            detail: detail.into().into_boxed_str(),
            evidence: None,
            automatic_retry: None,
            recovery_decision: None,
        }
    }

    fn with_output(mut self, output: &Output) -> Self {
        self.evidence = Some(scanner_evidence(output));
        self
    }
}

fn scanner_evidence(output: &Output) -> serde_json::Value {
    json!({
            "exitCode": output.status.code(),
            "exitStatus": output.status.to_string(),
            "stdoutBytes": output.stdout.len(),
            "stdoutDigest": Digest::sha256_bytes(&output.stdout).to_string(),
            "stderrBytes": output.stderr.len(),
            "stderrDigest": Digest::sha256_bytes(&output.stderr).to_string(),
    })
}

#[derive(Clone, Copy)]
enum RetryRoute {
    Local,
    Provisioned,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSourceSnapshot {
    pub repository_id: Digest,
    pub checkout: PathBuf,
    pub git_common_dir: PathBuf,
    pub worktree_git_dir: PathBuf,
    pub head: String,
    pub index_digest: String,
}

fn audit_source_snapshot(root: &Path) -> Option<AuditSourceSnapshot> {
    const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
    with_read_only_observation(|| {
        let checkout = root.canonicalize().ok()?;
        let repo = GitRepository::discover(&checkout).ok()?;
        let topology = repo.topology().ok()?;
        let snapshot = repo.source_snapshot_bounded(MAX_SOURCE_BYTES).ok()?;
        let flags = repo.index_flags_bounded(MAX_SOURCE_BYTES).ok()?;
        if topology.repository_root != checkout
            || !snapshot.changed_paths.is_empty()
            || topology.head != snapshot.head
            || !flags.success
            || !fs::symlink_metadata(checkout.join("Cargo.lock"))
                .is_ok_and(|metadata| metadata.is_file())
            || !flags
                .stdout
                .split(|byte| *byte == 0)
                .any(|entry| entry == b"H Cargo.lock")
            || !flags
                .stdout
                .split(|byte| *byte == 0)
                .filter(|entry| !entry.is_empty())
                .all(|entry| entry.starts_with(b"H "))
        {
            return None;
        }
        let head = snapshot.head?;
        repo.require_commit_oid_bounded(&head, 256).ok()?;
        Some(AuditSourceSnapshot {
            repository_id: cockpit_repository::repository_id(&checkout),
            checkout,
            git_common_dir: topology.common_dir,
            worktree_git_dir: topology.git_dir,
            head,
            index_digest: snapshot.tree_digest,
        })
    })
}

struct AuditAttempt {
    snapshot: AuditSourceSnapshot,
    identity: tempfile::TempDir,
    continuation_requested: Cell<bool>,
}

impl AuditAttempt {
    fn begin(root: &Path) -> Option<Self> {
        Some(Self {
            snapshot: audit_source_snapshot(root)?,
            identity: tempfile::Builder::new().prefix("audit-").tempdir().ok()?,
            continuation_requested: Cell::new(false),
        })
    }

    fn id(&self) -> Option<&str> {
        self.identity.path().file_name()?.to_str()
    }
}

pub struct AuditRecoveryRequest<'a> {
    pub checkout: &'a Path,
    pub source_snapshot: &'a AuditSourceSnapshot,
    pub attempt_id: &'a str,
    pub lockfile_digest: &'a Digest,
    pub operation: &'static str,
    pub reason: PauseReason,
    pub reason_detail: &'a str,
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditRecoveryAction {
    KeepPaused,
    RetrySameLockfile,
}

pub struct AuditRecoveryDecision<'a> {
    request: &'a AuditRecoveryRequest<'a>,
    action: AuditRecoveryAction,
    rationale: &'a str,
}

impl<'a> AuditRecoveryRequest<'a> {
    pub fn decide(
        &'a self,
        action: AuditRecoveryAction,
        rationale: &'a str,
    ) -> AuditRecoveryDecision<'a> {
        AuditRecoveryDecision {
            request: self,
            action,
            rationale,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditContinuationPolicy {
    Disabled,
    AllowUnavailableDatabaseV1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditContinuationAction {
    ContinueUnscanned,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditContinuationScope<'a> {
    pub source_snapshot: &'a AuditSourceSnapshot,
    pub attempt_id: &'a str,
    pub lockfile_digest: &'a Digest,
    pub operation: &'static str,
    pub reason: PauseReason,
    pub policy: AuditContinuationPolicy,
    pub action: AuditContinuationAction,
}

impl AuditContinuationScope<'_> {
    pub fn digest(&self) -> Result<Digest, serde_json::Error> {
        cockpit_protocol::digest_json(&("ai-cockpit/dependency-audit-continuation/v1", self))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditContinuationRole {
    DependencyRiskApprover,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditContinuationApprovalState {
    Active,
    Revoked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditBlockingFindings {
    NoneKnown,
    BlockingOrUnverified,
}

pub struct AuditContinuationApproval {
    pub scope_digest: Digest,
    pub approval_id: String,
    pub source_event_id: String,
    pub authenticated_subject: String,
    pub role: AuditContinuationRole,
    pub state: AuditContinuationApprovalState,
    pub blocking_findings: AuditBlockingFindings,
    pub issued_at_millis: i64,
    pub expires_at_millis: i64,
    pub rationale: String,
}

impl AuditContinuationApproval {
    fn valid_for(&self, digest: &Digest) -> bool {
        self.scope_digest == *digest
            && self.role == AuditContinuationRole::DependencyRiskApprover
            && self.state == AuditContinuationApprovalState::Active
            && self.blocking_findings == AuditBlockingFindings::NoneKnown
            && self.issued_at_millis >= 0
            && audit_time_millis()
                .is_some_and(|now| self.issued_at_millis <= now && now < self.expires_at_millis)
            && [
                self.approval_id.as_str(),
                self.source_event_id.as_str(),
                self.authenticated_subject.as_str(),
                self.rationale.as_str(),
            ]
            .into_iter()
            .all(|value| !value.trim().is_empty() && value.len() <= 1024)
    }
}

fn audit_time_millis() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}

pub trait AuditRecoveryHost {
    fn verified_decision<'a>(
        &self,
        request: &'a AuditRecoveryRequest<'a>,
    ) -> Option<AuditRecoveryDecision<'a>>;

    fn continuation_policy(&self, _request: &AuditRecoveryRequest<'_>) -> AuditContinuationPolicy {
        AuditContinuationPolicy::Disabled
    }

    fn verified_continuation(
        &self,
        _scope: &AuditContinuationScope<'_>,
    ) -> Option<AuditContinuationApproval> {
        None
    }

    fn consume_continuation_once(
        &self,
        _scope: &AuditContinuationScope<'_>,
        _approval: &AuditContinuationApproval,
    ) -> bool {
        false
    }
}

fn regular_audit_lockfile(metadata: &fs::Metadata) -> bool {
    let regular = metadata.is_file() && !metadata.file_type().is_symlink();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        regular && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    }
    #[cfg(not(windows))]
    regular
}

#[cfg(any(unix, windows))]
fn open_audit_lockfile(path: &Path) -> Result<fs::File> {
    let selected = fs::symlink_metadata(path).context("cannot read required Cargo.lock")?;
    ensure!(regular_audit_lockfile(&selected), LOCKFILE_NOT_REGULAR);

    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options
        .open(path)
        .context("cannot read required Cargo.lock")?;
    let opened = file
        .metadata()
        .context("cannot read required Cargo.lock metadata")?;
    ensure!(regular_audit_lockfile(&opened), LOCKFILE_NOT_REGULAR);
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open_audit_lockfile(_: &Path) -> Result<fs::File> {
    anyhow::bail!("no-follow Cargo.lock observation is unavailable on this platform")
}

fn existing_lockfile(root: &Path) -> Result<Vec<u8>> {
    let mut lock = Vec::new();
    open_audit_lockfile(&root.join("Cargo.lock"))?
        .read_to_end(&mut lock)
        .context("cannot read required Cargo.lock")?;
    let document: toml::Value =
        toml::from_str(std::str::from_utf8(&lock).context("invalid Cargo.lock encoding")?)
            .context("invalid Cargo.lock TOML")?;
    ensure!(
        document
            .get("package")
            .and_then(toml::Value::as_array)
            .is_some_and(|packages| {
                !packages.is_empty()
                    && packages.iter().all(|package| {
                        ["name", "version"].iter().all(|key| {
                            package
                                .get(key)
                                .and_then(toml::Value::as_str)
                                .is_some_and(|value| !value.is_empty())
                        })
                    })
            })
            && document.get("version").is_none_or(|version| {
                version
                    .as_integer()
                    .is_some_and(|version| (1..=4).contains(&version))
            }),
        "invalid Cargo.lock package inventory or format version"
    );
    Ok(lock)
}

fn audit(root: &Path) -> AuditOutcome {
    let lock = match existing_lockfile(root) {
        Ok(lock) => lock,
        Err(error) => {
            return AuditOutcome::Paused(
                None,
                AuditPause::new(PauseReason::LockfileUnavailable, format!("{error:#}")),
            );
        }
    };
    let digest = Digest::sha256_bytes(&lock);
    match scan(
        &lock,
        ScanMode::Initial {
            checkout: root,
            digest: &digest,
        },
    ) {
        Ok(result) => result,
        Err(pause) => AuditOutcome::Paused(Some(digest), pause),
    }
}

enum ScanMode<'a> {
    Initial {
        checkout: &'a Path,
        digest: &'a Digest,
    },
    AuthorizedRetry,
}

fn scan(lock: &[u8], mode: ScanMode<'_>) -> Result<AuditOutcome, AuditPause> {
    let scanner_unavailable =
        |detail: String| AuditPause::new(PauseReason::ScannerUnavailable, detail);
    let scanner = configured_path(
        "AI_COCKPIT_CARGO_AUDIT_BIN",
        &format!("Provision official cargo-audit with cargo install cargo-audit --version {AUDIT_VERSION} --locked."),
    )
    .map_err(|error| scanner_unavailable(format!("{error:#}")))?;
    let temp = tempfile::tempdir().map_err(|error| {
        scanner_unavailable(format!(
            "cannot prepare isolated cargo-audit directory: {error}"
        ))
    })?;
    let lock_path = temp.path().join("Cargo.lock");
    fs::write(&lock_path, lock).map_err(|error| {
        scanner_unavailable(format!(
            "cannot prepare the bound Cargo.lock for scanning: {error}"
        ))
    })?;
    let command = || {
        let mut process = Command::new(&scanner);
        process
            .current_dir(temp.path())
            .env("CARGO_HOME", temp.path())
            .env("CARGO_NET_OFFLINE", "true");
        process
    };
    let mut version_probe = command();
    version_probe.arg("--version");
    let version = cockpit_agent::run_bounded_probe(
        version_probe,
        AUDIT_PROBE_TIMEOUT,
        AUDIT_PROBE_LIMIT,
        AUDIT_PROBE_LIMIT,
    )
    .map_err(|error| scanner_unavailable(format!("audit_scanner_version: {error}")))?;
    let expected_version = format!("cargo-audit {AUDIT_VERSION}");
    if !version.status.success()
        || String::from_utf8_lossy(&version.stdout).trim() != expected_version
    {
        return Err(
            scanner_unavailable(format!("could not confirm {expected_version}"))
                .with_output(&version),
        );
    }
    let database_missing = || {
        AuditPause::new(
            PauseReason::DatabaseMissing,
            "RustSec advisory database is unavailable",
        )
    };
    let database = env::var_os("AI_COCKPIT_RUSTSEC_DB")
        .map(PathBuf::from)
        .ok_or_else(database_missing)?;
    if !database.is_absolute() {
        return Err(AuditPause::new(
            PauseReason::DatabaseUnverifiable,
            "AI_COCKPIT_RUSTSEC_DB must be an absolute path",
        ));
    }
    let database = database.canonicalize().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            database_missing()
        } else {
            AuditPause::new(
                PauseReason::DatabaseUnverifiable,
                format!("cannot access RustSec advisory database: {error}"),
            )
        }
    })?;
    let Some(database_revision) = fresh_database_revision(&database).map_err(|error| {
        AuditPause::new(PauseReason::DatabaseUnverifiable, format!("{error:#}"))
    })?
    else {
        return Err(AuditPause::new(
            PauseReason::DatabaseStale,
            "advisory database HEAD is stale",
        ));
    };
    let scan_deadline = Instant::now() + AUDIT_SCAN_TIMEOUT;
    let run_scan = || {
        let mut process = command();
        process
            .args(["audit", "--no-fetch", "--json", "--db"])
            .arg(&database)
            .arg("--file")
            .arg(&lock_path)
            .arg("--no-yanked");
        cockpit_agent::run_bounded_probe(
            process,
            scan_deadline.saturating_duration_since(Instant::now()),
            AUDIT_REPORT_LIMIT,
            AUDIT_PROBE_LIMIT,
        )
        .map_err(|error| scanner_unavailable(format!("audit_scanner_run: {error}")))
    };
    let classify = |output: Output| {
        let outcome = classify_scan(&output)?;
        if matches!(outcome, AuditOutcome::Clean(_)) {
            if fresh_database_revision(&database).ok().flatten().as_deref()
                != Some(database_revision.as_str())
            {
                return Err(AuditPause::new(
                    PauseReason::DatabaseUnverifiable,
                    "advisory database changed during scan or could not be verified",
                )
                .with_output(&output));
            }
            if let ScanMode::Initial { checkout, digest } = mode {
                require_bound_lockfile(checkout, digest)
                    .map_err(|pause| pause.with_output(&output))?;
            }
        }
        Ok(outcome)
    };
    let first = run_scan()?;
    if may_retry_complete_empty_scan!(
        mode,
        first.status.code(),
        first.stdout.as_slice(),
        first.stderr.as_slice(),
        fresh_database_revision(&database).ok().flatten().as_deref(),
        database_revision.as_str(),
        Instant::now(),
        scan_deadline,
        |bytes: &[u8]| bytes.is_empty(),
        |left: &str, right: &str| left == right
    ) {
        let retry = json!({
            "reasonCode": "empty_scanner_output",
            "databaseRevision": database_revision,
            "lockfileDigest": Digest::sha256_bytes(lock).to_string(),
            "firstScannerEvidence": scanner_evidence(&first),
        });
        eprintln!("dependency audit automatic recheck: {retry}");
        return run_scan().and_then(classify).map_err(|mut pause| {
            pause.automatic_retry = Some(retry);
            pause
        });
    }
    classify(first)
}

fn classify_scan(output: &Output) -> Result<AuditOutcome, AuditPause> {
    let incomplete =
        |detail| AuditPause::new(PauseReason::ReportIncomplete, detail).with_output(output);
    let report: AuditReport = serde_json::from_slice(&output.stdout)
        .map_err(|_| incomplete("cargo-audit did not return a complete JSON report"))?;
    match dependency_audit_report_verdict!(report, output.status.code()) {
        DependencyAuditVerdict::Clean => Ok(AuditOutcome::Clean(scanner_evidence(output))),
        DependencyAuditVerdict::Vulnerabilities(count) => {
            println!("{}", String::from_utf8_lossy(&output.stdout));
            Ok(AuditOutcome::Vulnerabilities(count))
        }
        DependencyAuditVerdict::InconsistentReport => Err(incomplete(
            "cargo-audit reported an empty database or inconsistent findings",
        )),
        DependencyAuditVerdict::StatusMismatch => Err(incomplete(
            "cargo-audit exit status disagrees with the report",
        )),
    }
}

fn emit_pause(
    root: Option<&Path>,
    lockfile_digest: Option<Digest>,
    pause: AuditPause,
    route: RetryRoute,
) -> i32 {
    let operation = audit_operation();
    let executable = env::current_exe().unwrap_or_else(|_| PathBuf::from("ai-cockpit"));
    let retry = match route {
        RetryRoute::Local => json!({
            "kind": "repository_command",
            "cwd": root,
            "argv": [executable, PathBuf::from("__dependency-audit")],
        }),
        RetryRoute::Provisioned => json!({"kind": "rerun_same_workflow_job"}),
    };
    let language = crate::output_language(None);
    let (keep_paused, instruction) = match (route, language) {
        (RetryRoute::Local, "zh") => (
            "保持本次操作暂停即可结束当前交互。保留本次 JSON 输出和标准错误，重查结果另存。",
            "恢复前提后，在同一检出中重新运行 ai-cockpit __dependency-audit。",
        ),
        (RetryRoute::Local, "ja") => (
            "今回の処理は保留のまま終了できます。この実行の JSON 出力と標準エラーを保存し、再確認の結果は別に記録してください。",
            "前提条件が回復したら、同じチェックアウトで ai-cockpit __dependency-audit を再実行してください。",
        ),
        (RetryRoute::Local, _) => (
            "Keep this attempt paused and end the interaction. Keep its JSON output and standard error, and save the retry output separately.",
            "After the prerequisite is restored, rerun ai-cockpit __dependency-audit in the same checkout.",
        ),
        (RetryRoute::Provisioned, "zh") => (
            "保持本次操作暂停即可结束当前交互。保留当前失败作业的日志，作为本次审计证据。",
            "稍后对同一修订重新运行失败的依赖审计作业，让现有步骤重新准备扫描工具和数据。",
        ),
        (RetryRoute::Provisioned, "ja") => (
            "今回の処理は保留のまま終了できます。失敗したジョブのログを今回の監査証拠として保存してください。",
            "同じリビジョンで失敗した依存関係監査ジョブを再実行してください。既存の手順でツールとデータを再準備します。",
        ),
        (RetryRoute::Provisioned, _) => (
            "Keep this attempt paused and end the interaction. Keep the failed job log as the evidence of this audit attempt.",
            "Rerun the failed dependency audit job for the same revision so its existing provisioning step can run again.",
        ),
    };
    eprintln!(
        "🟡 Cargo.lock was not scanned to a verified result: {}",
        pause.detail
    );
    eprintln!("Operation paused: {operation}");
    if let Some(root) = root {
        eprintln!("Scope: {}/Cargo.lock", root.display());
    }
    let lockfile_digest = lockfile_digest.map(|digest| digest.to_string());
    if let Some(digest) = &lockfile_digest {
        eprintln!("Lockfile SHA-256: {digest}");
    }
    let recommendation = pause.reason.recommendation(language);
    eprintln!("{keep_paused}");
    eprintln!("{recommendation} {instruction}");
    let mut report = json!({
        "schemaVersion": 1,
        "state": "needs_human_decision",
        "severity": "warning",
        "reason": pause.detail,
        "reasonCode": pause.reason,
        "operation": operation,
        "repository": root,
        "lockfileDigest": lockfile_digest,
        "scanned": false,
        "scanState": "unknown",
        "disposition": "paused",
        "mayContinue": false,
        "availableActions": [pause.reason.action(), "keep_paused"],
        "keepPaused": keep_paused,
        "retry": retry,
        "recommendation": format!("{recommendation} {instruction}"),
        "scannerEvidence": pause.evidence,
        "automaticRetry": pause.automatic_retry,
    });
    if let Some(decision) = pause.recovery_decision {
        report["recoveryDecision"] = decision;
    }
    println!("{report}");
    pause.reason.exit_code()
}

fn audit_operation() -> &'static str {
    match env::var("AI_COCKPIT_AUDIT_OPERATION").as_deref() {
        Ok("pull_request") => "pull_request",
        Ok("push") => "main_push",
        Ok("release") => "release",
        _ => "local_dependency_audit",
    }
}

enum AuditRecovery {
    BoundInputChanged(AuditPause),
    KeptPaused(serde_json::Value),
    AuthorizedContinuation(serde_json::Value),
    Retried(Result<AuditOutcome, AuditPause>),
}

fn recover_incomplete(
    attempt: &AuditAttempt,
    digest: &Digest,
    pause: &AuditPause,
    host: &dyn AuditRecoveryHost,
    rescan: impl FnOnce(&[u8]) -> Result<AuditOutcome, AuditPause>,
) -> Option<AuditRecovery> {
    let source = &attempt.snapshot;
    let checkout = source.checkout.as_path();
    let require_current_input = || {
        require_bound_lockfile(checkout, digest)?;
        if audit_source_snapshot(checkout).as_ref() != Some(source) {
            return Err(AuditPause::new(
                PauseReason::SourceSnapshotChanged,
                "source snapshot no longer matches the paused audit attempt",
            ));
        }
        Ok(())
    };
    if let Err(changed) = require_current_input() {
        return Some(AuditRecovery::BoundInputChanged(changed));
    }
    let request = AuditRecoveryRequest {
        checkout,
        source_snapshot: source,
        attempt_id: attempt.id()?,
        lockfile_digest: digest,
        operation: audit_operation(),
        reason: pause.reason,
        reason_detail: &pause.detail,
    };
    let Some(decision) = host.verified_decision(&request) else {
        return recover_unscanned(attempt, &request, pause, host, require_current_input);
    };
    if !std::ptr::eq(decision.request, &request)
        || decision.rationale.trim().is_empty()
        || decision.rationale.len() > 1024
    {
        return None;
    }
    if let Err(changed) = require_current_input() {
        return Some(AuditRecovery::BoundInputChanged(changed));
    }
    let recovery_decision = json!({
        "action": decision.action,
        "rationale": decision.rationale,
        "operation": request.operation,
        "checkout": request.checkout,
        "sourceSnapshot": request.source_snapshot,
        "attemptId": request.attempt_id,
        "lockfileDigest": request.lockfile_digest,
        "reasonCode": request.reason,
        "originalReason": request.reason_detail,
        "originalScanned": false,
        "originalMayContinue": false,
        "originalScannerEvidence": pause.evidence,
        "originalAutomaticRetry": pause.automatic_retry,
    });
    eprintln!("dependency audit recovery decision: {recovery_decision}");
    if matches!(decision.action, AuditRecoveryAction::KeepPaused) {
        return Some(AuditRecovery::KeptPaused(recovery_decision));
    }
    let result = retry_bound_lockfile(checkout, digest, rescan).and_then(|outcome| {
        if let AuditOutcome::Clean(evidence) = &outcome
            && audit_source_snapshot(checkout).as_ref() != Some(source)
        {
            let mut pause = AuditPause::new(
                PauseReason::SourceSnapshotChanged,
                "source snapshot changed during the authorized rescan",
            );
            pause.evidence = Some(evidence.clone());
            return Err(pause);
        }
        Ok(outcome)
    });
    Some(AuditRecovery::Retried(result.map_err(|mut retry_pause| {
        retry_pause.recovery_decision = Some(recovery_decision);
        retry_pause
    })))
}

fn recover_unscanned(
    attempt: &AuditAttempt,
    request: &AuditRecoveryRequest<'_>,
    pause: &AuditPause,
    host: &dyn AuditRecoveryHost,
    require_current_input: impl Fn() -> Result<(), AuditPause>,
) -> Option<AuditRecovery> {
    if !matches!(
        pause.reason,
        PauseReason::DatabaseMissing | PauseReason::DatabaseStale
    ) || pause.evidence.is_some()
        || pause.automatic_retry.is_some()
    {
        return None;
    }
    let policy = host.continuation_policy(request);
    if policy != AuditContinuationPolicy::AllowUnavailableDatabaseV1 {
        return None;
    }
    let scope = AuditContinuationScope {
        source_snapshot: request.source_snapshot,
        attempt_id: request.attempt_id,
        lockfile_digest: request.lockfile_digest,
        operation: request.operation,
        reason: request.reason,
        policy,
        action: AuditContinuationAction::ContinueUnscanned,
    };
    let digest = scope.digest().ok()?;
    let approval = host.verified_continuation(&scope)?;
    if !approval.valid_for(&digest) {
        return None;
    }
    if let Err(changed) = require_current_input() {
        return Some(AuditRecovery::BoundInputChanged(changed));
    }
    if attempt.continuation_requested.replace(true)
        || !host.consume_continuation_once(&scope, &approval)
    {
        return None;
    }
    let mut decision = json!({
        "action": scope.action,
        "policy": scope.policy,
        "scopeDigest": digest,
        "operation": scope.operation,
        "reasonCode": scope.reason,
        "attemptId": scope.attempt_id,
        "sourceSnapshot": scope.source_snapshot,
        "lockfileDigest": scope.lockfile_digest,
        "approvalId": approval.approval_id,
        "sourceEventId": approval.source_event_id,
        "authenticatedSubject": approval.authenticated_subject,
        "role": approval.role,
        "issuedAtMillis": approval.issued_at_millis,
        "expiresAtMillis": approval.expires_at_millis,
        "rationale": approval.rationale,
    });
    let policy_current = host.continuation_policy(request) == policy;
    if let Err(mut changed) = require_current_input() {
        decision["consumptionDisposition"] = json!("input_changed_after_consumption");
        changed.recovery_decision = Some(decision);
        return Some(AuditRecovery::BoundInputChanged(changed));
    }
    if !policy_current || !approval.valid_for(&digest) {
        decision["consumptionDisposition"] = json!("authorization_no_longer_current");
        return Some(AuditRecovery::KeptPaused(decision));
    }
    decision["consumptionDisposition"] = json!("consumed");
    Some(AuditRecovery::AuthorizedContinuation(decision))
}

fn emit_authorized_continuation(
    root: &Path,
    digest: Option<Digest>,
    pause: AuditPause,
    decision: serde_json::Value,
) -> i32 {
    eprintln!("Cargo.lock is unscanned; a verified one-time decision permits this operation.");
    println!(
        "{}",
        json!({
            "schemaVersion": 1,
            "state": "authorized_continuation",
            "severity": "warning",
            "reason": pause.detail,
            "reasonCode": pause.reason,
            "operation": audit_operation(),
            "repository": root,
            "lockfileDigest": digest.map(|digest| digest.to_string()),
            "scanned": false,
            "scanState": "unknown",
            "disposition": "authorized_continuation",
            "mayContinue": true,
            "recoveryDecision": decision,
        })
    );
    0
}

fn require_bound_lockfile(checkout: &Path, digest: &Digest) -> Result<Vec<u8>, AuditPause> {
    let bytes = existing_lockfile(checkout)
        .map_err(|error| AuditPause::new(PauseReason::LockfileUnavailable, format!("{error:#}")))?;
    let observed = Digest::sha256_bytes(&bytes);
    if observed != *digest {
        return Err(AuditPause::new(
            PauseReason::LockfileUnavailable,
            format!("Cargo.lock changed: requested {digest}, observed {observed}"),
        ));
    }
    Ok(bytes)
}

fn retry_bound_lockfile(
    checkout: &Path,
    digest: &Digest,
    rescan: impl FnOnce(&[u8]) -> Result<AuditOutcome, AuditPause>,
) -> Result<AuditOutcome, AuditPause> {
    let lock = require_bound_lockfile(checkout, digest)?;
    match rescan(&lock)? {
        AuditOutcome::Clean(evidence) => match require_bound_lockfile(checkout, digest) {
            Ok(_) => Ok(AuditOutcome::Clean(evidence)),
            Err(mut pause) => {
                pause.evidence = Some(evidence);
                Err(pause)
            }
        },
        blocked => Ok(blocked),
    }
}

pub(crate) fn run(
    mut arguments: impl Iterator<Item = std::ffi::OsString>,
    host: Option<&dyn AuditRecoveryHost>,
) -> i32 {
    if arguments.next().is_some() {
        eprintln!("usage: ai-cockpit __dependency-audit");
        return 2;
    }
    let result = env::current_dir()
        .context("resolve audit checkout")
        .map(|root| {
            let attempt = host.and_then(|_| AuditAttempt::begin(&root));
            let outcome = audit(&root);
            (root, attempt, outcome)
        });
    match result {
        Ok((_, _, AuditOutcome::Clean(_))) => {
            println!("dependency audit passed");
            0
        }
        Ok((_, _, AuditOutcome::Vulnerabilities(count))) => {
            eprintln!("known dependency vulnerabilities: {count}");
            1
        }
        Ok((root, attempt, AuditOutcome::Paused(digest, mut pause))) => {
            let route = if env::var_os("AI_COCKPIT_AUDIT_PROVISIONED").as_deref()
                == Some(std::ffi::OsStr::new("1"))
            {
                RetryRoute::Provisioned
            } else {
                RetryRoute::Local
            };
            let retry = host.and_then(|host| {
                recover_incomplete(attempt.as_ref()?, digest.as_ref()?, &pause, host, |lock| {
                    scan(lock, ScanMode::AuthorizedRetry)
                })
            });
            match retry {
                Some(AuditRecovery::Retried(Ok(AuditOutcome::Clean(_)))) => {
                    println!("dependency audit passed on a new scan");
                    0
                }
                Some(AuditRecovery::Retried(Ok(AuditOutcome::Vulnerabilities(count)))) => {
                    eprintln!("known dependency vulnerabilities: {count}");
                    1
                }
                Some(AuditRecovery::Retried(Err(retry_pause))) => {
                    emit_pause(Some(&root), digest, retry_pause, route)
                }
                Some(AuditRecovery::BoundInputChanged(changed)) => {
                    eprintln!("trusted audit recovery was not applied: {}", changed.detail);
                    pause.recovery_decision = changed.recovery_decision;
                    emit_pause(Some(&root), digest, pause, route)
                }
                Some(AuditRecovery::AuthorizedContinuation(decision)) => {
                    emit_authorized_continuation(&root, digest, pause, decision)
                }
                Some(AuditRecovery::KeptPaused(decision)) => {
                    pause.recovery_decision = Some(decision);
                    emit_pause(Some(&root), digest, pause, route)
                }
                _ => emit_pause(Some(&root), digest, pause, route),
            }
        }
        Err(error) => {
            eprintln!("dependency audit incomplete: {error:#}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_audit_json_verdict_preserves_exact_observed_fields() {
        for (advisory_count, count, found, list_count, status, expected) in [
            (2, 0, false, 0, Some(0), "clean"),
            (2, 1, true, 1, Some(1), "vulnerabilities"),
            (0, 0, false, 0, Some(0), "inconsistent"),
            (2, 1, true, 0, Some(1), "inconsistent"),
            (2, 0, false, 1, Some(0), "inconsistent"),
            (2, 1, false, 1, Some(0), "inconsistent"),
            (2, 0, true, 0, Some(1), "inconsistent"),
            (2, 0, false, 0, Some(1), "status_mismatch"),
            (2, 1, true, 1, Some(0), "status_mismatch"),
            (2, 0, false, 0, None, "status_mismatch"),
            (2, 1, true, 1, Some(2), "status_mismatch"),
        ] {
            let list = vec![serde_json::json!({"id":"inert-fixture"}); list_count];
            let bytes = serde_json::to_vec(&serde_json::json!({
                "database":{"advisory-count":advisory_count},
                "vulnerabilities":{"found":found,"count":count,"list":list}
            }))
            .unwrap();
            let report: AuditReport = serde_json::from_slice(&bytes).unwrap();
            let actual = match dependency_audit_report_verdict!(report, status) {
                DependencyAuditVerdict::Clean => "clean",
                DependencyAuditVerdict::Vulnerabilities(observed) => {
                    assert_eq!(observed, count);
                    "vulnerabilities"
                }
                DependencyAuditVerdict::InconsistentReport => "inconsistent",
                DependencyAuditVerdict::StatusMismatch => "status_mismatch",
            };
            assert_eq!(actual, expected);
        }
        for invalid in [
            r#"{"database":{},"vulnerabilities":{"found":false,"count":0,"list":[]}}"#,
            r#"{"database":{"advisory-count":-1},"vulnerabilities":{"found":false,"count":0,"list":[]}}"#,
            r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":false,"count":"0","list":[]}}"#,
            r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":false,"count":0,"list":{}}}"#,
        ] {
            assert!(serde_json::from_str::<AuditReport>(invalid).is_err());
        }
    }

    const FIXTURE_LOCK: &[u8] =
        b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.3\"\n";

    fn git_fixture(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn committed_checkout(root: &Path) {
        fs::create_dir_all(root).unwrap();
        fs::write(root.join("Cargo.lock"), FIXTURE_LOCK).unwrap();
        git_fixture(root, &["init", "-q"]);
        git_fixture(root, &["add", "Cargo.lock"]);
        git_fixture(root, &["commit", "-qm", "audit input"]);
    }

    struct Host(Option<AuditRecoveryAction>);

    impl AuditRecoveryHost for Host {
        fn verified_decision<'a>(
            &self,
            request: &'a AuditRecoveryRequest<'a>,
        ) -> Option<AuditRecoveryDecision<'a>> {
            assert!(request.checkout.is_absolute());
            assert!(matches!(request.reason, PauseReason::DatabaseMissing));
            self.0
                .map(|action| request.decide(action, "test-verified recovery reason"))
        }
    }

    struct OtherRequestHost;

    impl AuditRecoveryHost for OtherRequestHost {
        fn verified_decision<'a>(
            &self,
            _: &'a AuditRecoveryRequest<'a>,
        ) -> Option<AuditRecoveryDecision<'a>> {
            static DIGEST: std::sync::LazyLock<Digest> =
                std::sync::LazyLock::new(|| Digest::sha256_bytes(b"another lockfile"));
            static SOURCE: std::sync::LazyLock<AuditSourceSnapshot> =
                std::sync::LazyLock::new(|| AuditSourceSnapshot {
                    repository_id: Digest::sha256_bytes(b"other repository"),
                    checkout: "unrelated-checkout".into(),
                    git_common_dir: "other-common".into(),
                    worktree_git_dir: "other-git".into(),
                    head: "other-head".into(),
                    index_digest: "other-index".into(),
                });
            static REQUEST: std::sync::LazyLock<AuditRecoveryRequest<'static>> =
                std::sync::LazyLock::new(|| AuditRecoveryRequest {
                    checkout: Path::new("unrelated-checkout"),
                    source_snapshot: &SOURCE,
                    attempt_id: "different-attempt",
                    lockfile_digest: &DIGEST,
                    operation: "release",
                    reason: PauseReason::DatabaseMissing,
                    reason_detail: "different report",
                });
            Some(REQUEST.decide(AuditRecoveryAction::RetrySameLockfile, "test reason"))
        }
    }

    #[test]
    fn only_a_matching_verified_retry_rescans_the_exact_lockfile() {
        let repo = tempfile::tempdir().unwrap();
        let lock = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.3\"\n";
        committed_checkout(repo.path());
        let attempt = AuditAttempt::begin(repo.path()).unwrap();
        let digest = Digest::sha256_bytes(lock);
        let pause = AuditPause::new(PauseReason::DatabaseMissing, "database unavailable");
        let reject_rescan = |_: &[u8]| panic!("unapproved retry");
        assert!(
            recover_incomplete(&attempt, &digest, &pause, &Host(None), reject_rescan).is_none()
        );
        assert!(
            recover_incomplete(&attempt, &digest, &pause, &OtherRequestHost, reject_rescan)
                .is_none()
        );
        assert!(matches!(
            recover_incomplete(
                &attempt,
                &digest,
                &pause,
                &Host(Some(AuditRecoveryAction::KeepPaused)),
                reject_rescan,
            ),
            Some(AuditRecovery::KeptPaused(_))
        ));
        let host = Host(Some(AuditRecoveryAction::RetrySameLockfile));
        let result = recover_incomplete(&attempt, &digest, &pause, &host, |bytes| {
            assert_eq!(bytes, lock);
            Ok(AuditOutcome::Vulnerabilities(2))
        });
        assert!(matches!(
            result,
            Some(AuditRecovery::Retried(Ok(AuditOutcome::Vulnerabilities(2))))
        ));
        fs::write(
            repo.path().join("Cargo.lock"),
            b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.4\"\n",
        )
        .unwrap();
        assert!(matches!(
            recover_incomplete(&attempt, &digest, &pause, &host, |_| {
                panic!("retry of a different lockfile")
            }),
            Some(AuditRecovery::BoundInputChanged(AuditPause {
                reason: PauseReason::LockfileUnavailable,
                ..
            }))
        ));
    }

    #[test]
    fn incomplete_verified_retry_keeps_both_attempts_bound_to_the_lockfile() {
        let repo = tempfile::tempdir().unwrap();
        let lock = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.3\"\n";
        committed_checkout(repo.path());
        let attempt = AuditAttempt::begin(repo.path()).unwrap();
        let digest = Digest::sha256_bytes(lock);
        let mut initial = AuditPause::new(PauseReason::DatabaseMissing, "first report");
        initial.evidence = Some(json!({"stdoutDigest": "initial"}));
        initial.automatic_retry = Some(json!({"reasonCode": "empty_scanner_output"}));
        let mut failed_retry = AuditPause::new(PauseReason::DatabaseStale, "retry database");
        failed_retry.evidence = Some(json!({"stderrDigest": "retry"}));

        let result = recover_incomplete(
            &attempt,
            &digest,
            &initial,
            &Host(Some(AuditRecoveryAction::RetrySameLockfile)),
            |bytes| {
                assert_eq!(bytes, lock);
                Err(failed_retry)
            },
        );
        let Some(AuditRecovery::Retried(Err(pause))) = result else {
            panic!("an incomplete retry must preserve the paused result");
        };
        assert_eq!(pause.reason.exit_code(), 3);
        assert_eq!(pause.evidence, Some(json!({"stderrDigest": "retry"})));
        let decision = pause
            .recovery_decision
            .expect("original evidence remains on the pause");
        assert_eq!(decision["action"], "retry_same_lockfile");
        assert_eq!(decision["lockfileDigest"], digest.to_string());
        assert_eq!(decision["reasonCode"], "database_missing");
        assert_eq!(decision["originalReason"], "first report");
        assert_eq!(decision["originalScanned"], false);
        assert_eq!(decision["originalMayContinue"], false);
        assert_eq!(
            decision["originalScannerEvidence"]["stdoutDigest"],
            "initial"
        );
        assert_eq!(
            decision["originalAutomaticRetry"]["reasonCode"],
            "empty_scanner_output"
        );
    }

    #[test]
    fn source_change_during_verified_rescan_cannot_release_a_clean_scan() {
        let repo = tempfile::tempdir().unwrap();
        committed_checkout(repo.path());
        let attempt = AuditAttempt::begin(repo.path()).unwrap();
        let digest = Digest::sha256_bytes(FIXTURE_LOCK);
        let pause = AuditPause::new(PauseReason::DatabaseMissing, "before retry");
        let result = recover_incomplete(
            &attempt,
            &digest,
            &pause,
            &Host(Some(AuditRecoveryAction::RetrySameLockfile)),
            |_| {
                git_fixture(
                    repo.path(),
                    &["commit", "--allow-empty", "-qm", "new revision"],
                );
                Ok(AuditOutcome::Clean(json!({"exitCode": 0})))
            },
        );
        let Some(AuditRecovery::Retried(Err(pause))) = result else {
            panic!("changing HEAD cannot complete the authorized retry");
        };
        assert!(matches!(pause.reason, PauseReason::SourceSnapshotChanged));
        assert_eq!(pause.evidence.unwrap()["exitCode"], 0);
        let decision = pause.recovery_decision.unwrap();
        assert_eq!(decision["sourceSnapshot"]["head"], attempt.snapshot.head);
        assert_eq!(decision["attemptId"], attempt.id().unwrap());
    }

    #[test]
    #[ignore]
    fn trusted_audit_dispatch_child() {
        struct HostFromFixture;
        impl AuditRecoveryHost for HostFromFixture {
            fn continuation_policy(&self, _: &AuditRecoveryRequest<'_>) -> AuditContinuationPolicy {
                let scenario = env::var("AUDIT_FIXTURE_ACTION").unwrap();
                if scenario.starts_with("continue-") && scenario != "continue-disabled" {
                    AuditContinuationPolicy::AllowUnavailableDatabaseV1
                } else {
                    AuditContinuationPolicy::Disabled
                }
            }

            fn verified_continuation(
                &self,
                scope: &AuditContinuationScope<'_>,
            ) -> Option<AuditContinuationApproval> {
                assert_eq!(scope.operation, "release");
                assert!(scope.attempt_id.starts_with("audit-"));
                assert_eq!(scope.lockfile_digest, &Digest::sha256_bytes(FIXTURE_LOCK));
                assert_eq!(scope.action, AuditContinuationAction::ContinueUnscanned);
                let scenario = env::var("AUDIT_FIXTURE_ACTION").unwrap();
                assert!(!matches!(
                    scenario.as_str(),
                    "continue-disabled" | "continue-incomplete-report" | "continue-initial-hit"
                ));
                if scenario == "continue-unverified" {
                    return None;
                }
                let now = audit_time_millis().unwrap();
                let mut approval = AuditContinuationApproval {
                    scope_digest: scope.digest().unwrap(),
                    approval_id: "fixture-approval".into(),
                    source_event_id: "fixture-source-event".into(),
                    authenticated_subject: "fixture-security-reviewer".into(),
                    role: AuditContinuationRole::DependencyRiskApprover,
                    state: AuditContinuationApprovalState::Active,
                    blocking_findings: AuditBlockingFindings::NoneKnown,
                    issued_at_millis: now - 10_000,
                    expires_at_millis: now + 30_000,
                    rationale: "Fixture accepted this one unavailable database result.".into(),
                };
                match scenario.as_str() {
                    "continue-wrong-scope" => {
                        approval.scope_digest = Digest::sha256_bytes(b"other attempt")
                    }
                    "continue-expired" => approval.expires_at_millis = now,
                    "continue-revoked" => approval.state = AuditContinuationApprovalState::Revoked,
                    "continue-wrong-role" => approval.role = AuditContinuationRole::Unverified,
                    "continue-known-finding" => {
                        approval.blocking_findings = AuditBlockingFindings::BlockingOrUnverified
                    }
                    "continue-input-changed" => fs::write(
                        scope.source_snapshot.checkout.join("Cargo.lock"),
                        b"changed",
                    )
                    .unwrap(),
                    _ => {}
                }
                Some(approval)
            }

            fn consume_continuation_once(
                &self,
                scope: &AuditContinuationScope<'_>,
                approval: &AuditContinuationApproval,
            ) -> bool {
                assert_eq!(approval.scope_digest, scope.digest().unwrap());
                let scenario = env::var("AUDIT_FIXTURE_ACTION").unwrap();
                assert!(matches!(
                    scenario.as_str(),
                    "continue-approved" | "continue-replay" | "continue-changed-at-consumption"
                ));
                let ledger = PathBuf::from(env::var_os("AUDIT_FIXTURE_LEDGER").unwrap());
                if scenario == "continue-replay" {
                    fs::write(&ledger, approval.scope_digest.to_string()).unwrap();
                }
                let receipt = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(ledger);
                let Ok(mut receipt) = receipt else {
                    return false;
                };
                use std::io::Write;
                receipt
                    .write_all(approval.scope_digest.to_string().as_bytes())
                    .unwrap();
                if scenario == "continue-changed-at-consumption" {
                    git_fixture(
                        &scope.source_snapshot.checkout,
                        &[
                            "commit",
                            "--allow-empty",
                            "-qm",
                            "source changes during consumption",
                        ],
                    );
                }
                true
            }

            fn verified_decision<'a>(
                &self,
                request: &'a AuditRecoveryRequest<'a>,
            ) -> Option<AuditRecoveryDecision<'a>> {
                let action = env::var("AUDIT_FIXTURE_ACTION").unwrap();
                if action == "continue-incomplete-report" {
                    assert!(matches!(request.reason, PauseReason::ReportIncomplete));
                    return None;
                }
                assert_eq!(
                    request.reason_detail,
                    "RustSec advisory database is unavailable"
                );
                assert_eq!(request.operation, "release");
                assert_eq!(request.checkout, request.source_snapshot.checkout);
                assert_eq!(request.lockfile_digest, &Digest::sha256_bytes(FIXTURE_LOCK));
                assert!(request.attempt_id.starts_with("audit-"));
                if action.starts_with("continue-") {
                    return None;
                }
                if action == "stale-source" {
                    git_fixture(
                        request.checkout,
                        &["commit", "--allow-empty", "-qm", "changed source"],
                    );
                    return Some(request.decide(
                        AuditRecoveryAction::RetrySameLockfile,
                        "Fixture requested a retry.",
                    ));
                }
                if action == "pause" {
                    return Some(request.decide(
                        AuditRecoveryAction::KeepPaused,
                        "Fixture chose to keep the attempt paused.",
                    ));
                }
                fs::rename(
                    env::var_os("AUDIT_FIXTURE_DB_READY").unwrap(),
                    env::var_os("AI_COCKPIT_RUSTSEC_DB").unwrap(),
                )
                .unwrap();
                Some(request.decide(
                    AuditRecoveryAction::RetrySameLockfile,
                    "Fixture prepared the missing database.",
                ))
            }
        }
        let host = HostFromFixture;
        let action = env::var("AUDIT_FIXTURE_ACTION").unwrap();
        crate::dispatch_entry(
            [std::ffi::OsString::from("__dependency-audit")].into_iter(),
            None,
            (action != "unbound").then_some(&host),
            None,
        );
        panic!("the registered audit command must exit with its disposition");
    }

    #[test]
    fn registered_audit_handler_preserves_facts_and_only_retries_with_a_bound_host() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let repo = root.join("repo");
        committed_checkout(&repo);
        let scanner = root.join(format!("cargo-audit{}", env::consts::EXE_SUFFIX));
        let compilation = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2024"])
            .arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/dependency_audit_probe.rs"),
            )
            .arg("-o")
            .arg(&scanner)
            .output()
            .unwrap();
        assert!(compilation.status.success(), "{compilation:?}");
        for (action, expected_exit, clean) in [
            ("unbound", 3, true),
            ("pause", 3, true),
            ("retry-clean", 0, true),
            ("retry-hit", 1, false),
            ("initial-hit", 1, false),
            ("stale-source", 3, true),
            ("continue-approved", 0, true),
            ("continue-disabled", 3, true),
            ("continue-unverified", 3, true),
            ("continue-wrong-scope", 3, true),
            ("continue-expired", 3, true),
            ("continue-revoked", 3, true),
            ("continue-wrong-role", 3, true),
            ("continue-known-finding", 3, true),
            ("continue-initial-hit", 1, false),
            ("continue-incomplete-report", 2, false),
            ("continue-replay", 3, true),
            ("continue-changed-at-consumption", 3, true),
            ("continue-input-changed", 3, true),
        ] {
            let ready = root.join(format!("{action}-ready"));
            let database = root.join(format!("{action}-database"));
            let scans = root.join(format!("{action}-scans"));
            fs::create_dir_all(ready.join("crates")).unwrap();
            fs::write(ready.join("crates/fixture.md"), "synthetic database").unwrap();
            git_fixture(&ready, &["init", "-q"]);
            git_fixture(&ready, &["add", "."]);
            git_fixture(&ready, &["commit", "-qm", "fixture database"]);
            if matches!(
                action,
                "initial-hit" | "continue-initial-hit" | "continue-incomplete-report"
            ) {
                fs::rename(&ready, &database).unwrap();
            }
            let findings = if clean {
                json!({"found": false, "count": 0, "list": []})
            } else {
                json!({"found": true, "count": 1, "list": [{}]})
            };
            let report = if action == "continue-incomplete-report" {
                "incomplete response".into()
            } else {
                json!({"database": {"advisory-count": 1}, "vulnerabilities": findings}).to_string()
            };
            let ledger = root.join(format!("{action}-approval-use"));
            let output = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "dependency_audit::tests::trusted_audit_dispatch_child",
                    "--nocapture",
                    "--format=terse",
                ])
                .current_dir(&repo)
                .env("AUDIT_FIXTURE_ACTION", action)
                .env("AUDIT_FIXTURE_DB_READY", &ready)
                .env("AUDIT_FIXTURE_LEDGER", &ledger)
                .env("AI_COCKPIT_AUDIT_OPERATION", "release")
                .env_remove("AI_COCKPIT_AUDIT_PROVISIONED")
                .env("AI_COCKPIT_CARGO_AUDIT_BIN", &scanner)
                .env("AI_COCKPIT_RUSTSEC_DB", &database)
                .env("COCKPIT_TEST_AUDIT_ATTEMPTS", &scans)
                .env("COCKPIT_TEST_AUDIT_REPORT", report)
                .env("COCKPIT_TEST_AUDIT_EXIT", if clean { "0" } else { "1" })
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(expected_exit),
                "{action}: {output:?}"
            );
            let stdout = String::from_utf8(output.stdout).unwrap();
            let audit_disposition = || {
                stdout
                    .lines()
                    .find_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                    .unwrap_or_else(|| {
                        panic!(
                            "{action}: expected a structured audit disposition on stdout; stdout={stdout:?}; stderr={:?}",
                            String::from_utf8_lossy(&output.stderr)
                        )
                    })
            };
            if action == "continue-approved" {
                let disposition = audit_disposition();
                assert_eq!(
                    fs::read_to_string(&ledger).unwrap(),
                    disposition["recoveryDecision"]["scopeDigest"]
                        .as_str()
                        .unwrap()
                );
                assert_eq!(disposition["scanState"], "unknown");
                assert_eq!(disposition["disposition"], "authorized_continuation");
                assert_eq!(disposition["scanned"], false);
                assert_eq!(disposition["mayContinue"], true);
                assert_eq!(
                    disposition["recoveryDecision"]["approvalId"],
                    "fixture-approval"
                );
                assert_eq!(
                    disposition["recoveryDecision"]["attemptId"]
                        .as_str()
                        .unwrap()
                        .split('-')
                        .next(),
                    Some("audit")
                );
                assert!(!scans.exists());
            } else if expected_exit == 3 || action == "continue-incomplete-report" {
                let pause = audit_disposition();
                assert_eq!(pause["scanState"], "unknown");
                assert_eq!(pause["disposition"], "paused");
                assert_eq!(pause["mayContinue"], false);
                if action == "continue-incomplete-report" {
                    assert_eq!(fs::read_to_string(&scans).unwrap(), "scan\n");
                    assert_eq!(pause["reasonCode"], "report_incomplete");
                } else {
                    assert!(!scans.exists());
                }
                if action == "pause" {
                    assert_eq!(pause["recoveryDecision"]["action"], "keep_paused");
                    assert!(pause["recoveryDecision"]["rationale"].is_string());
                } else if action == "continue-changed-at-consumption" {
                    assert!(ledger.exists());
                    assert_eq!(
                        pause["recoveryDecision"]["consumptionDisposition"],
                        "input_changed_after_consumption"
                    );
                } else {
                    assert!(pause.get("recoveryDecision").is_none());
                    assert_eq!(ledger.exists(), action == "continue-replay");
                }
            } else {
                assert!(!ledger.exists());
                assert_eq!(fs::read_to_string(scans).unwrap(), "scan\n");
                assert_eq!(stdout.contains("passed on a new scan"), clean);
            }
        }
    }

    #[test]
    fn lockfile_change_during_retry_blocks_clean_but_preserves_a_finding() {
        let repo = tempfile::tempdir().unwrap();
        let lockfile = repo.path().join("Cargo.lock");
        let original = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.3\"\n";
        let changed = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.4\"\n";
        let digest = Digest::sha256_bytes(original);
        let evidence = json!({"stdoutDigest": "fixture scan output"});
        fs::write(&lockfile, original).unwrap();
        let result = retry_bound_lockfile(repo.path(), &digest, |bytes| {
            assert_eq!(bytes, original);
            fs::write(&lockfile, changed).unwrap();
            Ok(AuditOutcome::Clean(evidence.clone()))
        });
        let Err(pause) = result else {
            panic!("retry must pause when the lockfile changed");
        };
        assert!(matches!(pause.reason, PauseReason::LockfileUnavailable));
        assert!(pause.detail.contains("Cargo.lock changed"));
        assert_eq!(pause.evidence, Some(evidence));
        fs::write(&lockfile, original).unwrap();
        assert!(matches!(
            retry_bound_lockfile(repo.path(), &digest, |_| {
                fs::write(&lockfile, changed).unwrap();
                Ok(AuditOutcome::Vulnerabilities(1))
            }),
            Ok(AuditOutcome::Vulnerabilities(1))
        ));
    }
}
