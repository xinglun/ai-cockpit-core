use super::windows_local_slots::{WindowsRole, execute};
use super::windows_native_checks::{
    has_locked_cargo_options, selected_local_windows_checks,
    suite_failure::{Failure, Reason, Stage},
};
use anyhow::{Context, Result, ensure};
use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::{Command, ExitStatus, Output};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;
use std::{env, fs, thread};

impl WindowsRole {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Boundaries => "boundaries",
            Self::RepositoryLifecycle => "repository-library-lifecycle",
            Self::RepositoryRemaining => "repository-library-remaining",
        }
    }

    fn scratch_component(self) -> &'static str {
        match self {
            Self::Boundaries => "b",
            Self::RepositoryLifecycle => "l",
            Self::RepositoryRemaining => "r",
        }
    }

    fn parse(s: &str) -> Result<Self> {
        match s {
            "boundaries" => Ok(Self::Boundaries),
            "repository-library-lifecycle" => Ok(Self::RepositoryLifecycle),
            "repository-library-remaining" => Ok(Self::RepositoryRemaining),
            _ => anyhow::bail!("unknown Windows native suite: {s}"),
        }
    }
}

fn native_slots(cpu: usize, available_memory_mib: Option<u64>) -> NonZeroUsize {
    let by_cpu = (cpu / 2).max(1);
    let by_memory = available_memory_mib.map_or(1, |mib| if mib >= 8192 { 2 } else { 1 });
    NonZeroUsize::new(by_cpu.min(by_memory)).unwrap_or(NonZeroUsize::MIN)
}

fn memory_probe() -> Option<Command> {
    let shell = std::path::PathBuf::from(env::var_os("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut command = Command::new(shell);
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "(Get-CimInstance -ClassName Win32_OperatingSystem -ErrorAction Stop).FreePhysicalMemory",
    ]);
    Some(command)
}

fn available_memory_mib(deadline: Option<Instant>) -> Option<u64> {
    let result = match deadline {
        None => memory_probe()?.output().ok()?,
        Some(cutoff) => owned_probe(&mut memory_probe()?, cutoff).ok()?,
    };
    if !result.status.success() {
        return None;
    }
    let value = String::from_utf8(result.stdout).ok()?;
    Some(value.trim().parse::<u64>().ok()? / 1024)
}

fn owned_probe(command: &mut Command, deadline: Instant) -> std::io::Result<Output> {
    #[cfg(target_os = "windows")]
    return super::windows_owned_process::output_windows_command_until(
        command,
        deadline,
        NonZeroUsize::new(16 * 1024).expect("fixed Windows probe byte limit is nonzero"),
    );

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (command, deadline);
        Err(std::io::Error::other(
            "native Windows probe requires a Windows host",
        ))
    }
}

fn run_registered_child(
    command: &mut Command,
    deadline: Option<Instant>,
) -> std::io::Result<ExitStatus> {
    let Some(cutoff) = deadline else {
        return command.status();
    };
    #[cfg(target_os = "windows")]
    return super::windows_owned_process::wait_windows_command_until(command, cutoff);

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (command, cutoff);
        Err(std::io::Error::other(
            "native Windows tests require a Windows host",
        ))
    }
}

fn ensure_current_git_source(repo: &Path) -> Result<()> {
    let tested = env::var("GITHUB_SHA")?;
    let head = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(repo)
        .output()?;
    ensure!(
        head.status.success() && String::from_utf8(head.stdout)?.trim() == tested,
        "Windows native shard source changed from the exact tested candidate"
    );
    let tracked = Command::new("git")
        .args(["status", "--porcelain=v1", "--untracked-files=no"])
        .current_dir(repo)
        .output()?;
    ensure!(
        tracked.status.success() && tracked.stdout.is_empty(),
        "Windows native shard tracked source differs from the tested candidate"
    );
    Ok(())
}

pub(super) fn run() -> Result<()> {
    let suites = super::windows_suite_aggregation::selected_suites()
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let roles = suites
        .iter()
        .map(|s| WindowsRole::parse(s))
        .collect::<Result<Vec<_>>>()?;
    let repo =
        fs::canonicalize(env::var_os("GITHUB_WORKSPACE").context("missing Windows source root")?)?;
    ensure_current_git_source(&repo)?;
    let target = repo.join("target");
    let initial = super::windows_suite_aggregation::current_local_binding(&target)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let scratch = tempfile::Builder::new()
        .prefix("w")
        .tempdir_in(env::var_os("RUNNER_TEMP").context("missing scratch directory")?)?;
    let result_root = target.join("windows-local-role-receipts");
    ensure!(
        !result_root.exists(),
        "native Windows receipts already exist for this attempt"
    );
    let runner = env::current_exe()?.with_file_name("cockpit-ci-build-warning-runner.exe");
    ensure!(
        fs::symlink_metadata(&runner)?.is_file(),
        "missing pinned Windows warning runner"
    );
    execute_registered_windows_suites(
        &repo,
        scratch.path(),
        &target.join("ci-failure-diagnostics"),
        &runner,
        &roles,
        None,
        None,
    )?;
    ensure_current_git_source(&repo)?;
    let current = super::windows_suite_aggregation::current_local_binding(&target)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    ensure!(
        current == initial,
        "Windows native binding changed while running local suites"
    );
    fs::create_dir(&result_root)?;
    for suite in suites {
        let role = result_root.join(&suite);
        fs::create_dir(&role)?;
        let receipt = super::windows_suite_aggregation::bound_suite_receipt(&suite, &current)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        serde_json::to_writer_pretty(
            fs::File::create_new(role.join("ci-revision-binding.json"))?,
            &current,
        )?;
        serde_json::to_writer_pretty(
            fs::File::create_new(role.join("windows-suite-result.json"))?,
            &receipt,
        )?;
    }
    Ok(())
}

fn record_owner_failure(marker: Option<&AtomicI32>, failure: Failure) {
    if let (Some(marker), Some(code)) = (marker, failure.encode()) {
        marker.fetch_min(code, Ordering::Relaxed);
    }
}

#[cfg(target_os = "windows")]
fn observe_phase<T>(marker: &AtomicI32, stage: Stage, result: Result<T>) -> Result<T> {
    if let Err(error) = &result {
        let kind = error
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind);
        let reason = match kind {
            Some(std::io::ErrorKind::TimedOut) => Reason::Deadline,
            Some(_) => Reason::Io,
            None => Reason::Rejected,
        };
        record_owner_failure(Some(marker), Failure::Stage(stage, reason));
    }
    result
}

