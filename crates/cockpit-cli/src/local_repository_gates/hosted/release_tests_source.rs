use super::{
    Command, Context, GateDefinition, Path, PathBuf, Result, configure_registered_test_environment,
    ensure, full_gate_inventory, observe_registered_child_terminal, session, source_policy_command,
};
use crate::local_repository_gates::captured_gate_streams::review_zero_exit_streams;
use clap::Parser;
use cockpit_core::Digest;
use cockpit_verification::gate_plan::REPOSITORY_PRECHECK_COMMAND;
use serde_json::{Value, json};
use std::os::unix::process::ExitStatusExt;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    num::NonZeroUsize,
    process::Stdio,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod applicability;
mod cargo_configuration;
mod event_metadata;
mod paired_coordination;
mod registered_roles;
mod role_tools;
mod source_checks;

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const LOCK: &str = "Cargo.lock";
const PRECHECKS_GATE: &str = "ci_repository_prechecks";
const VERSION_GATE: &str = "release_version_consistency";
const DEPENDENCY_GATE: &str = "ci_dependency_direction";

#[derive(Clone)]
struct ParentBinding {
    repo: PathBuf,
    base: String,
    head: String,
    comparison: ProvenComparison,
    tree: String,
    manifest: Digest,
    lock: Digest,
    cargo: PathBuf,
    cargo_sha256: String,
    cargo_home: PathBuf,
    rustup_home: PathBuf,
    source_role_checkout: Option<PathBuf>,
    approved_shadow: Option<role_tools::ShadowPins>,
}

#[derive(Parser)]
struct LocalRequest {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    base: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    tree: String,
    #[arg(long)]
    cargo: PathBuf,
    #[arg(long)]
    cargo_home: PathBuf,
    #[arg(long)]
    rustup_home: PathBuf,
    #[arg(long)]
    owner_deadline_unix: Option<u64>,
    #[arg(long)]
    source_role_checkout: Option<PathBuf>,
    #[arg(long, requires_all = ["source_role_checkout", "source_shadow_sha256"])]
    source_runtime_sha256: Option<String>,
    #[arg(long, requires_all = ["source_role_checkout", "source_runtime_sha256"])]
    source_shadow_sha256: Option<String>,
}

struct LocalSourceLease {
    scope: ParentBinding,
    captured: SourceBinding,
    deadline: Instant,
    report_progress: bool,
    _owner: cockpit_verification::composition::OwnerInterruptionGuard,
}

fn local_source_deadline(owner: Option<u64>, now: Instant, unix_now: Duration) -> Result<Instant> {
    let remaining = match owner {
        Some(expires) => Duration::from_secs(expires)
            .checked_sub(unix_now)
            .filter(|remaining| !remaining.is_zero())
            .context("Release source owner deadline expired before launch")?,
        None => super::VERIFICATION_NODE_TIMEOUT,
    };
    now.checked_add(remaining)
        .context("Release source owner deadline is not representable")
}

fn source_child_limits(owner: Instant) -> (Duration, Instant) {
    (super::VERIFICATION_NODE_TIMEOUT, owner)
}

