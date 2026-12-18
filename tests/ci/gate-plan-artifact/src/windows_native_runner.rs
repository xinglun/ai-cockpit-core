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
                observe_fixture_and_pinned_git(&command, cutoff)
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
        head == "1443bdc88dc0d7e2875296882af9999e0deec337"
            && tree == "e06a8a157d9b8b83c19897b03cfe62aea168420f",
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
    let out = bounded(&mut exact, 900)?;
    if let Ok(stdout) = std::str::from_utf8(&out.stdout) {
        const NAME: &str = "windows_pinned_git_version_with_canonical_cwd_exits_inside_owned_job";
        let verdict = if out.status.success() { "ok" } else { "FAILED" };
        let wanted_verdict = format!("test {NAME} ... {verdict}");
        let wanted_section = format!("---- {NAME} stdout ----");
        if stdout.ends_with('\n')
            && stdout.lines().filter(|row| *row == wanted_verdict).count() == 1
            && stdout.lines().filter(|row| *row == wanted_section).count() == 1
            && stdout
                .lines()
                .filter(|row| *row == "running 1 test")
                .count()
                == 1
        {
            let mut seen = std::collections::BTreeSet::new();
            let markers = stdout
                .lines()
                .filter(|row| row.starts_with("windows_git_probe_v1 "));
            for row in markers.take(8) {
                if row.len() <= 176 && seen.insert(row) {
                    eprintln!("{row}");
                }
            }
        }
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