fn execute_registered_windows_suites(
    repo: &Path,
    scratch: &Path,
    diagnostics: &Path,
    runner: &Path,
    roles: &[WindowsRole],
    deadline: Option<Instant>,
    marker: Option<&AtomicI32>,
) -> Result<()> {
    let test_only = deadline.is_some();
    let cpu = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let slots = native_slots(cpu, available_memory_mib(deadline));
    let cargo_jobs = OsString::from((cpu / slots.get()).max(1).to_string());
    let observations = execute(roles, slots, |shard, role| -> Result<()> {
        let shard_root = scratch.join(format!("shard-{shard}"));
        let role_temp = scratch.join(role.scratch_component());
        fs::create_dir_all(&role_temp).inspect_err(|_| {
            record_owner_failure(marker, Failure::Stage(Stage::Scratch, Reason::Io));
        })?;
        for (index, check) in selected_local_windows_checks(test_only)
            .enumerate()
            .filter(|(_, check)| check.role == role)
        {
            if test_only && index != 3 {
                continue;
            }
            if marker.is_some() && !has_locked_cargo_options(check.arguments) {
                record_owner_failure(marker, Failure::Check(index, Reason::Rejected));
            }
            ensure!(
                has_locked_cargo_options(check.arguments),
                "Windows native check lost its exact Cargo dependency lock: {}",
                check.name
            );
            let mut command = Command::new(runner);
            command.current_dir(repo).arg("check-command");
            if check.require_test_result || (test_only && check.arguments.starts_with("test ")) {
                command.arg("--require-test-result");
            }
            command
                .args(["--", "cargo"])
                .args(check.arguments.split_ascii_whitespace())
                .env("CARGO_TARGET_DIR", shard_root.join("cargo-target"))
                .env("CARGO_BUILD_JOBS", &cargo_jobs)
                .env("TMP", &role_temp)
                .env("TEMP", &role_temp)
                .env("TMPDIR", &role_temp)
                .env("CI_FAILURE_DIAGNOSTIC_DIR", diagnostics)
                .env(
                    "CI_FAILURE_DIAGNOSTIC_SCOPE",
                    format!("windows-{}", role.name()),
                )
                .env_remove("GIT_CONFIG_GLOBAL")
                .env_remove("GIT_CONFIG_NOSYSTEM");
            if test_only {
                command.env("CARGO_NET_OFFLINE", "true");
            }
            if check.isolate_git {
                command
                    .env("GIT_CONFIG_GLOBAL", "NUL")
                    .env("GIT_CONFIG_NOSYSTEM", "1");
            }
            println!("Windows {}: {}", role.name(), check.name);
            let observed = if let Some(cutoff) = deadline
                && index == 3 && role == WindowsRole::Boundaries
                && check.arguments == "test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1"
                && !check.isolate_git
            {
                if test_only && std::env::var("COCKPIT_TEMP_WINDOWS_PINNED_GIT_DIAGNOSTIC").as_deref() == Ok("1") {
                    observe_fixture_and_pinned_git(&command, cutoff)
                } else {
                    observe_portable_fixture_targets(&command, cutoff)
                }
            } else {
                run_registered_child(&mut command, deadline)
            };
            match &observed {
                Ok(status) if !status.success() => {
                    record_owner_failure(
                        marker,
                        Failure::Check(index, Reason::Exit(status.code())),
                    );
                }
                Err(error) => {
                    let reason = if error.kind() == std::io::ErrorKind::TimedOut {
                        Reason::Deadline
                    } else if index == 3 && deadline.is_some() && error.kind() == std::io::ErrorKind::InvalidData {
                        Reason::Rejected
                    } else {
                        Reason::Io
                    };
                    record_owner_failure(marker, Failure::Check(index, reason));
                }
                _ => {}
            }
            let result = observed.with_context(|| {
                if test_only {
                    format!("owned Windows check did not complete: {}", check.name)
                } else {
                    format!("could not start {}", check.name)
                }
            })?;
            ensure!(
                result.success(),
                "Windows {}: {} failed ({result})",
                role.name(),
                check.name
            );
        }
        Ok(())
    })
    .map_err(|reason| {
        record_owner_failure(marker, Failure::Stage(Stage::Schedule, Reason::Rejected));
        anyhow::anyhow!("Windows shard scheduling failed: {reason:?}")
    })?;
    let mut failures = Vec::new();
    for (role, result) in observations {
        if let Err(reason) = result {
            failures.push(format!("{}: {reason:#}", role.name()));
        }
    }
    ensure!(
        failures.is_empty(),
        "Windows native suites failed:\n{}",
        failures.join("\n")
    );
    Ok(())
}

fn accepts_native_suite_budget_seconds(seconds: u64) -> bool {
    let approved_maximum =
        u64::from(super::windows_native_checks::MAX_WINDOWS_NATIVE_SUITE_MINUTES) * 60;
    (1..=approved_maximum).contains(&seconds)
}