impl LocalSourceLease {
    fn establish(request: LocalRequest) -> Result<Self> {
        let owner = session::enter()?;
        let deadline = local_source_deadline(
            request.owner_deadline_unix,
            Instant::now(),
            SystemTime::now().duration_since(UNIX_EPOCH)?,
        )?;
        let comparison = ProvenComparison::from_bound_objects(&request.base, &request.head)?;
        let candidate = request.repo.canonicalize()?;
        ensure!(
            request.cargo.is_absolute()
                && request.cargo.canonicalize()? == request.cargo
                && request
                    .cargo
                    .file_name()
                    .is_some_and(|name| name == "cargo")
                && !request.cargo.starts_with(&candidate)
                && request.cargo.starts_with(&request.rustup_home)
                && fs::symlink_metadata(&request.cargo)?.is_file(),
            "local component requires a canonical Cargo in its separate toolchain home"
        );
        let approved_shadow = match (request.source_runtime_sha256, request.source_shadow_sha256) {
            (None, None) => None,
            (Some(runtime_sha), Some(shadow_sha)) => {
                ensure!(
                    request.source_role_checkout.is_some()
                        && [&runtime_sha, &shadow_sha].into_iter().all(|digest| {
                            digest.len() == 64
                                && digest.bytes().any(|byte| byte != b'0')
                                && digest.bytes().all(|byte| {
                                    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
                                })
                        }),
                    "local source-role pins must be complete and bound to its independent checkout"
                );
                Some(role_tools::ShadowPins {
                    base: request.base.clone(),
                    head: request.head.clone(),
                    tree: request.tree.clone(),
                    runtime_sha,
                    shadow_sha,
                })
            }
            _ => {
                anyhow::bail!("local source-role Runtime and shadow pins must be supplied together")
            }
        };
        let current_cargo_digest = cockpit_release::manifest::sha256_file(&request.cargo)?;
        let manifest = Digest::sha256_bytes(&crate::read_bounded_regular(
            &candidate,
            &candidate.join(MANIFEST),
        )?);
        let lock = Digest::sha256_bytes(&crate::read_bounded_regular(
            &candidate,
            &candidate.join(LOCK),
        )?);
        let scope = ParentBinding {
            repo: candidate,
            base: request.base,
            head: request.head,
            tree: request.tree,
            comparison,
            manifest,
            lock,
            cargo: request.cargo,
            cargo_sha256: current_cargo_digest,
            cargo_home: request.cargo_home,
            rustup_home: request.rustup_home,
            source_role_checkout: request.source_role_checkout,
            approved_shadow,
        };
        executable_paths(&scope)?;
        let captured = read_source(&scope, deadline)?;
        Ok(Self {
            scope,
            captured,
            deadline,
            report_progress: request.owner_deadline_unix.is_some(),
            _owner: owner,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProvenComparison {
    Distinct,
    Equal,
}

impl ProvenComparison {
    fn from_bound_objects(base: &str, head: &str) -> Result<Self> {
        ensure!(
            full_object_id(base) && full_object_id(head),
            "authenticated comparison is missing its full base or candidate Git object"
        );
        Ok(if base == head {
            Self::Equal
        } else {
            Self::Distinct
        })
    }
}

fn managed_parent_binding() -> Result<ParentBinding> {
    anyhow::bail!("authenticated tests-only controller binding is unavailable")
}

#[derive(Debug, PartialEq, Eq)]
struct SourceBinding {
    manifest: Vec<u8>,
    lock: Digest,
    cargo_alias: Option<Digest>,
}

fn full_object_id(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && value.bytes().any(|byte| byte != b'0')
}

fn captured_child(
    command: &mut Command,
    stage: &str,
    deadline: Instant,
) -> Result<super::GateExecution> {
    captured_child_with_signal(command, stage, deadline).map(|(execution, _)| execution)
}

fn captured_child_with_signal(
    command: &mut Command,
    stage: &str,
    deadline: Instant,
) -> Result<(super::GateExecution, Option<i32>)> {
    let limit = NonZeroUsize::new(usize::try_from(
        cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES,
    )?)
    .context("empty native owned capture budget")?;
    let (work_item_timeout, owner_deadline) = source_child_limits(deadline);
    let output =
        session::capture_bounded_until(command, Some(work_item_timeout), owner_deadline, limit);
    let signal = output
        .as_ref()
        .ok()
        .and_then(|(output, _)| output.status.signal());
    observe_registered_child_terminal(stage, output, Some(deadline))
        .map(|terminal| (terminal, signal))
}

fn bounded_child(
    command: &mut Command,
    stage: &str,
    deadline: Instant,
) -> Result<super::GateExecution> {
    let observed = captured_child(command, stage, deadline)?;
    ensure!(
        observed.exit_code == Some(0)
            && !observed.timed_out
            && !observed.cleanup_uncertain
            && !observed.interrupted,
        "diagnostic source stage has no successful owned terminal"
    );
    Ok(observed)
}

fn read_source(request: &ParentBinding, deadline: Instant) -> Result<SourceBinding> {
    ensure!(
        request.repo.is_absolute()
            && request.repo.canonicalize()? == request.repo
            && ProvenComparison::from_bound_objects(&request.base, &request.head)?
                == request.comparison
            && full_object_id(&request.tree),
        "diagnostic requires a canonical exact-source checkout"
    );
    let mut tree = Command::new("/usr/bin/git");
    tree.env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(&request.repo)
        .args([
            "--no-replace-objects",
            "rev-parse",
            "--verify",
            "HEAD^{tree}",
        ])
        .stdin(Stdio::null());
    let observed_tree = bounded_child(&mut tree, "exact_source_git_tree", deadline)?;
    ensure!(
        observed_tree.stdout.strip_suffix('\n') == Some(request.tree.as_str())
            && observed_tree.stderr.is_empty(),
        "diagnostic source tree changed"
    );
    let manifest = crate::read_bounded_regular(&request.repo, &request.repo.join(MANIFEST))?;
    crate::repository_gate_inventory::validate_committed_checkout_manifest(
        &request.repo,
        &request.head,
        &manifest,
    )?;
    let lock = Digest::sha256_bytes(&crate::read_bounded_regular(
        &request.repo,
        &request.repo.join(LOCK),
    )?);
    ensure!(
        Digest::sha256_bytes(&manifest) == request.manifest && lock == request.lock,
        "candidate manifest or lock differs from the authenticated controller"
    );
    let mut history = Command::new("/usr/bin/git");
    history
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(&request.repo)
        .args([
            "--no-replace-objects",
            "merge-base",
            "--is-ancestor",
            &request.base,
            &request.head,
        ])
        .stdin(Stdio::null());
    let ancestor = bounded_child(&mut history, "exact_controller_base_is_ancestor", deadline)?;
    ensure!(
        ancestor.stdout.is_empty() && ancestor.stderr.is_empty(),
        "inconclusive controller base ancestry"
    );
    let cargo_alias =
        cargo_configuration::audit_committed_source(&request.repo, &request.head, deadline)?;
    Ok(SourceBinding {
        manifest,
        lock,
        cargo_alias,
    })
}

fn scoped_gate(gate: &GateDefinition) -> bool {
    if crate::cargo_test_evidence::rule_publication_requires_unix_evidence(&gate.id, &gate.command)
    {
        return true;
    }
    let expected: &[&str] = match gate.id.as_str() {
        PRECHECKS_GATE => &REPOSITORY_PRECHECK_COMMAND,
        cockpit_verification::retirement_policy::GATE_ID => {
            cockpit_verification::retirement_policy::GATE_COMMAND
        }
        VERSION_GATE => &[
            "cargo",
            "run",
            "--locked",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "__repository-precheck-version-consistency",
            "--repo",
            ".",
        ],
        DEPENDENCY_GATE => &[
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-verification",
            "--bin",
            "cockpit-projection-boundary",
            "--",
            "dependencies",
            ".",
        ],
        _ => return false,
    };
    gate.command
        .iter()
        .map(String::as_str)
        .eq(expected.iter().copied())
}

fn registered_common_cargo(gate: &GateDefinition, source: &Path) -> Result<bool> {
    use crate::native_gate_execution::mixed_governance_paired_gate as paired;
    if !gate.native_evidence.is_empty()
        || gate.id == cockpit_cli::cross_wi_acceptance::GATE_ID
        || crate::native_gate_host_capability::requires_native_hosted_session(&gate.command)
        || crate::cargo_test_evidence::required_rule_publication_cases(&gate.id).is_some()
        || paired::selected(&gate.id, &gate.command)?.is_some()
    {
        return Ok(false);
    }
    if !crate::native_gate_execution::registered_test_environment::registered_cargo_test_shape(
        &gate.command,
        true,
    ) {
        return Ok(false);
    }
    let mut args = gate.command.iter().map(String::as_str).skip(2);
    let mut filter_seen = false;
    const PLATFORM_PACKAGE_FEATURES: &[&str] = &["--locked", "--offline", "--quiet", "--lib"];
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        if PLATFORM_PACKAGE_FEATURES.contains(&arg) {
            continue;
        }
        match arg {
            "-p" | "--package" | "--test" | "--bin" => {
                if !args.next().is_some_and(|value| {
                    !value.is_empty()
                        && value
                            .bytes()
                            .all(|char| char.is_ascii_alphanumeric() || b"_.-".contains(&char))
                        && !value.starts_with('-')
                }) {
                    return Ok(false);
                }
            }
            "--manifest-path" => {
                let Some(relative) = args.next().map(Path::new) else {
                    return Ok(false);
                };
                if relative.file_name().is_none_or(|file| file != "Cargo.toml")
                    || !relative
                        .components()
                        .all(|part| matches!(part, std::path::Component::Normal(_)))
                {
                    return Ok(false);
                }
                crate::read_bounded_regular(source, &source.join(relative))?;
            }
            filter
                if !filter_seen
                    && !filter.starts_with('-')
                    && !filter.is_empty()
                    && filter
                        .bytes()
                        .all(|char| char.is_ascii_alphanumeric() || b"_.:-".contains(&char)) =>
            {
                filter_seen = true;
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn executable_paths(request: &ParentBinding) -> Result<OsString> {
    ensure!(
        request.cargo.is_absolute()
            && request.cargo.canonicalize()? == request.cargo
            && fs::symlink_metadata(&request.cargo)?.is_file()
            && cockpit_release::manifest::sha256_file(&request.cargo)? == request.cargo_sha256,
        "diagnostic Cargo executable changed"
    );
    for path in [&request.cargo_home, &request.rustup_home] {
        ensure!(
            path.is_absolute()
                && path.canonicalize()? == *path
                && path.is_dir()
                && !path.starts_with(&request.repo)
                && !request.repo.starts_with(path),
            "diagnostic tool home is not independently scoped"
        );
    }
    for name in ["credentials", "credentials.toml", "config", "config.toml"] {
        ensure!(
            matches!(fs::symlink_metadata(request.cargo_home.join(name)), Err(error)
                if error.kind() == std::io::ErrorKind::NotFound),
            "diagnostic Cargo home contains credentials or override configuration"
        );
    }
    Ok(std::env::join_paths([
        request
            .cargo
            .parent()
            .context("diagnostic Cargo has no parent")?,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?)
}

fn isolated_environment(
    command: &mut Command,
    request: &ParentBinding,
    path: &OsString,
    scratch: &Path,
) {
    command
        .env_clear()
        .env("PATH", path)
        .env("HOME", scratch)
        .env("TMPDIR", scratch)
        .env("CARGO_HOME", &request.cargo_home)
        .env("RUSTUP_HOME", &request.rustup_home)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", scratch.join("target"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(&request.repo)
        .stdin(Stdio::null());
}

fn require_retirement_observation(stdout: &str) -> Result<()> {
    let report: Value = serde_json::from_str(stdout)?;
    ensure!(
        matches!(
            report["baselineState"].as_str(),
            Some("preserved" | "initial_enrollment")
        ) && report["findings"].as_array().is_some_and(Vec::is_empty),
        "retirement policy did not produce a clean comparison to the approved baseline"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum CargoFailureObservation {
    CompileReported,
    LinkReported,
    TestReported,
    Unknown,
}

impl CargoFailureObservation {
    fn observe(output: &super::GateExecution) -> Self {
        let stdout = &output.stdout;
        let stderr = &output.stderr;
        if stderr.len() > 64 * 1024 || stdout.len() > 64 * 1024 {
            return Self::Unknown;
        }
        if !stderr.ends_with('\n') || (!stdout.is_empty() && !stdout.ends_with('\n')) {
            return Self::Unknown;
        }
        let marker_count = |prefix: &str| {
            stderr
                .lines()
                .filter(|line| line.starts_with(prefix))
                .count()
        };
        let compile = marker_count("error: could not compile `");
        let link = marker_count("error: linking with `");
        let test = marker_count("error: test failed, to rerun pass ");
        let has_test_footer = stdout.lines().any(|line| line.starts_with("test result: "));
        let full_test = compile == 0
            && link == 0
            && test == 1
            && has_test_footer
            && cockpit_verification::cargo_suite_evidence::single_reported_failed_suite(stdout);
        match (compile, link, test, full_test, has_test_footer) {
            (1, 0, 0, false, false) => Self::CompileReported,
            (1, 1, 0, false, false) => Self::LinkReported,
            (0, 0, 1, true, true) => Self::TestReported,
            _ => Self::Unknown,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::CompileReported => "compile_marker_only",
            Self::LinkReported => "link_marker_only",
            Self::TestReported => "test_failure_reported",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("registered source Gate stopped at {phase}")]
struct SourceGateFailure {
    phase: &'static str,
    cargo_observation: CargoFailureObservation,
    exit_code: Option<i32>,
    timed_out: Option<bool>,
    cleanup_uncertain: Option<bool>,
    interrupted: Option<bool>,
    signal: Option<i32>,
}

impl SourceGateFailure {
    fn unconfirmed(phase: &'static str) -> Self {
        Self {
            phase,
            cargo_observation: CargoFailureObservation::Unknown,
            exit_code: None,
            timed_out: None,
            cleanup_uncertain: None,
            interrupted: None,
            signal: None,
        }
    }

    fn from_owned_output(
        phase: &'static str,
        output: &super::GateExecution,
        signal: Option<i32>,
    ) -> Self {
        Self {
            phase,
            cargo_observation: if phase == "child_nonzero" && output.exit_code == Some(101) {
                CargoFailureObservation::observe(output)
            } else {
                CargoFailureObservation::Unknown
            },
            exit_code: if signal.is_some() {
                None
            } else {
                output.exit_code
            },
            signal,
            timed_out: Some(output.timed_out),
            cleanup_uncertain: match (
                output.cleanup_uncertain,
                output.interrupted,
                output.exit_code,
                signal,
            ) {
                (true, ..) => Some(true),
                (false, false, Some(_), _) | (false, false, _, Some(_)) => Some(false),
                _ => None,
            },
            interrupted: Some(output.interrupted),
        }
    }

    fn diagnostic(&self) -> Value {
        json!({
            "failurePhase":self.phase,"exitCode":self.exit_code,"timedOut":self.timed_out,
            "cleanupUncertain":self.cleanup_uncertain,"interrupted":self.interrupted,
            "cargoFailureObservation":self.cargo_observation.code(),
            "caseIdentification":"unknown",
            "signal":self.signal,
        })
    }
}

fn checked_registered_source_output(
    output: super::GateExecution,
    signal: Option<i32>,
) -> Result<super::GateExecution> {
    let failure = if output.cleanup_uncertain {
        Some("cleanup_uncertain")
    } else if output.interrupted {
        Some("interrupted")
    } else if output.timed_out {
        Some("child_timeout")
    } else if signal.is_some() {
        Some("child_signal")
    } else {
        match output.exit_code {
            Some(0) => None,
            Some(_) => Some("child_nonzero"),
            None => Some("child_terminal_unknown"),
        }
    };
    if let Some(phase) = failure {
        return Err(SourceGateFailure::from_owned_output(phase, &output, signal).into());
    }
    Ok(output)
}

fn source_execution_argv(
    gate: &GateDefinition,
    bind_observer: impl FnOnce(&str, &[String]) -> Result<Option<Vec<String>>>,
) -> Result<Vec<String>> {
    match bind_observer(&gate.id, &gate.command) {
        Ok(command) => Ok(command.unwrap_or_else(|| gate.command.clone())),
        Err(_) => Err(SourceGateFailure::unconfirmed("observer_route").into()),
    }
}

fn observe_registered(
    request: &ParentBinding,
    gate: &GateDefinition,
    path: &OsString,
    scratch: &Path,
    deadline: Instant,
    metadata: Option<event_metadata::Selected>,
) -> Result<Value> {
    let source_check = source_checks::selected(gate);
    ensure!(
        (scoped_gate(gate)
            || metadata.is_some()
            || source_check.is_some()
            || registered_common_cargo(gate, &request.repo)?)
            && gate
                .command
                .first()
                .is_some_and(|program| program == "cargo"),
        "registered source Gate cannot use this worker"
    );
    cargo_configuration::audit_invocation_scope(&request.repo, scratch, &gate.command)
        .map_err(|_| SourceGateFailure::unconfirmed("pre_dispatch_configuration"))?;
    let argv = source_execution_argv(gate, |id, canonical| {
        crate::native_gate_execution::observer_gate::execution_command_until(
            &request.repo,
            id,
            canonical,
            &request.cargo,
            &request.cargo_home,
            deadline,
        )
    })?;
    let mut command = Command::new(&request.cargo);
    command.args(&argv[1..]);
    isolated_environment(&mut command, request, path, scratch);
    configure_registered_test_environment(&mut command, gate)?;
    if metadata.is_some() {
        command
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_TERMINAL_PROMPT", "0");
    }
    super::append_registered_retirement_base(&mut command, gate, &request.base)?;
    if let Some(check) = source_check {
        check.configure(&mut command, &request.cargo)?;
    }
    if source_check == Some(source_checks::SourceCheck::OptionalHistorical) {
        let cognitive = crate::historical_applicability::cognitive_availability_arguments(
            &gate.id,
            &gate.command,
            &request.repo,
        );
        if let Some(arguments) = &cognitive {
            command = Command::new(std::env::current_exe()?.canonicalize()?);
            command.args(arguments);
            isolated_environment(&mut command, request, path, scratch);
        }
        let terminal = captured_child(&mut command, &gate.id, deadline)?;
        cargo_configuration::audit_invocation_scope(&request.repo, scratch, &gate.command)?;
        if cognitive.is_some() && terminal.exit_code == Some(4) {
            ensure!(
                !terminal.timed_out
                    && !terminal.cleanup_uncertain
                    && !terminal.interrupted
                    && terminal.stderr.is_empty()
                    && serde_json::from_str::<Value>(&terminal.stdout)?
                        == crate::historical_applicability::configured_without_evaluation(),
                "cognitive applicability produced an invalid configured terminal",
            );
            return Ok(json!({
                "id":gate.id, "state":"not_run", "exitCode":4,
                "reason":"configured cognitive corpus requires the authenticated evaluator",
                "coverageClaimed":false,
            }));
        }
        return applicability::historical_unavailable(&request.repo, gate, &terminal);
    }
    if applicability::documentation_acceptance(gate) {
        ensure!(
            cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(
                &request.repo,
            ),
            "attached documentation requires a real route-bound promotion receipt",
        );
    }
    let mut output = if let Some(metadata) = metadata {
        let (child, signal) = captured_child_with_signal(&mut command, &gate.id, deadline)
            .context(paired_coordination::UnconfirmedSpecializedCleanup)?;
        if child.cleanup_uncertain {
            return Err(paired_coordination::UnconfirmedSpecializedCleanup.into());
        }
        let child = checked_registered_source_output(child, signal)?;
        metadata
            .confirm(&gate.command, &child.stdout)
            .map_err(|_| SourceGateFailure::from_owned_output("event_metadata", &child, None))?;
        child
    } else {
        let (child, signal) = captured_child_with_signal(&mut command, &gate.id, deadline)
            .map_err(|_| SourceGateFailure::unconfirmed("owned_capture_unknown"))?;
        checked_registered_source_output(child, signal)?
    };
    if gate.id == cockpit_verification::retirement_policy::GATE_ID {
        require_retirement_observation(&output.stdout)?;
    }
    cargo_configuration::audit_invocation_scope(&request.repo, scratch, &gate.command).map_err(
        |_| SourceGateFailure::from_owned_output("post_dispatch_configuration", &output, None),
    )?;
    let mut warnings = false;
    let result = review_zero_exit_streams(
        &output.stdout,
        &mut output.stderr,
        false,
        |stdout| crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, stdout),
        |_| -> Result<()> { Ok(()) },
        |combined| {
            warnings = !crate::no_warnings::warning_diagnostics(combined).is_empty();
            warnings
        },
    )?;
    if result != 0 {
        let phase = if warnings {
            "warning_stream"
        } else {
            "test_execution_unconfirmed"
        };
        return Err(SourceGateFailure::from_owned_output(phase, &output, None).into());
    }
    if !source_check.map_or_else(
        || !output.stdout.trim().is_empty() || !output.stderr.trim().is_empty(),
        |check| check.accepts_stdout(&output.stdout),
    ) {
        return Err(
            SourceGateFailure::from_owned_output("required_output_missing", &output, None).into(),
        );
    }
    Ok(json!({
        "id": gate.id, "state": "observed", "exitCode": 0,
        "stdoutDigest": Digest::sha256_bytes(output.stdout.as_bytes()).as_str(),
        "stderrDigest": Digest::sha256_bytes(output.stderr.as_bytes()).as_str(),
    }))
}

fn specialized_source_terminal(gate_id: &str, terminal: Result<Value>) -> Result<Value> {
    match terminal {
        Ok(observed) => Ok(observed),
        Err(error)
            if error
                .downcast_ref::<paired_coordination::UnconfirmedSpecializedCleanup>()
                .is_some() =>
        {
            Err(error)
        }
        Err(error) => Ok(json!({
            "id":gate_id,"state":"failed","reason":"registered owned terminal refused",
            "terminalDiagnostic":error.downcast_ref::<SourceGateFailure>()
                .map_or_else(|| SourceGateFailure::unconfirmed("unknown").diagnostic(), SourceGateFailure::diagnostic),
        })),
    }
}

#[test]
fn source_common_reuses_owned_observer_route_and_reports_only_bounded_terminal_facts() {
    let registry = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let gate = registry
        .gates
        .iter()
        .find(|gate| gate.id == "ci_process_observer_test_runner")
        .unwrap();
    assert_eq!(
        source_execution_argv(gate, |id, argv| {
            assert_eq!(id, gate.id);
            assert_eq!(argv, gate.command);
            let mut exact = argv.to_vec();
            exact.splice(
                2..2,
                [
                    "--config".into(),
                    "bound-observer".into(),
                    "--target".into(),
                    "native-host".into(),
                ],
            );
            Ok(Some(exact))
        })
        .unwrap()[2..6],
        ["--config", "bound-observer", "--target", "native-host"]
    );
    assert_eq!(
        source_execution_argv(gate, |_, _| Ok(None)).unwrap(),
        gate.command
    );
    let rejected =
        source_execution_argv(gate, |_, _| anyhow::bail!("private-raw-config")).unwrap_err();
    assert_eq!(
        rejected.downcast_ref::<SourceGateFailure>().unwrap().phase,
        "observer_route"
    );

    let expired = crate::workspace_package_runner::native_observer_cargo_config_until(
        Path::new("/not-used"),
        Path::new("/must-not-spawn"),
        Path::new("/not-used"),
        Instant::now(),
    )
    .unwrap_err();
    assert!(expired.to_string().contains("expired before launch"));

    let fixture = |code, timed_out| super::GateExecution {
        exit_code: code,
        timed_out,
        interrupted: false,
        cleanup_uncertain: false,
        stdout: "test arbitrary::marker ... FAILED\ntest result: FAILED. 0 passed; 1 failed".into(),
        stderr: "private-raw-child-output".into(),
    };
    assert!(checked_registered_source_output(fixture(Some(0), false), None).is_ok());
    let refused = |output, signal| {
        let issue = checked_registered_source_output(output, signal)
            .err()
            .expect("red child stays red");
        specialized_source_terminal(&gate.id, Err(issue)).unwrap()
    };
    let failed = refused(fixture(Some(101), false), None);
    assert_eq!(failed["state"], "failed");
    let failure = &failed["terminalDiagnostic"];
    assert_eq!(failure["failurePhase"], "child_nonzero");
    assert_eq!(failure["exitCode"], 101);
    assert!(failure["signal"].is_null());
    assert!(failure.get("reportedFailedTests").is_none());
    assert!(
        !failure.to_string().contains("private-raw") && !failure.to_string().contains("arbitrary")
    );
    assert_eq!(failure["cargoFailureObservation"], "unknown");
    for (stdout, stderr, expected) in [
        (
            "",
            "error: could not compile `opaque-private-name` (lib)\n",
            "compile_marker_only",
        ),
        (
            "",
            "error: linking with `opaque-private-linker` failed: exit status: 1\nerror: could not compile `opaque-private-name` (lib)\n",
            "link_marker_only",
        ),
        (
            "running 1 test\ntest arbitrary::marker ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n",
            "error: test failed, to rerun pass `--test opaque-private-name`\n",
            "test_failure_reported",
        ),
        (
            "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n",
            "error: could not compile `opaque-private-name` (lib)\n",
            "unknown",
        ),
        (
            "",
            "error: could not compile `opaque-private-name`",
            "unknown",
        ),
    ] {
        let mut output = fixture(Some(101), false);
        output.stdout = stdout.into();
        output.stderr = stderr.into();
        let row = refused(output, None);
        assert_eq!(
            row["terminalDiagnostic"]["cargoFailureObservation"],
            expected
        );
        assert_eq!(row["terminalDiagnostic"]["caseIdentification"], "unknown");
        assert_eq!(row["terminalDiagnostic"]["exitCode"], 101);
        assert!(!row.to_string().contains("opaque-private"));
        assert!(!row.to_string().contains("arbitrary"));
    }
    let valid = "running 1 test\ntest opaque-private ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    let test_stderr = "error: test failed, to rerun pass `--test opaque-private`\n";
    for (stdout, stderr) in [
        (format!("{valid}{valid}"), test_stderr.to_owned()),
        (
            valid.replace("; finished in 0.01s", ""),
            test_stderr.to_owned(),
        ),
        (valid.to_owned(), format!("{test_stderr}{test_stderr}")),
        (
            valid.to_owned(),
            format!("{test_stderr}error: could not compile `opaque-private` (lib)\n"),
        ),
    ] {
        let mut output = fixture(Some(101), false);
        output.stdout = stdout;
        output.stderr = stderr;
        let row = refused(output, None);
        assert_eq!(
            row["terminalDiagnostic"]["cargoFailureObservation"],
            "unknown"
        );
        assert!(!row.to_string().contains("opaque-private"));
    }
    for padding in [
        "x".repeat(64 * 1024),
        "x".repeat(2049),
        "\n".repeat(1024),
        "test opaque-private ... ok\n".repeat(257),
    ] {
        let stdout = format!("{padding}\n{valid}");
        let mut output = fixture(Some(101), false);
        output.stdout = stdout.clone();
        output.stderr = test_stderr.into();
        assert_eq!(
            refused(output, None)["terminalDiagnostic"]["cargoFailureObservation"],
            "unknown"
        );
        let mut successful = fixture(Some(0), false);
        successful.stdout = stdout.clone();
        assert_eq!(
            checked_registered_source_output(successful, None)
                .unwrap()
                .stdout,
            stdout
        );
    }
    let duplicate_success = "running 2 tests\ntest opaque-private ... ok\ntest opaque-private ... ok\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    let mut output = fixture(Some(101), false);
    output.stdout = format!("{duplicate_success}{valid}");
    output.stderr = test_stderr.into();
    assert_eq!(
        refused(output, None)["terminalDiagnostic"]["cargoFailureObservation"],
        "unknown"
    );
    let timeout = refused(fixture(Some(137), true), Some(9));
    assert_eq!(
        timeout["terminalDiagnostic"]["failurePhase"],
        "child_timeout"
    );
    assert_eq!(timeout["terminalDiagnostic"]["timedOut"], true);
    assert_eq!(timeout["terminalDiagnostic"]["signal"], 9);
    assert!(timeout["terminalDiagnostic"]["exitCode"].is_null());
    let signal = refused(fixture(Some(143), false), Some(15));
    assert_eq!(signal["terminalDiagnostic"]["failurePhase"], "child_signal");
    assert_eq!(signal["terminalDiagnostic"]["signal"], 15);
    assert!(signal["terminalDiagnostic"]["exitCode"].is_null());
    assert_eq!(signal["terminalDiagnostic"]["cleanupUncertain"], false);
    let mut interrupted = fixture(Some(130), false);
    interrupted.interrupted = true;
    let stopped = refused(interrupted, None);
    assert_eq!(stopped["terminalDiagnostic"]["failurePhase"], "interrupted");
    assert!(stopped["terminalDiagnostic"]["cleanupUncertain"].is_null());
    let terminal_unknown = refused(fixture(None, false), None);
    assert_eq!(
        terminal_unknown["terminalDiagnostic"]["failurePhase"],
        "child_terminal_unknown"
    );
    assert!(terminal_unknown["terminalDiagnostic"]["cleanupUncertain"].is_null());
    let mut definite = fixture(None, false);
    definite.cleanup_uncertain = true;
    let no_cleanup_proof = refused(definite, None);
    assert_eq!(
        no_cleanup_proof["terminalDiagnostic"]["cleanupUncertain"],
        true
    );
    let unknown =
        specialized_source_terminal(&gate.id, Err(anyhow::anyhow!("private-raw error"))).unwrap();
    assert_eq!(unknown["terminalDiagnostic"]["failurePhase"], "unknown");
    assert!(unknown["terminalDiagnostic"]["exitCode"].is_null());
    assert!(!unknown.to_string().contains("private-raw"));
}

#[test]
fn specialized_source_owner_stops_on_unconfirmed_cleanup_without_observing_the_row() {
    let uncertain = anyhow::Error::new(paired_coordination::UnconfirmedSpecializedCleanup)
        .context("synthetic owned child stopped");
    let withheld =
        specialized_source_terminal("synthetic_specialized", Err(uncertain)).unwrap_err();
    assert!(
        withheld
            .downcast_ref::<paired_coordination::UnconfirmedSpecializedCleanup>()
            .is_some()
    );
    let clean_failure = specialized_source_terminal(
        "synthetic_specialized",
        Err(anyhow::anyhow!("observed nonzero")),
    )
    .unwrap();
    assert_eq!(clean_failure["state"], "failed");
    assert_eq!(clean_failure["id"], "synthetic_specialized");
}

fn report_gate_progress(id: &str, state: &str, started: Instant, failed: Option<&Value>) {
    let elapsed = started.elapsed().as_millis();
    if let Some(failed) = failed {
        eprintln!(
            "release_tests_source_progress gate={id} state={state} elapsed_ms={elapsed} terminal={failed}"
        );
    } else {
        eprintln!("release_tests_source_progress gate={id} state={state} elapsed_ms={elapsed}");
    }
}

fn observe(
    request: &ParentBinding,
    before: SourceBinding,
    deadline: Instant,
    report_progress: bool,
) -> Result<Value> {
    let path = executable_paths(request)?;
    let scratch = tempfile::tempdir_in("/tmp")?;
    ensure!(
        before == read_source(request, deadline)?,
        "source differs from its initial owned lease"
    );
    ensure!(
        before.manifest == cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        "diagnostic Runtime does not embed the exact candidate registry; rebuild the reviewed Runtime on this candidate"
    );
    let manifest = crate::repository_gate_inventory::parse_manifest(&before.manifest)?;
    crate::first_party_script_policy::reject_retired_gate_entries(&manifest)?;
    let (_, order) = full_gate_inventory(&manifest)?;
    ensure!(
        [PRECHECKS_GATE, VERSION_GATE, DEPENDENCY_GATE]
            .iter()
            .all(|id| {
                manifest
                    .gates
                    .iter()
                    .any(|gate| gate.id == *id && scoped_gate(gate))
            }),
        "registered source-stage obligations are incomplete or drifted"
    );
    ensure!(
        !order.is_empty(),
        "the exact candidate has no registered Release gates"
    );
    let binary = std::env::current_exe()?.canonicalize()?;
    let mut policy =
        source_policy_command(&binary, &request.repo, &request.base, &request.head, true);
    isolated_environment(&mut policy, request, &path, scratch.path());
    let source_policy = bounded_child(&mut policy, "strict_release_source", deadline)?;
    ensure!(
        !source_policy.stdout.trim().is_empty()
            && crate::no_warnings::warning_diagnostics(&source_policy.stdout).is_empty()
            && crate::no_warnings::warning_diagnostics(&source_policy.stderr).is_empty(),
        "strict Release source observation is empty or has warnings"
    );
    let mut completed = BTreeSet::new();
    let mut not_applicable = BTreeSet::new();
    let mut rows = Vec::with_capacity(order.len());
    let mut any_gate_failed = false;
    let mut paired_targets = paired_coordination::PairedTargets::default();
    for id in order {
        let started = Instant::now();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == id)
            .context("canonical order named an absent Gate")?;
        let common = registered_common_cargo(gate, &request.repo)?;
        let local_role = registered_roles::selected(gate);
        let specialized = paired_coordination::selected(gate)?;
        let metadata = event_metadata::selected(&manifest, gate)?;
        let role_unavailable = local_role.and_then(|role| {
            role.unavailable_reason(
                request.source_role_checkout.is_some(),
                request.approved_shadow.is_some(),
            )
        });
        let unavailable_promotion = applicability::promotion_unavailable(&request.repo, gate);
        let row = if !gate.native_evidence.is_empty() {
            json!({"id":id, "state":"not_run", "reason":"registered native platform owner is required"})
        } else if let Some(reason) = role_unavailable {
            json!({"id":id, "state":"not_run", "reason":reason})
        } else if !scoped_gate(gate)
            && !common
            && local_role.is_none()
            && source_checks::selected(gate).is_none()
            && specialized.is_none()
            && metadata.is_none()
            && unavailable_promotion.is_none()
        {
            json!({"id":id, "state":"not_run", "reason":pending_common_owner(gate)?})
        } else if gate.depends_on.iter().any(|dependency| {
            !completed.contains(dependency)
                && !(not_applicable.contains(dependency)
                    && applicability::accepts_unattached_dependency(gate, dependency))
        }) {
            json!({"id":id, "state":"not_run", "reason":"required owned predecessor not observed"})
        } else if let Some(unavailable) = unavailable_promotion {
            not_applicable.insert(id);
            unavailable
        } else {
            let terminal = if let Some(role) = specialized {
                paired_coordination::observe(
                    role,
                    request,
                    &before,
                    gate,
                    &path,
                    deadline,
                    &mut paired_targets,
                )
            } else if let Some(role) = local_role {
                registered_roles::observe(
                    role,
                    request,
                    &before,
                    gate,
                    &path,
                    scratch.path(),
                    deadline,
                )
            } else {
                observe_registered(request, gate, &path, scratch.path(), deadline, metadata)
            };
            let observed = match specialized_source_terminal(gate.id.as_str(), terminal) {
                Ok(row) => row,
                Err(error) => {
                    if report_progress {
                        report_gate_progress(&gate.id, "unconfirmed", started, None);
                    }
                    let _retained_unconfirmed_child_scratch = scratch.keep();
                    return Err(error);
                }
            };
            match observed["state"].as_str() {
                Some("observed") => {
                    completed.insert(id);
                }
                Some("not_applicable") => {
                    not_applicable.insert(id);
                }
                Some("failed") => {
                    any_gate_failed = true;
                }
                _ => {}
            }
            observed
        };
        if report_progress {
            report_gate_progress(
                &gate.id,
                row["state"].as_str().unwrap_or("unconfirmed"),
                started,
                row.get("terminalDiagnostic"),
            );
        }
        rows.push(row);
    }
    ensure!(
        before == read_source(request, deadline)?,
        "diagnostic candidate files changed during verification"
    );
    executable_paths(request)?;
    let source_component_complete = [PRECHECKS_GATE, VERSION_GATE, DEPENDENCY_GATE]
        .iter()
        .all(|id| completed.contains(*id));
    let (common_expected, common_observed, _) = canonical_common_dispatch(&manifest, &completed);
    let (_, common_not_applicable, _) = canonical_common_dispatch(&manifest, &not_applicable);
    let common_complete =
        common_expected > 0 && common_observed + common_not_applicable == common_expected;
    Ok(json!({
        "schemaVersion":1, "kind":"release_tests_source_diagnostic_component",
        "identityClass":"local_observed_child", "providerVerified":false, "complete":false, "formalAcceptance":false,
        "candidateBase":request.base, "candidateHead":request.head, "candidateTree":request.tree,
        "manifestDigest":Digest::sha256_bytes(&before.manifest).as_str(), "lockDigest":before.lock.as_str(),
        "strictSourcePolicy":{"state":"observed","stdoutDigest":Digest::sha256_bytes(source_policy.stdout.as_bytes()).as_str()},
        "sourceComponentComplete": source_component_complete,
        "commonGateExpected": common_expected, "commonGateObserved": common_observed,
        "commonGateNotApplicable": common_not_applicable,
        "commonGateComplete": common_complete,
        "anyGateFailed": any_gate_failed,
        "registeredRows":rows, "proofs":"not_run", "native":"not_run"
    }))
}

fn pending_common_owner(gate: &GateDefinition) -> Result<&'static str> {
    if crate::native_governance_integrity::is_registered_gate(&gate.id, &gate.command) {
        return Ok("source-governance observation requires its existing exact source-role owner");
    }
    if gate.id == cockpit_verification::gate_plan::RUNTIME_SHADOW_GATE_ID {
        return Ok("runtime shadow requires its bound existing Runtime/shadow tool owner");
    }
    if gate.id == cockpit_verification::retirement_policy::GATE_ID {
        return Ok("retirement gate command differs from its registered comparison owner");
    }
    if crate::cargo_test_evidence::required_rule_publication_cases(&gate.id).is_some() {
        return Ok(
            "rule-publication gate does not match the existing unfiltered test registration",
        );
    }
    if gate.id == applicability::PROMOTION
        || gate.command.iter().any(|arg| arg == "--promotion-receipt")
    {
        return Ok("documentation acceptance requires its existing promotion predecessor custody");
    }
    if crate::historical_applicability::registered_arguments(&gate.id, &gate.command).is_some() {
        return Ok("historical gate requires its established applicability and predecessor inputs");
    }
    Ok("candidate obligation has no bound local or specialized owner; no coverage claimed")
}

fn canonical_common_dispatch(
    manifest: &cockpit_verification::gate_plan::GateManifest,
    completed: &BTreeSet<String>,
) -> (usize, usize, bool) {
    let mut expected = 0;
    let mut observed = 0;
    for gate in manifest
        .gates
        .iter()
        .filter(|gate| gate.native_evidence.is_empty())
    {
        expected += 1;
        observed += usize::from(completed.contains(&gate.id));
    }
    (expected, observed, expected > 0 && expected == observed)
}

fn owned_from_entry(
    mut arguments: impl Iterator<Item = OsString>,
    bind: fn() -> Result<ParentBinding>,
) -> Result<Value> {
    ensure!(
        arguments.next().is_none(),
        "diagnostic identity, base and tool provenance must come from the authenticated controller, not CLI arguments"
    );
    let binding = bind()?;
    let _owner = session::enter()?;
    let deadline = Instant::now() + Duration::from_secs(900);
    let before = read_source(&binding, deadline)?;
    observe(&binding, before, deadline, false)
}

#[test]
fn release_source_owner_deadline_does_not_extend_the_individual_gate_cap() {
    let now = Instant::now();
    let unix_now = Duration::from_secs(100);
    let deadline = local_source_deadline(Some(3700), now, unix_now).unwrap();
    let (work_item, captured_owner) = source_child_limits(deadline);
    assert_eq!(work_item, Duration::from_secs(900));
    assert_eq!(
        captured_owner.duration_since(now),
        Duration::from_secs(3600)
    );
    assert_eq!(
        local_source_deadline(None, now, unix_now)
            .unwrap()
            .duration_since(now),
        work_item
    );
    assert!(local_source_deadline(Some(100), now, unix_now).is_err());
    assert!(local_source_deadline(Some(99), now, unix_now).is_err());
}

fn observe_locally_under_parent(lease: LocalSourceLease) -> Result<Value> {
    observe(
        &lease.scope,
        lease.captured,
        lease.deadline,
        lease.report_progress,
    )
}

fn entry(mut arguments: impl Iterator<Item = OsString>) -> Result<Value> {
    let first = arguments.next();
    if first
        .as_deref()
        .is_some_and(|mode| mode == "--local-component")
    {
        let argv = std::iter::once(OsString::from(
            "__release-tests-source-diagnostic --local-component",
        ))
        .chain(arguments);
        let local = LocalRequest::try_parse_from(argv)?;
        return observe_locally_under_parent(LocalSourceLease::establish(local)?);
    }
    owned_from_entry(first.into_iter().chain(arguments), managed_parent_binding)
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    match entry(arguments) {
        Ok(result) => {
            println!("{result}");
            if result["sourceComponentComplete"] == true && result["anyGateFailed"] == false {
                0
            } else {
                1
            }
        }
        Err(error) => {
            eprintln!("Release tests-only source component blocked: {error:#}");
            2
        }
    }
}

#[test]
fn standalone_diagnostic_uses_the_full_candidate_order_and_never_relabels_a_gate() {
    let manifest = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let (_, order) = full_gate_inventory(&manifest).unwrap();
    assert_eq!(order.len(), manifest.gates.len());
    let exact = manifest
        .gates
        .iter()
        .find(|row| row.id == PRECHECKS_GATE)
        .unwrap();
    assert!(scoped_gate(exact));
    let mut drift = exact.clone();
    drift.command.push("--drift".to_owned());
    assert!(!scoped_gate(&drift));
    let mut unknown = exact.clone();
    unknown.id = "foreign_precheck".to_owned();
    assert!(!scoped_gate(&unknown));
    assert!(!scoped_gate(
        manifest
            .gates
            .iter()
            .find(|row| { row.id == cockpit_verification::gate_plan::SOURCE_GOVERNANCE_GATE_ID })
            .unwrap()
    ));
}

#[test]
fn tests_only_source_entry_refuses_self_reported_base_and_tool_digest_without_launch() {
    let never_bind =
        || -> Result<ParentBinding> { panic!("caller facts reached the authority adapter") };
    let forged = [
        "--base",
        "caller-selected-base",
        "--cargo-sha256",
        "caller-selected-tool",
    ];
    let refused = owned_from_entry(forged.into_iter().map(OsString::from), never_bind)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("not CLI arguments"));
    let unbound = owned_from_entry(std::iter::empty(), managed_parent_binding)
        .unwrap_err()
        .to_string();
    assert!(unbound.contains("controller binding is unavailable"));
    let head = "a".repeat(40);
    assert_eq!(
        ProvenComparison::from_bound_objects(&head, &head).unwrap(),
        ProvenComparison::Equal
    );
    assert!(ProvenComparison::from_bound_objects("HEAD~1", &head).is_err());
    assert!(ProvenComparison::from_bound_objects("", &head).is_err());
    assert_eq!(
        ProvenComparison::from_bound_objects(&"b".repeat(40), &head).unwrap(),
        ProvenComparison::Distinct
    );
}

#[test]
fn source_stage_shape_drift_cannot_turn_registered_id_into_other_command() {
    let candidate = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    for expected in [
        VERSION_GATE,
        DEPENDENCY_GATE,
        cockpit_verification::retirement_policy::GATE_ID,
        "ci_hci_governance_rule_publication",
    ] {
        let mut gate = candidate
            .gates
            .iter()
            .find(|row| row.id == expected)
            .unwrap()
            .clone();
        assert!(scoped_gate(&gate));
        gate.command.push("--different-child-effect".to_owned());
        assert!(!scoped_gate(&gate));
        gate.command = vec!["cargo".into(), "publish".into(), "--dry-run".into()];
        assert!(!scoped_gate(&gate));
    }
}

#[test]
fn local_source_request_never_accepts_provider_facts_or_self_reported_tool_digest() {
    let argv = [
        "--local-component",
        "--providerVerified",
        "--cargo-sha256",
        "forged",
    ];
    let reason = entry(argv.into_iter().map(OsString::from))
        .unwrap_err()
        .to_string();
    assert!(reason.contains("unexpected argument"));
}

#[test]
fn common_cargo_shape_uses_candidate_registration_and_refuses_foreign_effects() {
    let manifest = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let native = manifest
        .gates
        .iter()
        .find(|gate| !gate.native_evidence.is_empty())
        .unwrap();
    assert!(!registered_common_cargo(native, &root).unwrap());
    let special = manifest
        .gates
        .iter()
        .find(|gate| gate.id == cockpit_cli::cross_wi_acceptance::GATE_ID)
        .unwrap();
    assert!(!registered_common_cargo(special, &root).unwrap());
    let mut selected = manifest
        .gates
        .iter()
        .find(|gate| registered_common_cargo(gate, &root).unwrap())
        .unwrap()
        .clone();
    selected.command = [
        "cargo",
        "test",
        "--locked",
        "--lib",
        "--",
        "--exact",
        "fixture_named",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert!(registered_common_cargo(&selected, &root).unwrap());
    for fixed in [
        vec!["cargo", "run", "--locked", "--bin", "not_a_test"],
        vec![
            "cargo",
            "test",
            "--locked",
            "--manifest-path",
            "../Cargo.toml",
        ],
        vec![
            "cargo",
            "test",
            "--locked",
            "--config=foreign_toolchain.toml",
        ],
        vec!["cargo", "test", "--locked", "--", "--list"],
        vec![
            "cargo",
            "test",
            "--locked",
            "--target=x86_64-pc-windows-msvc",
        ],
    ] {
        selected.command = fixed.into_iter().map(str::to_owned).collect();
        assert!(!registered_common_cargo(&selected, &root).unwrap());
    }
}

#[cfg(test)]
const COMMON_CARGO_FIXTURE: &str =
    "local_repository_gates::hosted::release_tests_source::owned_common_cargo_fixture";

#[cfg(test)]
fn fixture_toolchain(cargo: &Path) -> Result<(&Path, &Path, PathBuf)> {
    let rustc = crate::native_gate_execution::registered_test_environment::sibling_compiler(cargo);
    let prerequisite = "the Linux Common fixture requires Cargo from an installed Rustup toolchain";
    let sysroot = cargo
        .parent()
        .filter(|bin| bin.file_name().is_some_and(|name| name == "bin"))
        .and_then(Path::parent)
        .context(prerequisite)?;
    let rustup_home = sysroot
        .parent()
        .filter(|toolchains| {
            toolchains
                .file_name()
                .is_some_and(|name| name == "toolchains")
        })
        .and_then(Path::parent)
        .filter(|home| home.parent().is_some())
        .context(prerequisite)?;
    ensure!(
        cargo.is_absolute()
            && cargo.file_name().is_some_and(|name| name == "cargo")
            && cargo.canonicalize()? == cargo
            && fs::symlink_metadata(cargo)?.is_file()
            && rustc.canonicalize().ok().as_ref() == Some(&rustc)
            && fs::symlink_metadata(&rustc)?.is_file(),
        "the Linux Common fixture requires canonical Cargo and rustc from the same toolchain"
    );
    Ok((rustup_home, sysroot, rustc))
}

#[cfg(test)]
fn fixture_sysroot_matches(expected: &Path, stdout: &[u8]) -> bool {
    std::str::from_utf8(stdout)
        .ok()
        .and_then(|output| output.strip_suffix('\n'))
        .is_some_and(|line| {
            !line.contains(['\r', '\n', '\0'])
                && Path::new(line).as_os_str() == expected.as_os_str()
        })
}

#[cfg(test)]
fn fixture_rustup_home(cargo: &Path) -> Result<PathBuf> {
    let (rustup_home, sysroot, rustc) = fixture_toolchain(cargo)?;
    let output = Command::new(rustc)
        .args(["--print", "sysroot"])
        .env_clear()
        .stdin(Stdio::null())
        .output()?;
    ensure!(
        output.status.success()
            && output.stderr.is_empty()
            && fixture_sysroot_matches(sysroot, &output.stdout),
        "the Linux Common fixture compiler did not report its bound sysroot"
    );
    Ok(rustup_home.to_owned())
}

#[test]
fn real_common_registered_cargo_runs_exact_fixture_and_refuses_zero_selected() {
    let home = tempfile::tempdir().unwrap();
    let current = std::env::current_exe().unwrap();
    let cargo = Path::new(env!("CARGO"));
    let (_, sysroot, rustc) = fixture_toolchain(cargo).unwrap();
    assert!(!fixture_sysroot_matches(
        sysroot,
        b"not-an-absolute-sysroot\n"
    ));
    assert!(!fixture_sysroot_matches(sysroot, b"/tmp/foreign-sysroot\n"));
    let foreign = tempfile::tempdir().unwrap();
    let linked_cargo = foreign.path().join("toolchains/unbound/bin/cargo");
    fs::create_dir_all(linked_cargo.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(cargo, &linked_cargo).unwrap();
    assert!(fixture_toolchain(&linked_cargo).is_err());
    fs::remove_file(&linked_cargo).unwrap();
    fs::write(&linked_cargo, b"not a Cargo executable").unwrap();
    std::os::unix::fs::symlink(rustc, linked_cargo.with_file_name("rustc")).unwrap();
    assert!(fixture_toolchain(&linked_cargo).is_err());
    let output = Command::new(current)
        .args(["--exact", COMMON_CARGO_FIXTURE, "--ignored", "--nocapture"])
        .env("HOME", home.path())
        .env_remove("RUSTUP_HOME")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .any(|line| line == "common-local-terminal")
    );
}

#[test]
#[ignore = "Internal real Rust child fixture under its dedicated Linux owner"]
fn owned_common_cargo_fixture() {
    assert!(std::env::args().skip(1).eq([
        "--exact",
        COMMON_CARGO_FIXTURE,
        "--ignored",
        "--nocapture"
    ]));
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let scratch = root.path().join("owner");
    let cargo_home = scratch.join("cargo");
    fs::create_dir_all(source.join("src")).unwrap();
    fs::create_dir_all(source.join(MANIFEST).parent().unwrap()).unwrap();
    fs::create_dir_all(&cargo_home).unwrap();
    fs::create_dir_all(source.join(".cargo")).unwrap();
    fs::write(
        source.join(".cargo/config.toml"),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../.cargo/config.toml"
        )),
    )
    .unwrap();
    fs::write(
        source.join("Cargo.toml"),
        "[package]\nname='common-source-fixture'\nversion='0.0.0'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(
        source.join(LOCK),
        "version=4\n[[package]]\nname='common-source-fixture'\nversion='0.0.0'\n",
    )
    .unwrap();
    fs::write(
        source.join("src/lib.rs"),
        "#[test] fn fixture_named() { std::fs::write(std::env::temp_dir().join(\"fixture-common-dispatched\"), b\"dispatched\").unwrap(); }\n",
    )
    .unwrap();
    let schema: Value = serde_json::from_slice(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let args = |case| ["cargo", "test", "--locked", "--lib", "--", "--exact", case];
    let fixture = json!({
        "schemaVersion": schema["schemaVersion"],
        "gates": [
            {"id":"fixture_common_exact_named", "category":"ci", "command": args("fixture_named")},
            {"id":"fixture_common_zero", "category":"ci", "command": args("missing_named")},
            {"id":"fixture_future_common", "category":"ci", "command":["cargo", "run", "--locked", "--bin", "future-test"]}
        ]
    });
    fs::write(source.join(MANIFEST), serde_json::to_vec(&fixture).unwrap()).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("/usr/bin/git")
            .current_dir(&source)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "register exact local test rows",
    ]);
    let source_head = git(&["rev-parse", "HEAD"]);
    let tree = git(&["rev-parse", "HEAD^{tree}"]);
    let cargo = Path::new(env!("CARGO")).to_owned();
    let rustup_home = fixture_rustup_home(&cargo).unwrap();
    let lease = LocalSourceLease::establish(LocalRequest {
        owner_deadline_unix: None,
        repo: source.clone(),
        base: source_head.clone(),
        head: source_head,
        tree,
        cargo: cargo.clone(),
        cargo_home: cargo_home.canonicalize().unwrap(),
        rustup_home: rustup_home.clone(),
        source_role_checkout: None,
        source_runtime_sha256: None,
        source_shadow_sha256: None,
    })
    .unwrap();
    let path = executable_paths(&lease.scope).unwrap();
    let captured =
        crate::repository_gate_inventory::parse_manifest(&lease.captured.manifest).unwrap();
    let positive = captured
        .gates
        .iter()
        .find(|gate| gate.id == "fixture_common_exact_named")
        .unwrap();
    let zero = captured
        .gates
        .iter()
        .find(|gate| gate.id == "fixture_common_zero")
        .unwrap();
    let deadline = lease.deadline.min(Instant::now() + Duration::from_secs(35));
    let row = observe_registered(&lease.scope, positive, &path, &scratch, deadline, None).unwrap();
    assert_eq!(row["state"], "observed");
    let dispatched = scratch.join("fixture-common-dispatched");
    assert_eq!(fs::read(&dispatched).unwrap(), b"dispatched");
    fs::remove_file(&dispatched).unwrap();
    assert!(observe_registered(&lease.scope, zero, &path, &scratch, deadline, None).is_err());
    assert_eq!(read_source(&lease.scope, deadline).unwrap(), lease.captured);
    assert!(lease.captured.cargo_alias.is_some());
    let missing = captured
        .gates
        .iter()
        .find(|gate| gate.id == "fixture_future_common")
        .unwrap();
    assert!(!registered_common_cargo(missing, &source).unwrap());
    let delivered = BTreeSet::from([positive.id.clone()]);
    assert_eq!(
        canonical_common_dispatch(&captured, &delivered),
        (3, 1, false)
    );
    let projectable_but_still_incomplete = BTreeSet::from([positive.id.clone(), zero.id.clone()]);
    assert_eq!(
        canonical_common_dispatch(&captured, &projectable_but_still_incomplete),
        (3, 2, false)
    );
    assert!(pending_common_owner(missing).unwrap().contains("no bound"));

    let ancestor_config = root.path().join(".cargo");
    fs::create_dir(&ancestor_config).unwrap();
    let unsafe_alias = b"[alias]\ncoverage=[\"check\"]\n";
    fs::write(ancestor_config.join("config.toml"), unsafe_alias).unwrap();
    let refused =
        observe_registered(&lease.scope, positive, &path, &scratch, deadline, None).unwrap_err();
    let refused = refused.downcast_ref::<SourceGateFailure>().unwrap();
    assert_eq!(refused.phase, "pre_dispatch_configuration");
    assert_eq!(refused.exit_code, None);
    assert_eq!(refused.signal, None);
    assert!(!dispatched.exists());
    fs::remove_file(ancestor_config.join("config.toml")).unwrap();
    fs::remove_dir(ancestor_config).unwrap();

    fs::write(source.join(".cargo/config.toml"), unsafe_alias).unwrap();
    git(&["add", ".cargo/config.toml"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "change the candidate Cargo alias",
    ]);
    let changed_head = git(&["rev-parse", "HEAD"]);
    let changed_tree = git(&["rev-parse", "HEAD^{tree}"]);
    let refused = LocalSourceLease::establish(LocalRequest {
        owner_deadline_unix: None,
        repo: source,
        base: lease.scope.head.clone(),
        head: changed_head,
        tree: changed_tree,
        cargo,
        cargo_home: cargo_home.canonicalize().unwrap(),
        rustup_home,
        source_role_checkout: None,
        source_runtime_sha256: None,
        source_shadow_sha256: None,
    })
    .err()
    .expect("changed committed candidate config cannot gain scope");
    assert!(
        refused.to_string().contains("differs from reviewed bytes"),
        "{refused:#}"
    );

    println!("\ncommon-local-terminal");
}

#[test]
fn retirement_source_requires_a_real_comparison_terminal() {
    let report = |base| {
        json!({"retiredFeatures":1,"trackedFilesChecked":1,"historyMatches":0,
               "baselineState":base,"findings":[]})
        .to_string()
    };
    assert!(require_retirement_observation(&report("preserved")).is_ok());
    assert!(require_retirement_observation(&report("initial_enrollment")).is_ok());
    assert!(require_retirement_observation(&report("not_compared")).is_err());
    assert!(require_retirement_observation("{}").is_err());
    assert!(require_retirement_observation("retirement passed").is_err());
    assert!(
        require_retirement_observation(
            &json!({"baselineState":"preserved","findings":[{"path":"fixture"}]}).to_string()
        )
        .is_err()
    );
}