#[cfg(target_os = "windows")]
pub(super) fn observe_test_only(
    repo: &Path,
    scratch: &Path,
    head: &str,
    tree: &str,
    suite_budget_seconds: u64,
    marker: &AtomicI32,
) -> Result<()> {
    ensure!(
        cfg!(all(
            target_os = "windows",
            target_arch = "x86_64",
            target_env = "msvc"
        )),
        "Windows test-only suites require native x64 MSVC"
    );
    ensure!(
        accepts_native_suite_budget_seconds(suite_budget_seconds),
        "missing or out-of-policy reviewed Windows native suite budget"
    );
    let deadline = Instant::now()
        .checked_add(std::time::Duration::from_secs(suite_budget_seconds))
        .context("reviewed Windows suite budget cannot be represented")?;
    let repo = repo.canonicalize()?;
    let scratch = scratch.canonicalize()?;
    ensure!(
        !repo.starts_with(&scratch)
            && !scratch.starts_with(&repo)
            && repo == env::current_dir()?.canonicalize()?,
        "Windows test scope requires separate local scratch"
    );
    let verify = || -> Result<()> {
        let exact = |s: &str| {
            s.len() == 40
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        ensure!(
            exact(head) && exact(tree),
            "Windows test scope requires exact commit and tree IDs"
        );
        let git = |args: &[&str]| -> Result<String> {
            let mut command = Command::new("git");
            command
                .args(["--no-replace-objects", "--no-optional-locks"])
                .args(args)
                .env("GIT_NO_LAZY_FETCH", "1")
                .env("GIT_CONFIG_GLOBAL", "NUL")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(&repo);
            let result = owned_probe(&mut command, deadline)?;
            ensure!(
                result.status.success() && result.stderr.is_empty(),
                "could not observe exact Windows test checkout"
            );
            Ok(String::from_utf8(result.stdout)?.trim().to_owned())
        };
        ensure!(
            Path::new(&git(&["rev-parse", "--show-toplevel"])?).canonicalize()? == repo
                && git(&["rev-parse", "--verify", "HEAD"])? == head
                && git(&["rev-parse", "--verify", "HEAD^{tree}"])? == tree
                && git(&["status", "--porcelain=v1", "--untracked-files=no"])?.is_empty(),
            "Windows tests-only source does not match its exact clean candidate"
        );
        Ok(())
    };
    ensure!(
        !env::vars_os().any(|(key, _)| key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")),
        "Git environment overrides are not accepted by the Windows tests-only entry"
    );
    observe_phase(marker, Stage::Before, verify())?;
    let runner = env::current_exe()?.with_file_name("cockpit-ci-build-warning-runner.exe");
    ensure!(
        fs::symlink_metadata(&runner)?.is_file(),
        "missing pinned Windows warning runner"
    );
    let scratch = observe_phase(
        marker,
        Stage::Scratch,
        tempfile::Builder::new()
            .prefix("w")
            .tempdir_in(scratch)
            .map_err(Into::into),
    )?;
    ensure!(
        head == "afe3ba5f45dad1308f4b8791114126c6e6f408dc"
            && tree == "efb92486cf8d5ec95c0b795ec08b8a88d46647d6",
        "wrong source for scoped Windows composition thresholds"
    );
    let check = selected_local_windows_checks(true)
        .nth(3)
        .context("missing exact stock Windows check index")?;
    ensure!(
        check.role == WindowsRole::Boundaries
            && !check.isolate_git
            && check.arguments
                == "test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1",
        "the exact stock Windows composition check changed"
    );
    let roles = [WindowsRole::Boundaries];
    execute_registered_windows_suites(
        &repo,
        scratch.path(),
        &scratch.path().join("diagnostics"),
        &runner,
        &roles,
        Some(deadline),
        Some(marker),
    )?;
    observe_phase(marker, Stage::After, verify())?;
    observe_phase(marker, Stage::Cleanup, scratch.close().map_err(Into::into))?;
    let within_deadline = Instant::now() < deadline;
    if !within_deadline {
        record_owner_failure(Some(marker), Failure::Stage(Stage::After, Reason::Deadline));
    }
    ensure!(within_deadline, "native Windows test-only cutoff expired");
    println!(
        "windows_composition_boundaries_test_only class=local_phase_observation candidate={head} tree={tree} check=3 formal_receipt=false"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_scratch_components_remain_short_and_disjoint() {
        let roles = [
            WindowsRole::Boundaries,
            WindowsRole::RepositoryLifecycle,
            WindowsRole::RepositoryRemaining,
        ];
        let components = roles.map(WindowsRole::scratch_component);
        assert!(components.iter().all(|name| name.len() == 1));
        assert_eq!(
            components
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            roles.len()
        );
    }

    #[test]
    fn slots_require_measured_memory_and_cpu_headroom() {
        assert_eq!(native_slots(8, None).get(), 1);
        assert_eq!(native_slots(8, Some(8191)).get(), 1);
        assert_eq!(native_slots(2, Some(16384)).get(), 1);
        assert_eq!(native_slots(8, Some(8192)).get(), 2);
    }
    #[test]
    fn windows_deadline_fixtures_are_exact_and_stay_in_the_existing_test_only_boundary_role() {
        let maximum =
            u64::from(super::super::windows_native_checks::MAX_WINDOWS_NATIVE_SUITE_MINUTES) * 60;
        assert!(!accepts_native_suite_budget_seconds(0));
        assert!(accepts_native_suite_budget_seconds(1));
        assert!(accepts_native_suite_budget_seconds(maximum));
        assert!(!accepts_native_suite_budget_seconds(maximum + 1));
        let ordinary = selected_local_windows_checks(false).collect::<Vec<_>>();
        let diagnostic = selected_local_windows_checks(true).collect::<Vec<_>>();
        assert!(
            ordinary.iter().map(|check| check.name).eq(diagnostic
                .iter()
                .take(ordinary.len())
                .map(|check| check.name))
        );
        let [added] = &diagnostic[ordinary.len()..] else {
            panic!("the deadline pair must have exactly one owned Windows boundary check");
        };
        assert_eq!(added.role, WindowsRole::Boundaries);
        assert!(added.require_test_result);
        assert!(added.arguments.split_ascii_whitespace().eq([
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-verification",
            "--test",
            "owned_windows_command",
            "--",
            "--exact",
            "--test-threads=1",
            "one_absolute_cutoff_stops_owned_child_and_prevents_next_launch",
            "native_git_probe_style_capture_refuses_a_truncated_stream",
        ]));
    }
}

#[cfg(any(windows, test))]
fn composition_case_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 144
        && name.split("::").all(|label| {
            label
                .as_bytes()
                .first()
                .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

#[cfg(windows)]
fn project_owned_windows_path(
    raw: &str,
    raw_root: &str,
) -> Result<(&'static str, &'static str), &'static str> {
    if raw.contains(['"', '`']) {
        return Err("path_quoted");
    }
    let windows = |value: &str| value.replace('\\', "/").to_ascii_lowercase();
    let path = windows(raw);
    let root = windows(raw_root);
    let prefix = if path.starts_with("//?/") {
        "verbatim"
    } else {
        "drive"
    };
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let root = root
        .strip_prefix("//?/")
        .unwrap_or(&root)
        .trim_end_matches('/');
    let bytes = path.as_bytes();
    if !matches!(bytes, [drive, b':', b'/', ..] if drive.is_ascii_alphabetic()) {
        return Err("path_not_absolute_drive");
    }
    if path[3..]
        .split('/')
        .any(|part| part.is_empty() || matches!(part, "." | "..") || part.contains(':'))
    {
        return Err("path_unsafe_component");
    }
    let relative = path
        .strip_prefix(root)
        .and_then(|suffix| suffix.strip_prefix('/'))
        .ok_or("path_outside_owned_root")?;
    let segments: Vec<_> = relative.split('/').collect();
    let hex = |hash: &str| {
        hash.len() == 16
            && hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    let layout = match segments.as_slice() {
        ["debug", "deps", _] => "debug_deps",
        ["debug", "build", "cockpit-verification", hash, "out", _] if hex(hash) => {
            "package_build_out"
        }
        _ => "other_owned_lexical",
    };
    Ok((prefix, layout))
}

#[cfg(windows)]
#[derive(Debug)]
struct CompositionCompilerArtifact {
    canonical: std::path::PathBuf,
    digest: [u8; 32],
}

#[cfg(windows)]
fn composition_diagnostic_same_spelling(a: &Path, b: &Path) -> bool {
    let normal = |p: &Path| {
        let p = p.to_str()?.replace('\\', "/");
        Some(p.strip_prefix("//?/").unwrap_or(&p).to_owned())
    };
    matches!((normal(a), normal(b)), (Some(left), Some(right)) if left.eq_ignore_ascii_case(&right))
}

#[cfg(windows)]
fn composition_diagnostic_hash(path: &Path, deadline: Instant) -> Option<[u8; 32]> {
    use sha2::Digest;
    use std::io::Read;
    const MAX: u64 = 128 * 1024 * 1024;
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || !(1..=MAX).contains(&metadata.len()) {
        return None;
    }
    let mut reader = file.take(MAX + 1);
    let mut hash = sha2::Sha256::new();
    let mut count = 0_u64;
    let mut buffer = [0_u8; 32768];
    loop {
        if Instant::now() >= deadline {
            return None;
        }
        let n = reader.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        count += n as u64;
    }
    (count == metadata.len() && count <= MAX).then(|| hash.finalize().into())
}

#[cfg(windows)]
fn composition_diagnostic_observed_file(
    path: &Path,
    target_root: &Path,
    label: &str,
    deadline: Instant,
) -> Option<CompositionCompilerArtifact> {
    if Instant::now() >= deadline {
        return None;
    }
    let root = target_root.canonicalize().ok()?;
    if !composition_diagnostic_same_spelling(target_root, &root) {
        return None;
    }
    project_owned_windows_path(path.to_str()?, root.to_str()?).ok()?;
    let canonical = path.canonicalize().ok()?;
    if !canonical.starts_with(&root)
        || !composition_diagnostic_same_spelling(path, &canonical)
        || !fs::symlink_metadata(path).ok()?.is_file()
    {
        return None;
    }
    let stem = match label {
        "lib" => "cockpit_verification-",
        "execution" => "execution-",
        "composition" => "composition-",
        _ => return None,
    };
    let hash = canonical
        .file_name()?
        .to_str()?
        .strip_prefix(stem)?
        .strip_suffix(".exe")?;
    if hash.len() != 16
        || !hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let digest = composition_diagnostic_hash(&canonical, deadline)?;
    Some(CompositionCompilerArtifact { canonical, digest })
}

#[cfg(windows)]
fn composition_cargo_artifact_label<'a>(
    r: &'a serde_json::Value,
    pkgid: &str,
) -> Option<(&'static str, &'static str, &'a str, &'a str, &'a str)> {
    if r["reason"] != "compiler-artifact"
        || r["package_id"] != pkgid
        || r["profile"]["test"] != true
    {
        return None;
    }
    let target = &r["target"];
    let which = if target["kind"] == serde_json::json!(["test"])
        && target["crate_types"] == serde_json::json!(["bin"])
    {
        match target["name"].as_str()? {
            "composition" => ("composition", "tests/composition.rs"),
            "execution" => ("execution", "tests/execution.rs"),
            _ => return None,
        }
    } else if target["kind"] == serde_json::json!(["lib"])
        && target["crate_types"] == serde_json::json!(["lib"])
        && target["name"] == "cockpit_verification"
    {
        ("lib", "src/lib.rs")
    } else {
        return None;
    };
    Some((
        which.0,
        which.1,
        r["manifest_path"].as_str()?,
        target["src_path"].as_str()?,
        r["executable"].as_str()?,
    ))
}

#[cfg(windows)]
fn composition_diagnostic_source_rebound(stock: &Command, deadline: Instant) -> bool {
    let Some(repo) = stock.get_current_dir() else {
        return false;
    };
    let Some(cutoff) = Instant::now()
        .checked_add(std::time::Duration::from_secs(3))
        .map(|cutoff| cutoff.min(deadline))
    else {
        return false;
    };
    [
        (
            &["rev-parse", "--verify", "HEAD"][..],
            "afe3ba5f45dad1308f4b8791114126c6e6f408dc",
        ),
        (
            &["rev-parse", "--verify", "HEAD^{tree}"][..],
            "efb92486cf8d5ec95c0b795ec08b8a88d46647d6",
        ),
        (
            &["status", "--porcelain=v1", "--untracked-files=no"][..],
            "",
        ),
    ]
    .into_iter()
    .all(|(args, expected)| {
        let mut command = Command::new("git");
        command
            .current_dir(repo)
            .args(["--no-replace-objects", "--no-optional-locks"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1");
        owned_probe(&mut command, cutoff).ok().is_some_and(|out| {
            out.status.success()
                && out.stderr.is_empty()
                && std::str::from_utf8(&out.stdout)
                    .ok()
                    .is_some_and(|text| text.trim_end_matches(['\r', '\n']) == expected)
        })
    })
}

#[cfg(windows)]
fn parse_composition_test_list(bytes: &[u8]) -> Result<Vec<&str>, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "list_encoding")?;
    if !text.ends_with('\n') {
        return Err("list_shape");
    }
    let mut names = Vec::new();
    for row in text.lines() {
        let name = row.strip_suffix(": test").ok_or("list_shape")?;
        if !composition_case_name(name) {
            return Err("list_name");
        }
        if names.last().is_some_and(|prior| *prior >= name) {
            return Err("list_order");
        }
        names.push(name);
        if names.len() > 256 {
            return Err("list_count");
        }
    }
    if names.is_empty() {
        return Err("list_count");
    }
    Ok(names)
}

#[cfg(windows)]
fn composition_test_list(
    stock: &Command,
    proven: &CompositionCompilerArtifact,
    deadline: Instant,
) -> Result<Vec<String>, &'static str> {
    let repo = stock.get_current_dir().ok_or("list_scope")?;
    let now = Instant::now();
    let cutoff = now
        .checked_add(std::time::Duration::from_secs(5))
        .ok_or("list_budget")?
        .min(deadline);
    if cutoff <= now {
        return Err("list_budget");
    }
    if composition_diagnostic_hash(&proven.canonical, cutoff) != Some(proven.digest) {
        return Err("list_identity");
    }
    let mut cmd = Command::new(&proven.canonical);
    cmd.current_dir(repo.join("crates/cockpit-verification"))
        .args(["--list", "--format", "terse"]);
    for (key, value) in stock.get_envs() {
        if let Some(value) = value {
            cmd.env(key, value);
        } else {
            cmd.env_remove(key);
        }
    }
    let out = execution_observe(
        "roster_capture",
        super::windows_owned_process::output_windows_command_until(
            &mut cmd,
            cutoff,
            NonZeroUsize::new(1024 * 1024).expect("fixed roster cap"),
        ),
    )
    .ok_or("list_capture")?;
    if !out.status.success() || !out.stderr.is_empty() {
        return Err("list_terminal");
    }
    if composition_diagnostic_hash(&proven.canonical, cutoff) != Some(proven.digest) {
        return Err("list_identity");
    }
    parse_composition_test_list(&out.stdout)
        .map(|rows| rows.into_iter().map(str::to_owned).collect())
}

#[cfg(windows)]
#[allow(
    dead_code,
    reason = "The diagnostic borrows only the shared exact libtest evidence API"
)]

mod captured_execution_evidence {
    include!("../../../../crates/cockpit-evidence/src/cargo_suite_evidence.rs");

    pub(super) fn reject_reason(
        stdout: &str,
        roster: &BTreeSet<String>,
        child: Option<i32>,
    ) -> (&'static str, usize, usize, usize, usize) {
        let bytes = stdout.len();
        let lines = stdout.lines().count();
        let mut verdicts = 0;
        let mut headers = 0;
        let mut footers = 0;
        let mut long_line = false;
        for line in stdout.lines() {
            verdicts += usize::from(libtest_verdict(line).is_some());
            headers += usize::from(libtest_suite_start(line).is_some());
            footers += usize::from(line.starts_with("test result: "));
            long_line |= line.len() > 2048;
        }
        let reason = if child == Some(0) {
            let (suites, malformed) = cargo_test_suites(stdout);
            if let [suite] = suites.as_slice() {
                if malformed {
                    "frame_malformed"
                } else if !suite.has_passing_terminal() {
                    "pass_terminal"
                } else if !suite_has_consistent_successful_terminal(suite) {
                    "pass_counts"
                } else if roster
                    .iter()
                    .any(|name| selector_verdict_count(&suites, name) != 1)
                {
                    "roster_mismatch"
                } else {
                    "valid"
                }
            } else {
                "suite_count"
            }
        } else if bytes > 64 * 1024 {
            "byte_cap"
        } else if lines > 1024 {
            "line_count_cap"
        } else if long_line {
            "line_size_cap"
        } else if verdicts > 256 {
            "verdict_cap"
        } else {
            fn failure_terminal(line: &str) -> Option<TestSuiteTerminal> {
                let terminal =
                    libtest_terminal_counts(line.strip_prefix("test result: FAILED. ")?)?;
                (terminal.failed > 0).then_some(terminal)
            }
            let (_, malformed) = suites_with_terminal(stdout, |line| {
                libtest_terminal(line).or_else(|| failure_terminal(line))
            });
            if malformed {
                "frame_malformed"
            } else if !stdout
                .lines()
                .rfind(|line| !line.trim().is_empty())
                .is_some_and(|line| failure_terminal(line).is_some())
            {
                "failed_terminal"
            } else if let Some(suites) = complete_failed_suites(stdout) {
                if let [suite] = suites.as_slice() {
                    if !suite.verdicts.keys().eq(roster.iter()) {
                        "roster_mismatch"
                    } else if let Some(names) = registered_failed_selectors(stdout, roster) {
                        if !(1..=27).contains(&names.len()) {
                            "name_count"
                        } else if !names.iter().all(|name| super::composition_case_name(name)) {
                            "name_shape"
                        } else if child != Some(101) {
                            "child_not_101"
                        } else {
                            "valid"
                        }
                    } else {
                        "shared_unconfirmed"
                    }
                } else {
                    "suite_count"
                }
            } else {
                "failure_counts"
            }
        };
        (reason, lines, verdicts, headers, footers)
    }
}

#[cfg(windows)]
fn execution_phase<T>(name: &'static str, action: impl FnOnce() -> Option<T>) -> Option<T> {
    eprintln!(
        "windows_execution_phase_v1 scope=execution phase={name} event=enter outcome=pending os=none"
    );
    let result = action();
    let outcome = if result.is_some() {
        "observed"
    } else {
        "unconfirmed"
    };
    eprintln!(
        "windows_execution_phase_v1 scope=execution phase={name} event=exit outcome={outcome} os=none"
    );
    result
}

#[cfg(windows)]
fn execution_observe<T>(phase: &'static str, outcome: std::io::Result<T>) -> Option<T> {
    match outcome {
        Ok(value) => Some(value),
        Err(error) => {
            let kind = match error.kind() {
                std::io::ErrorKind::TimedOut => "timeout",
                std::io::ErrorKind::PermissionDenied => "permission",
                std::io::ErrorKind::NotFound => "not_found",
                std::io::ErrorKind::InvalidInput => "invalid_input",
                std::io::ErrorKind::InvalidData => "invalid_data",
                std::io::ErrorKind::BrokenPipe => "broken_pipe",
                _ => "other",
            };
            let code = error
                .raw_os_error()
                .map_or_else(|| "none".to_owned(), |code| code.to_string());
            eprintln!(
                "windows_execution_phase_v1 scope=execution phase={phase} event=io outcome={kind} os={code}"
            );
            None
        }
    }
}

#[cfg(windows)]
fn execution_attribution(
    stock: &Command,
    deadline: Instant,
) -> Option<(ExitStatus, &'static str, Vec<String>)> {
    const CAPTURE: NonZeroUsize = NonZeroUsize::new(4 * 1024 * 1024).expect("bounded output");
    let repo = execution_phase("checkout_root", || {
        execution_observe("checkout_root", stock.get_current_dir()?.canonicalize())
    })?;
    let pkg = execution_phase("package_root", || {
        execution_observe(
            "package_root",
            repo.join("crates/cockpit-verification").canonicalize(),
        )
    })?;
    let target_root = stock
        .get_envs()
        .find(|(key, _)| *key == "CARGO_TARGET_DIR")
        .and_then(|(_, value)| value.map(std::path::PathBuf::from))?;
    execution_phase("source_before", || {
        (pkg.starts_with(&repo) && composition_diagnostic_source_rebound(stock, deadline))
            .then_some(())
    })?;
    let inherit = |command: &mut Command| {
        for (key, value) in stock.get_envs() {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
    };
    let cargo = |phase: &'static str, argv: &[&str], wrapped: bool, require_result: bool| {
        let mut command = Command::new(if wrapped {
            stock.get_program()
        } else {
            std::ffi::OsStr::new("cargo")
        });
        command.current_dir(&repo);
        if wrapped {
            command.arg("check-command");
            if require_result {
                command.arg("--require-test-result");
            }
            command.args(["--", "cargo"]);
        }
        command.args(argv);
        inherit(&mut command);
        execution_phase(phase, || {
            execution_observe(
                phase,
                super::windows_owned_process::output_windows_command_until(
                    &mut command,
                    deadline,
                    CAPTURE,
                ),
            )
        })
    };
    let package = cargo(
        "pkgid_capture",
        &[
            "pkgid",
            "--locked",
            "--offline",
            "-p",
            "cockpit-verification",
        ],
        false,
        false,
    )?;
    let pkgid = execution_phase("pkgid_witness", || {
        if !package.status.success()
            || !package.stderr.is_empty()
            || !package.stdout.ends_with(b"\n")
        {
            return None;
        }
        let mut rows = std::str::from_utf8(&package.stdout).ok()?.lines();
        let name = rows.next().filter(|row| {
            row.len() <= 1024 && row.starts_with("path+file://") && row.contains('#')
        })?;
        if rows.next().is_some() {
            return None;
        }
        Some(name)
    })?;
    let build = cargo(
        "compile_capture",
        &[
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--test",
            "execution",
            "--no-run",
            "--message-format=json",
        ],
        true,
        false,
    )?;
    let (ended, compiler_error, compiler_warning, inventory) =
        execution_phase("compile_witness", || {
            let build_log = std::str::from_utf8(&build.stdout).ok()?;
            if !build_log.ends_with('\n') {
                return None;
            }
            let manifest =
                execution_observe("compile_witness", pkg.join("Cargo.toml").canonicalize())?;
            let mut inventory = None;
            let mut ended = None;
            let mut compiler_error = false;
            let mut compiler_warning = false;
            for line in build_log.lines() {
                if ended.is_some() || line.len() > 65536 {
                    return None;
                }
                let value: serde_json::Value = serde_json::from_str(line).ok()?;
                if value["reason"] == "build-finished" {
                    ended = value["success"].as_bool();
                    ended?;
                    continue;
                }
                if value["reason"] == "compiler-message" {
                    compiler_error |= value["message"]["level"] == "error";
                    compiler_warning |= value["message"]["level"] == "warning";
                }
                if let Some((label, relative, manifest_path, reported_source, exe)) =
                    composition_cargo_artifact_label(&value, pkgid)
                {
                    if label != "execution"
                        || inventory.is_some()
                        || execution_observe(
                            "compile_witness",
                            Path::new(manifest_path).canonicalize(),
                        )? != manifest
                        || execution_observe(
                            "compile_witness",
                            Path::new(reported_source).canonicalize(),
                        )? != execution_observe(
                            "compile_witness",
                            pkg.join(relative).canonicalize(),
                        )?
                    {
                        return None;
                    }
                    inventory = Some(std::path::PathBuf::from(exe));
                }
            }
            ended.map(|ended| (Some(ended), compiler_error, compiler_warning, inventory))
        })?;
    if ended == Some(false)
        && compiler_error
        && inventory.is_none()
        && build.status.code() == Some(101)
    {
        return composition_diagnostic_source_rebound(stock, deadline).then_some((
            build.status,
            "compile",
            Vec::new(),
        ));
    }
    if ended != Some(true) || !build.status.success() || compiler_error || compiler_warning {
        return None;
    }

    let artifact = execution_phase("artifact_bind", || {
        composition_diagnostic_observed_file(&inventory?, &target_root, "execution", deadline)
    })?;
    let roster: std::collections::BTreeSet<String> = execution_phase("roster_capture", || {
        match composition_test_list(stock, &artifact, deadline) {
            Ok(rows) => Some(rows.into_iter().collect()),
            Err(reason) => {
                let kind = match reason {
                    "list_budget" => "timeout",
                    "list_capture" => "other",
                    "list_identity" => "invalid_data",
                    _ => "invalid_input",
                };
                eprintln!(
                    "windows_execution_phase_v1 scope=execution phase=roster_capture event=detail outcome={kind} os=none"
                );
                None
            }
        }
    })?;
    execution_phase("artifact_before", || {
        (composition_diagnostic_hash(&artifact.canonical, deadline) == Some(artifact.digest))
            .then_some(())
    })?;
    let run = cargo(
        "cargo_run_capture",
        &[
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--test",
            "execution",
            "--",
            "--test-threads=1",
        ],
        true,
        true,
    )?;
    execution_phase("source_after", || {
        composition_diagnostic_source_rebound(stock, deadline).then_some(())
    })?;
    execution_phase("artifact_after", || {
        let file = composition_diagnostic_observed_file(
            &artifact.canonical,
            &target_root,
            "execution",
            deadline,
        )?;
        (file.canonical == artifact.canonical && file.digest == artifact.digest).then_some(())
    })?;
    execution_phase("cargo_run_witness", || {
        let stream = std::str::from_utf8(&run.stderr).ok()?;
        let mut entries = stream
            .lines()
            .filter_map(|row| row.trim_start().strip_prefix("Running "));
        let path = entries
            .next()?
            .strip_prefix("tests/execution.rs (")
            .or_else(|| {
                stream.lines().find_map(|row| {
                    row.trim_start()
                        .strip_prefix("Running tests\\execution.rs (")
                })
            })?
            .strip_suffix(')')?;
        let path = path
            .strip_prefix('"')
            .and_then(|text| text.strip_suffix('"'))
            .unwrap_or(path);
        if entries.next().is_some() || !stream.ends_with('\n') {
            return None;
        }
        let observed = execution_observe("cargo_run_witness", repo.join(path).canonicalize())?;
        (observed == artifact.canonical).then_some(())
    })?;
    execution_phase("libtest_witness", || {
        let code = run.status.code();
        let numeric = code.map_or_else(|| "unknown".to_owned(), |value| value.to_string());
        let (reason, lines, verdicts, headers, footers) = if run.stdout.is_empty() {
            ("empty_stdout", 0, 0, 0, 0)
        } else if !run.stdout.ends_with(b"\n") {
            ("missing_lf", 0, 0, 0, 0)
        } else if let Ok(stdout) = std::str::from_utf8(&run.stdout) {
            captured_execution_evidence::reject_reason(stdout, &roster, code)
        } else {
            ("invalid_utf8", 0, 0, 0, 0)
        };
        eprintln!(
            "windows_libtest_witness_v1 child={numeric} reject={reason} bytes={} lines={lines} verdicts={verdicts} headers={headers} footers={footers} roster={}",
            run.stdout.len(),
            roster.len()
        );
        if !run.stdout.ends_with(b"\n") {
            return None;
        }
        let stdout = std::str::from_utf8(&run.stdout).ok()?;
        if run.status.success() {
            let (suites, malformed) = captured_execution_evidence::cargo_test_suites(stdout);
            let [suite] = suites.as_slice() else {
                return None;
            };
            return (!malformed
                && suite.has_passing_terminal()
                && captured_execution_evidence::suite_has_consistent_successful_terminal(suite)
                && roster.iter().all(|name| {
                    captured_execution_evidence::selector_verdict_count(&suites, name) == 1
                }))
            .then_some((run.status, "passed", Vec::new()));
        }
        let failed = captured_execution_evidence::registered_failed_selectors(stdout, &roster)?;
        if (1..=27).contains(&failed.len())
            && failed.iter().all(|name| composition_case_name(name))
            && run.status.code() == Some(101)
        {
            Some((run.status, "cases", failed))
        } else {
            None
        }
    })
}

#[cfg(windows)]
fn observe_execution_attribution(stock: &Command, cutoff: Instant) -> std::io::Result<ExitStatus> {
    let deadline = Instant::now()
        .checked_add(std::time::Duration::from_secs(900))
        .unwrap_or(cutoff)
        .min(cutoff);
    match execution_attribution(stock, deadline) {
        Some((status, stage, names)) => {
            let count = names.len();
            let cases = if count == 0 {
                "none".to_owned()
            } else {
                names.join(",")
            };
            eprintln!(
                "windows_execution_attribution_v1 stage={stage} exit={} count={count} cases={cases}",
                status.code().expect("typed exit")
            );
            Ok(status)
        }
        None => {
            eprintln!(
                "windows_execution_attribution_v1 stage=unknown exit=unknown count=0 cases=none"
            );
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "isolated execution attribution unconfirmed",
            ))
        }
    }
}

#[cfg(windows)]
fn observe_portable_fixture_targets(
    stock: &Command,
    cutoff: Instant,
) -> std::io::Result<ExitStatus> {
    let result = observe_stock_cost_target(stock, cutoff);
    let cost = match result {
        Ok(status) if status.success() => {
            eprintln!(
                "windows_fixture_validation_v1 target=cost_observation state=passed exit=0 count=6"
            );
            status
        }
        Ok(status)
            if status
                .code()
                .is_some_and(|code| (1..=65535).contains(&code)) =>
        {
            eprintln!(
                "windows_fixture_validation_v1 target=cost_observation state=failed exit={} count=unknown",
                status.code().expect("known exit")
            );
            status
        }
        _ => {
            eprintln!(
                "windows_fixture_validation_v1 target=cost_observation state=unknown exit=unknown count=unknown"
            );
            eprintln!(
                "windows_fixture_validation_v1 target=execution state=not_run exit=unknown count=unknown"
            );
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "cost target completion unconfirmed",
            ));
        }
    };
    let execution = observe_execution_attribution(stock, cutoff);
    match &execution {
        Ok(status) if status.success() => eprintln!(
            "windows_fixture_validation_v1 target=execution state=passed exit=0 count=unknown"
        ),
        Ok(status)
            if status
                .code()
                .is_some_and(|code| (1..=65535).contains(&code)) =>
        {
            eprintln!(
                "windows_fixture_validation_v1 target=execution state=failed exit={} count=unknown",
                status.code().expect("known exit")
            );
        }
        _ => eprintln!(
            "windows_fixture_validation_v1 target=execution state=unknown exit=unknown count=unknown"
        ),
    }
    let execution = execution?;
    if !cost.success() {
        Ok(cost)
    } else {
        Ok(execution)
    }
}

#[cfg(windows)]
fn observe_stock_cost_target(stock: &Command, cutoff: Instant) -> std::io::Result<ExitStatus> {
    let now = Instant::now();
    let deadline = now
        .checked_add(std::time::Duration::from_secs(900))
        .unwrap_or(cutoff)
        .min(cutoff);
    if deadline <= now {
        return Err(std::io::ErrorKind::TimedOut.into());
    }
    let mut command = Command::new(stock.get_program());
    command
        .current_dir(
            stock
                .get_current_dir()
                .ok_or_else(|| std::io::Error::other("missing stock working directory"))?,
        )
        .args([
            "check-command",
            "--require-test-result",
            "--",
            "cargo",
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--test",
            "cost_observation",
            "--",
            "--test-threads=1",
        ]);
    for (key, value) in stock.get_envs() {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    let out = super::windows_owned_process::output_windows_command_until(
        &mut command,
        deadline,
        NonZeroUsize::new(4 * 1024 * 1024).expect("bounded cost output"),
    )?;
    if out.status.success() {
        let stdout =
            std::str::from_utf8(&out.stdout).map_err(|_| std::io::ErrorKind::InvalidData)?;
        let (suites, malformed) = captured_execution_evidence::cargo_test_suites(stdout);
        if malformed || !stdout.ends_with('\n')
            || stdout.lines().filter(|line| *line == "running 6 tests").count() != 1
            || !stdout.lines().rfind(|line| !line.trim().is_empty()).is_some_and(|line| line.starts_with("test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;"))
            || !matches!(suites.as_slice(), [suite] if captured_execution_evidence::suite_has_consistent_successful_terminal(suite) && suite.has_passing_terminal())
        {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
    }
    Ok(out.status)
}

#[cfg(windows)]
fn observe_fixture_and_pinned_git(stock: &Command, cutoff: Instant) -> std::io::Result<ExitStatus> {
    use std::time::Duration;
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(900))
        .unwrap_or(cutoff)
        .min(cutoff);
    let repo = stock
        .get_current_dir()
        .ok_or_else(|| std::io::Error::other("candidate directory missing"))?;
    let pkg = repo.join("crates/cockpit-verification");
    let inherit = |command: &mut Command| {
        for (key, value) in stock.get_envs() {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
    };
    let bounded = |command: &mut Command, seconds| {
        let sub = Instant::now()
            .checked_add(Duration::from_secs(seconds))
            .unwrap_or(deadline)
            .min(deadline);
        inherit(command);
        super::windows_owned_process::output_windows_command_until(
            command,
            sub,
            NonZeroUsize::new(1024 * 1024).expect("bounded output"),
        )
    };
    let where_exe = std::path::PathBuf::from(
        env::var_os("SystemRoot")
            .ok_or_else(|| std::io::Error::other("owned SystemRoot missing"))?,
    )
    .join("System32")
    .join("where.exe")
    .canonicalize()?;
    for (name, filename) in [("true", "true.exe"), ("false", "false.exe")] {
        let mut command = Command::new(&where_exe);
        command.current_dir(&pkg).arg(filename);
        let state = match bounded(&mut command, 5) {
            Ok(out) if out.status.code() == Some(1) && out.stdout.is_empty() => "not_found",
            Ok(out) if out.status.success() && !out.stdout.is_empty() => "found",
            _ => "unknown",
        };
        eprintln!("windows_fixture_tool_v1 tool={name} state={state}");
    }
    let fixture_probe = || -> std::io::Result<bool> {
        let target = stock
            .get_envs()
            .find_map(|(key, value)| (key == "TMP").then_some(value).flatten())
            .ok_or_else(|| std::io::Error::other("owned scratch missing"))?;
        let scratch = tempfile::Builder::new()
            .prefix("fixture-contrast")
            .tempdir_in(target)?;
        let fixture = scratch.path().join("verification-fixture.exe");
        let rustc =
            env::var_os("RUSTC").ok_or_else(|| std::io::Error::other("pinned compiler missing"))?;
        let mut build = Command::new(rustc);
        build
            .current_dir(&pkg)
            .args([
                "--edition=2024",
                "-Dwarnings",
                "--crate-name",
                "verification_fixture",
            ])
            .arg(pkg.join("tests/fixtures/verification_process.rs"))
            .arg("-o")
            .arg(&fixture);
        let compiled = bounded(&mut build, 45)?;
        if !compiled.status.success()
            || !compiled.stderr.is_empty()
            || !fs::symlink_metadata(&fixture)?.is_file()
        {
            return Ok(false);
        }
        for code in [0, 1] {
            let mut command = Command::new(&fixture);
            command.current_dir(&pkg).arg("exit").arg(code.to_string());
            let out = bounded(&mut command, 5)?;
            if out.status.code() != Some(code) || !out.stdout.is_empty() || !out.stderr.is_empty() {
                return Ok(false);
            }
        }
        Ok(true)
    };
    let state = match fixture_probe() {
        Ok(true) => "exit_zero_and_one",
        _ => "unknown",
    };
    eprintln!("windows_fixture_tool_v1 tool=rust_fixture state={state}");
    let mut exact = Command::new(stock.get_program());
    exact.current_dir(repo).args([
        "check-command",
        "--require-test-result",
        "--",
        "cargo",
        "test",
        "--locked",
        "-p",
        "cockpit-verification",
        "--test",
        "execution",
        "--",
        "--exact",
        "windows_pinned_git_version_with_canonical_cwd_exits_inside_owned_job",
        "--test-threads=1",
        "--show-output",
    ]);
    let out = match bounded(&mut exact, 900) {
        Ok(out) => out,
        Err(error) => {
            let child = error
                .raw_os_error()
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
            let state = if error.kind() == std::io::ErrorKind::TimedOut {
                "timeout"
            } else {
                "io"
            };
            eprintln!("windows_git_relay_v2 state={state} child={child} accepted=0");
            return Err(error);
        }
    };
    let numeric = out
        .status
        .code()
        .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
    let stdout = windows_git_frame(&out.stdout, out.status.code(), "stdout");
    let stderr = windows_git_frame(&out.stderr, out.status.code(), "stderr");
    let (state, rows) = match (stdout, stderr) {
        (Some(rows), None) => ("stdout", rows),
        (None, Some(rows)) => ("stderr", rows),
        (Some(_), Some(_)) => ("ambiguous", Vec::new()),
        (None, None) => ("no_frame", Vec::new()),
    };
    eprintln!(
        "windows_git_relay_v2 state={state} child={numeric} accepted={}",
        rows.len()
    );
    for row in rows {
        eprintln!("{row}");
    }
    eprintln!(
        "windows_fixture_tool_v1 tool=pinned_git_control state={}",
        match out.status.code() {
            Some(0) => "passed",
            Some(101) => "failed",
            _ => "unknown",
        }
    );
    Ok(out.status)
}

#[cfg(windows)]
fn windows_git_frame<'a>(bytes: &'a [u8], code: Option<i32>, stream: &str) -> Option<Vec<&'a str>> {
    const NAME: &str = "windows_pinned_git_version_with_canonical_cwd_exits_inside_owned_job";
    const PREFIX: &str = "windows_git_probe_v2 ";
    let bytes_len = bytes.len().min(1_048_576);
    let (encoding, text) = match std::str::from_utf8(bytes) {
        Ok(text) if text.ends_with('\n') => ("complete", text),
        Ok("") => ("empty", ""),
        Ok(text) => ("partial", text),
        Err(_) => ("invalid", ""),
    };
    let verdict = if code == Some(0) { "ok" } else { "FAILED" };
    let verdict = format!("test {NAME} ... {verdict}");
    let section = format!("---- {NAME} stdout ----");
    let count =
        |predicate: &dyn Fn(&str) -> bool| text.lines().filter(|line| predicate(line)).count();
    let starts = count(&|line| line == "running 1 test");
    let verdicts = count(&|line| line == verdict);
    let sections = count(&|line| line == section);
    let footers = count(&|line| line.starts_with("test result: "));
    let markers = count(&|line| line.starts_with(PREFIX));
    let state = if encoding != "complete" {
        encoding
    } else if !matches!(code, Some(0 | 101)) {
        "child_unknown"
    } else if starts != 1 || verdicts != 1 || sections != 1 || footers != 1 {
        "shape"
    } else if markers > 15 {
        "marker_count"
    } else {
        "frame"
    };
    eprintln!(
        "windows_git_frame_v2 stream={stream} state={state} bytes={bytes_len} starts={starts} verdicts={verdicts} sections={sections} footers={footers} markers={markers}"
    );
    if state != "frame" {
        return None;
    }
    let terminal = text.lines().rfind(|line| !line.trim().is_empty())?;
    let expected_terminal = if code == Some(0) {
        "test result: ok. 1 passed; 0 failed; 0 ignored;"
    } else {
        "test result: FAILED. 0 passed; 1 failed; 0 ignored;"
    };
    if !terminal.starts_with(expected_terminal) {
        eprintln!("windows_git_frame_detail_v2 stream={stream} state=terminal_rejected");
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut rows = Vec::new();
    for row in text
        .lines()
        .skip_while(|line| *line != section)
        .skip(1)
        .take_while(|line| {
            !matches!(*line, "successes:" | "failures:") && !line.starts_with("test result: ")
        })
        .filter(|line| line.starts_with(PREFIX))
    {
        let Some((key, event)) = windows_git_marker_key(row) else {
            eprintln!("windows_git_frame_detail_v2 stream={stream} state=marker_rejected");
            return None;
        };
        if !seen.insert((key, event)) {
            eprintln!("windows_git_frame_detail_v2 stream={stream} state=marker_duplicate");
            return None;
        }
        rows.push(row);
    }
    if rows.len() != markers {
        eprintln!("windows_git_frame_detail_v2 stream={stream} state=marker_outside");
        return None;
    }
    Some(rows)
}

#[cfg(windows)]
fn windows_git_marker_key(row: &str) -> Option<(&str, &str)> {
    if row.len() > 164 {
        return None;
    }
    let (phase, detail) = row
        .strip_prefix("windows_git_probe_v2 phase=")?
        .split_once(" state=")?;
    let code = |value: &str| {
        value == "unknown" || value.parse::<i32>().is_ok_and(|n| n.to_string() == value)
    };
    let event = match (phase, detail) {
        ("locate" | "git_parent" | "tmp" | "pinned_only" | "pinned_cwd", "enter") => "enter",
        ("locate" | "git_parent" | "tmp", "ok") => "terminal",
        ("utf8", "ok" | "invalid")
        | ("first_path" | "parent_input" | "basename", "ok" | "missing") => "terminal",
        ("pinned_only" | "pinned_cwd", "executor_error" | "no_record") => "terminal",
        ("locate_exit", rest) if rest.strip_prefix("exit code=").is_some_and(code) => "terminal",
        ("locate" | "git_parent" | "tmp", rest)
            if rest.strip_prefix("io code=").is_some_and(code) =>
        {
            "terminal"
        }
        ("pinned_only" | "pinned_cwd", rest) => {
            let mut fields = rest.strip_prefix("observed ")?.split(' ');
            for key in ["spawned=", "passed=", "timeout=", "uncertain="] {
                if !matches!(fields.next()?.strip_prefix(key)?, "true" | "false") {
                    return None;
                }
            }
            if !code(fields.next()?.strip_prefix("code=")?) || fields.next().is_some() {
                return None;
            }
            "terminal"
        }
        _ => return None,
    };
    Some((phase, event))
}
