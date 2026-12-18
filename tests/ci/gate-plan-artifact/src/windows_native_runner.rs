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
            if test_only && index > 3 {
                break;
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
            #[cfg(windows)]
            let observed = if let Some(cutoff) = deadline
                && index == 3 && role == WindowsRole::Boundaries
                && check.arguments == "test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1"
                && !check.isolate_git
            {
                observe_composition_child(&mut command, cutoff)
            } else {
                run_registered_child(&mut command, deadline)
            };
            #[cfg(not(windows))]
            let observed = run_registered_child(&mut command, deadline);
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
    ensure!(head == "5bf0030a2928467f2ca907784c864754cb6a0887", "Windows temporary prefix requires exact candidate");
    let roles = vec![WindowsRole::Boundaries];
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
        "windows_native_test_only class=local_composition_prefix_observation candidate={head} tree={tree} roles=1 checks=4 formal_receipt=false"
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

#[cfg(test)]
fn composition_diagnostic<'a>(stdout: &'a [u8], stderr: &[u8]) -> Option<(&'static str, Vec<&'a str>)> {
    let stdout = std::str::from_utf8(stdout).ok()?;
    let stderr = std::str::from_utf8(stderr).ok()?;
    if !stdout.ends_with('\n') || !stderr.ends_with('\n') {
        return None;
    }
    let mut trailers = stderr.lines().filter(|line| line.starts_with("error: test failed, to rerun pass "));
    let target = match trailers.next()? {
        "error: test failed, to rerun pass `-p cockpit-verification --lib`" | "error: test failed, to rerun pass `--lib`" => "lib",
        "error: test failed, to rerun pass `-p cockpit-verification --test execution`" | "error: test failed, to rerun pass `--test execution`" => "execution",
        "error: test failed, to rerun pass `-p cockpit-verification --test composition`" | "error: test failed, to rerun pass `--test composition`" => "composition",
        _ => return None,
    };
    if trailers.next().is_some() { return None; }
    let mut reverse = stdout.lines().rev().skip_while(|line| line.is_empty());
    let footer = reverse.next()?.strip_prefix("test result: FAILED. ")?;
    let (passed, rest) = footer.split_once(" passed; ")?;
    let (failed, rest) = rest.split_once(" failed; ")?;
    let (ignored, rest) = rest.split_once(" ignored; ")?;
    let (measured, rest) = rest.split_once(" measured; ")?;
    let (filtered, time) = rest.split_once(" filtered out; finished in ")?;
    let (seconds, fraction) = time.strip_suffix('s')?.split_once('.')?;
    let decimal = |value: &str| {
        (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| value.parse::<usize>().ok()).flatten()
    };
    let [passed, failed, ignored, measured] = [decimal(passed)?, decimal(failed)?, decimal(ignored)?, decimal(measured)?];
    decimal(filtered)?;
    decimal(seconds)?;
    decimal(fraction)?;
    if !(1..=8).contains(&failed) || measured != 0 { return None; }
    let suite = reverse.take_while(|line| !line.starts_with("test result: ")).collect::<Vec<_>>();
    let header = suite.iter().rposition(|line| line.starts_with("running "))?;
    let (declared, unit) = suite[header].strip_prefix("running ")?.split_once(' ')?;
    let declared = decimal(declared)?;
    if unit != if declared == 1 { "test" } else { "tests" } || declared != passed.checked_add(failed)?.checked_add(ignored)? {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut names = Vec::new();
    let mut accepted = 0;
    let mut skipped = 0;
    for line in suite[..header].iter().rev().take_while(|line| **line != "failures:") {
        if line.is_empty() { continue; }
        let line = line.strip_prefix("test ")?;
        let (name, failed) = if let Some(name) = line.strip_suffix(" ... FAILED") {
            (name, true)
        } else if let Some(name) = line.strip_suffix(" ... ok") {
            accepted += 1;
            (name, false)
        } else if let Some(name) = line.strip_suffix(" ... ignored").or_else(|| line.split_once(" ... ignored, ").map(|(name, _)| name)) {
            skipped += 1;
            (name, false)
        } else { return None; };
        if !composition_case_name(name) || !seen.insert(name) { return None; }
        if failed { names.push(name); }
    }
    (accepted == passed && skipped == ignored && names.len() == failed).then_some((target, names))
}

#[cfg(any(windows, test))]
fn composition_case_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 144 && name.split("::").all(|label| {
        label.as_bytes().first().is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
            && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

#[cfg(any(windows, test))]
fn classify_composition_start(stdout: &[u8], stderr: &[u8]) -> (&'static str, &'static str, &'static str, &'static str) {
    let (Ok(stdout), Ok(stderr)) = (std::str::from_utf8(stdout), std::str::from_utf8(stderr)) else {
        return ("unknown", "unknown", "unknown", "invalid_utf8");
    };
    let transcript = if stdout.is_empty() {
        "stdout_empty"
    } else if stdout.ends_with('\n') && stderr.ends_with('\n') {
        "closed"
    } else {
        "open_or_empty_stderr"
    };
    let started = stdout.lines().filter(|line| {
        let Some((count, unit)) = line.strip_prefix("running ").and_then(|s| s.split_once(' ')) else { return false; };
        !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()) && matches!(unit, "test" | "tests")
    }).count();
    let footer = stdout.lines().filter(|line| line.starts_with("test result: FAILED. ")).count();
    let libtest = match (started, footer) {
        (0,0) => "not_observed",
        (0,_) => "footer_without_start",
        (_,0) => "running_without_footer",
        (_,1) => "footer_seen",
        (_,_) => "duplicate_failed_footer",
    };
    let trailer_count = stderr.lines().filter(|line| line.starts_with("error: test failed, to rerun pass ")).count();
    let trailer_known = stderr.lines().any(|line| {
        let Some(selector) = line.strip_prefix("error: test failed, to rerun pass `").and_then(|s| s.strip_suffix('`')) else { return false; };
        matches!(selector.strip_prefix("-p cockpit-verification ").unwrap_or(selector), "--lib" | "--test execution" | "--test composition")
    });
    let trailer = match (trailer_count, trailer_known) {
        (0,_) => "absent",
        (1,true) => "recognized",
        (1,false) => "unrecognized",
        _ => "duplicate",
    };
    let compiler = stderr.lines().any(|line| line.starts_with("error: could not compile `") || line.starts_with("error: linking with `"));
    let never_executed = stderr.lines().any(|line| line.starts_with("error: could not execute process `") && line.ends_with("(never executed)"));
    let not_successful = stderr.lines().any(|line| {
        line.starts_with("  process didn't exit successfully: `")
            || line.starts_with("error: process didn't exit successfully: `")
    });
    let cargo = match (compiler, never_executed, not_successful, trailer_known) {
        (true,false,false,false) => "compiler_error_family",
        (false,true,false,_) => "executable_never_started_marker",
        (false,false,true,true) => "test_process_nonzero_marker",
        (false,false,false,true) => "known_test_rerun_trailer",
        (false,false,false,false) => "unclassified",
        _ => "ambiguous",
    };
    (cargo, libtest, trailer, transcript)
}


#[cfg(any(windows, test))]
fn windows_bound_cargo_harness<'a>(
    stderr: &'a str, mut authenticate: impl FnMut(&'a str, &str) -> bool,
) -> Option<(&'static str, usize)> {
    if !stderr.ends_with('\n') { return None; }
    let mut trailers = stderr.lines().filter_map(|line| line.strip_prefix("error: test failed, to rerun pass "));
    let selector = trailers.next()?.strip_prefix('`')?.strip_suffix('`')?;
    let expected = match selector.strip_prefix("-p cockpit-verification ").unwrap_or(selector) {
        "--lib" => "lib",
        "--test execution" => "execution",
        "--test composition" => "composition",
        _ => return None,
    };
    if trailers.next().is_some() { return None; }
    let mut seen = std::collections::BTreeSet::new();
    let mut last = "";
    for notice in stderr.lines().filter_map(|line| line.trim_start().strip_prefix("Running ")) {
        let (source, outside) = notice.split_once(" (")?;
        let target = match source.replace('\\', "/").as_str() {
            "unittests src/lib.rs" => "lib",
            "tests/execution.rs" => "execution",
            "tests/composition.rs" => "composition",
            _ => return None,
        };
        let path = outside.strip_suffix(')')?;
        if path.is_empty() || !seen.insert(target) || !authenticate(path, target) { return None; }
        last = target;
    }
    (last == expected).then_some((expected, seen.len()))
}

#[cfg(test)]
fn windows_outer_roster_with_private_failure_payload(stdout: &str, launches: usize) -> Option<Vec<&str>> {
    if !stdout.ends_with('\n') || !(1..=3).contains(&launches) { return None; }
    let lines: Vec<_> = stdout.lines().filter(|line| !line.is_empty()).collect();
    let parse = |value: &str| value.parse::<usize>().ok().filter(|_| value.bytes().all(|byte| byte.is_ascii_digit()));
    let footer = |line: &str, failed: bool| -> Option<(usize,usize,usize)> {
        let body = line.strip_prefix(if failed { "test result: FAILED. " } else { "test result: ok. " })?;
        let (pass, tail) = body.split_once(" passed; ")?;
        let (fail, tail) = tail.split_once(" failed; ")?;
        let (ignored, tail) = tail.split_once(" ignored; 0 measured; ")?;
        let (filtered, duration) = tail.split_once(" filtered out; finished in ")?;
        let (seconds, fraction) = duration.strip_suffix('s')?.split_once('.')?;
        parse(filtered)?; parse(seconds)?; parse(fraction)?;
        Some((parse(pass)?, parse(fail)?, parse(ignored)?))
    };
    let mut at = 0;
    for index in 0..launches {
        let (count, unit) = lines.get(at)?.strip_prefix("running ")?.split_once(' ')?;
        let expected = parse(count)?;
        if unit != if expected == 1 { "test" } else { "tests" } { return None; }
        at += 1;
        let mut cases = std::collections::BTreeSet::new();
        let mut red = Vec::new();
        let mut passed = 0;
        let mut ignored = 0;
        for _ in 0..expected {
            let verdict = lines.get(at)?.strip_prefix("test ")?;
            at += 1;
            let (name, status) = if let Some(name) = verdict.strip_suffix(" ... FAILED") { (name, 0) }
            else if let Some(name) = verdict.strip_suffix(" ... ok") { (name, 1) }
            else if let Some(name) = verdict.strip_suffix(" ... ignored").or_else(|| verdict.split_once(" ... ignored, ").map(|(name, _)| name)) { (name, 2) }
            else { return None; };
            if !composition_case_name(name) || !cases.insert(name) { return None; }
            match status { 0 => red.push(name), 1 => passed += 1, _ => ignored += 1 }
        }
        if index + 1 < launches {
            if !red.is_empty() || footer(lines.get(at)?, false)? != (passed,0,ignored) { return None; }
            at += 1;
            continue;
        }
        if !(1..=8).contains(&red.len()) || *lines.get(at)? != "failures:" || footer(lines.last()?, true)? != (passed, red.len(), ignored) { return None; }
        let summary_at = lines.len().checked_sub(red.len()+2)?;
        if summary_at <= at || *lines.get(summary_at)? != "failures:"
            || !lines[at + 1..summary_at].iter().any(|line| footer(line, true).is_some())
        { return None; }
        let summary = lines[summary_at+1..lines.len()-1].iter().map(|line| {
            let name = line.strip_prefix("    ")?;
            composition_case_name(name).then_some(name)
        }).collect::<Option<std::collections::BTreeSet<_>>>()?;
        if summary.len() != red.len() || !red.iter().all(|case| summary.contains(case)) { return None; }
        return Some(red);
    }
    None
}


#[cfg(any(windows, test))]
fn project_command_sgr(line: &str) -> Option<(String, bool)> {
    if line.len() > 2048 { return None; }
    let mut output = String::with_capacity(line.len());
    let mut chars = line.chars();
    let mut sgr = 0;
    while let Some(character) = chars.next() {
        if character != '\x1b' {
            if character.is_control() && character != '\t' { return None; }
            output.push(character);
            continue;
        }
        sgr += 1;
        if sgr > 8 || chars.next()? != '[' { return None; }
        let mut parameters = 0;
        loop {
            let next = chars.next()?;
            if next == 'm' { break; }
            if !next.is_ascii_digit() && next != ';' { return None; }
            parameters += 1;
            if parameters > 24 { return None; }
        }
    }
    Some((output, sgr != 0))
}

#[cfg(any(windows, test))]
fn project_composition_running(stderr: &str) -> Result<(&'static str, &'static str, String), &'static str> {
    let mut trailers = stderr.lines().filter_map(|line| line.strip_prefix("error: test failed, to rerun pass "));
    let selector = trailers.next().and_then(|line| line.strip_prefix('`')).and_then(|line| line.strip_suffix('`')).ok_or("trailer_shape")?;
    let label = match selector.strip_prefix("-p cockpit-verification ").unwrap_or(selector) {
        "--lib" => "lib", "--test execution" => "execution", "--test composition" => "composition",
        _ => return Err("trailer_shape"),
    };
    if trailers.next().is_some() { return Err("trailer_duplicate"); }
    let mut seen = std::collections::BTreeSet::new();
    let mut last = None;
    let mut decorated = false;
    for line in stderr.lines().filter(|line| line.contains("Running")) {
        let (normalized, sgr) = project_command_sgr(line).ok_or("running_terminal_control")?;
        let Some(notice) = normalized.trim_start().strip_prefix("Running ") else { continue; };
        let (source, outside) = notice.split_once(" (").ok_or("running_shape")?;
        let observed = match source.replace('\\', "/").as_str() {
            "unittests src/lib.rs" => "lib", "tests/execution.rs" => "execution", "tests/composition.rs" => "composition",
            _ => return Err("running_label"),
        };
        if !seen.insert(observed) { return Err("running_duplicate"); }
        let path = outside.strip_suffix(')').filter(|path| !path.is_empty()).ok_or("running_shape")?;
        decorated |= sgr;
        last = Some((observed, path.to_owned()));
    }
    let (observed, path) = last.ok_or("running_unseen")?;
    let render = if decorated { "sgr" } else { "plain" };
    if observed != label { return Err("running_trailer_mismatch"); }
    Ok((label, render, path))
}

#[cfg(any(windows, test))]
fn project_owned_windows_path(raw: &str, raw_root: &str) -> Result<(&'static str, &'static str), &'static str> {
    if raw.contains(['"', '`']) { return Err("path_quoted"); }
    let windows = |value: &str| value.replace('\\', "/").to_ascii_lowercase();
    let path = windows(raw);
    let root = windows(raw_root);
    let prefix = if path.starts_with("//?/") { "verbatim" } else { "drive" };
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let root = root.strip_prefix("//?/").unwrap_or(&root).trim_end_matches('/');
    let bytes = path.as_bytes();
    if !matches!(bytes, [drive, b':', b'/', ..] if drive.is_ascii_alphabetic()) {
        return Err("path_not_absolute_drive");
    }
    if path[3..].split('/').any(|part| part.is_empty() || matches!(part,"."|"..") || part.contains(':')) {
        return Err("path_unsafe_component");
    }
    let relative = path.strip_prefix(root).and_then(|suffix| suffix.strip_prefix('/')).ok_or("path_outside_owned_root")?;
    let segments: Vec<_> = relative.split('/').collect();
    let hex = |hash: &str| hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    let layout = match segments.as_slice() {
        ["debug", "deps", _] => "debug_deps",
        ["debug", "build", "cockpit-verification", hash, "out", _] if hex(hash) => "package_build_out",
        _ => "other_owned_lexical",
    };
    Ok((prefix, layout))
}

#[cfg(windows)]
fn windows_composition_owner_projection(stderr: &[u8], target_dir: Option<&Path>) -> String {
    let err = |reason: &str| format!("reason={reason} observed_harness=unknown render=unknown path=unknown layout=unknown physical=not_checked");
    let Some(target_dir) = target_dir else { return err("target_env"); };
    let Some(stderr) = std::str::from_utf8(stderr).ok() else { return err("encoding"); };
    let (label, render, raw) = match project_composition_running(stderr) {
        Ok(fields) => fields,
        Err(reason) => return err(reason),
    };
    let fields = |reason, path, layout, physical| format!(
        "reason={reason} observed_harness={label} render={render} path={path} layout={layout} physical={physical}"
    );
    let Some(root) = target_dir.to_str() else { return fields("target_env", "unknown", "unknown", "not_checked"); };
    let (drive, layout) = match project_owned_windows_path(&raw, root) {
        Ok(fields) => fields,
        Err(reason) => return fields(reason, "unknown", "unknown", "not_checked"),
    };
    let path = Path::new(&raw);
    let stem = match label { "lib" => "cockpit_verification-", "execution" => "execution-", _ => "composition-" };
    let Some(filename) = path.file_name().and_then(|name| name.to_str()) else {
        return fields("basename", drive, layout, "not_checked");
    };
    if !filename.strip_prefix(stem).and_then(|name| name.strip_suffix(".exe")).is_some_and(|hash| {
        hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }) {
        return fields("basename", drive, layout, "not_checked");
    }
    let (Ok(canonical_file), Ok(canonical_target)) = (path.canonicalize(), target_dir.canonicalize()) else {
        return fields("canonicalize", drive, layout, "not_checked");
    };
    if !canonical_file.starts_with(&canonical_target) {
        return fields("canonical_outside", drive, layout, "outside");
    }
    if !fs::symlink_metadata(path).ok().is_some_and(|metadata| metadata.is_file()) {
        return fields("not_regular", drive, layout, "contained");
    }
    if canonical_file.parent() != target_dir.join("debug/deps").canonicalize().ok().as_deref() {
        return fields("strict_parent", drive, layout, "contained");
    }
    if render == "sgr" {
        return fields("ansi_render", drive, layout, "contained");
    }
    fields("other_owner_predicate", drive, layout, "contained")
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
    if !metadata.is_file() || !(1..=MAX).contains(&metadata.len()) { return None; }
    let mut reader = file.take(MAX + 1);
    let mut hash = sha2::Sha256::new();
    let mut count = 0_u64;
    let mut buffer = [0_u8; 32768];
    loop {
        if Instant::now() >= deadline { return None; }
        let n = reader.read(&mut buffer).ok()?;
        if n == 0 { break; }
        hash.update(&buffer[..n]);
        count += n as u64;
    }
    (count == metadata.len() && count <= MAX).then(|| hash.finalize().into())
}

#[cfg(windows)]
fn composition_diagnostic_observed_file(path: &Path, target_root: &Path, label: &str, deadline: Instant) -> Option<CompositionCompilerArtifact> {
    if Instant::now() >= deadline { return None; }
    let root = target_root.canonicalize().ok()?;
    if !composition_diagnostic_same_spelling(target_root, &root) { return None; }
    project_owned_windows_path(path.to_str()?, root.to_str()?).ok()?;
    let canonical = path.canonicalize().ok()?;
    if !canonical.starts_with(&root) || !composition_diagnostic_same_spelling(path, &canonical)
        || !fs::symlink_metadata(path).ok()?.is_file() { return None; }
    let stem = match label {
        "lib" => "cockpit_verification-",
        "execution" => "execution-",
        "composition" => "composition-",
        _ => return None,
    };
    let hash = canonical.file_name()?.to_str()?.strip_prefix(stem)?.strip_suffix(".exe")?;
    if hash.len() != 16 || !hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) { return None; }
    let digest = composition_diagnostic_hash(&canonical, deadline)?;
    Some(CompositionCompilerArtifact { canonical, digest })
}

#[cfg(any(windows, test))]
fn composition_cargo_artifact_label<'a>(
    r: &'a serde_json::Value, pkgid: &str,
) -> Option<(&'static str, &'static str, &'a str, &'a str, &'a str)> {
    if r["reason"] != "compiler-artifact" || r["package_id"] != pkgid || r["profile"]["test"] != true {
        return None;
    }
    let target = &r["target"];
    let which = if target["kind"] == serde_json::json!(["test"]) && target["crate_types"] == serde_json::json!(["bin"]) {
        match target["name"].as_str()? {
            "composition" => ("composition", "tests/composition.rs"),
            "execution" => ("execution", "tests/execution.rs"),
            _ => return None,
        }
    } else if target["kind"] == serde_json::json!(["lib"]) && target["crate_types"] == serde_json::json!(["lib"])
        && target["name"] == "cockpit_verification" {
        ("lib", "src/lib.rs")
    } else {
        return None;
    };
    Some((which.0, which.1, r["manifest_path"].as_str()?, target["src_path"].as_str()?, r["executable"].as_str()?))
}

#[cfg(windows)]
fn composition_diagnostic_inventory(
    stock: &Command, target_root: &Path, deadline: Instant,
) -> Option<std::collections::BTreeMap<&'static str, CompositionCompilerArtifact>> {
    let started = Instant::now();
    let cutoff = started.checked_add(std::time::Duration::from_secs(600))?.min(
        deadline.checked_sub(std::time::Duration::from_secs(900))?,
    );
    if cutoff <= started { return None; }
    let repo = stock.get_current_dir()?.canonicalize().ok()?;
    let pkg = repo.join("crates/cockpit-verification").canonicalize().ok()?;
    if !pkg.starts_with(&repo) { return None; }
    let cargo = |argv: &[&str]| {
        let mut command = Command::new("cargo");
        command.current_dir(&repo).args(argv);
        for (key, value) in stock.get_envs() {
            if let Some(value) = value { command.env(key, value); }
            else { command.env_remove(key); }
        }
        super::windows_owned_process::output_windows_command_until(
            &mut command, cutoff, NonZeroUsize::new(4 * 1024 * 1024).expect("fixed observation cap"),
        ).ok()
    };
    let out = cargo(&["pkgid", "--locked", "--offline", "-p", "cockpit-verification"])?;
    if !out.status.success() || !out.stderr.is_empty() { return None; }
    let wire = std::str::from_utf8(&out.stdout).ok()?;
    let mut lines = wire.lines();
    let pkgid = lines.next().filter(|value| value.len() <= 1024 && value.starts_with("path+file://") && value.contains('#'))?;
    if lines.next().is_some() { return None; }
    let out = cargo(&["test","--locked","-p","cockpit-verification","--lib","--test","execution","--test","composition","--no-run","--message-format=json"])?;
    if !out.status.success() { return None; }
    let stdout = std::str::from_utf8(&out.stdout).ok()?;
    if !stdout.ends_with('\n') { return None; }
    let manifest = pkg.join("Cargo.toml").canonicalize().ok()?;
    let mut inventory = std::collections::BTreeMap::new();
    let mut ended = false;
    for line in stdout.lines() {
        if ended { return None; }
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        if value["reason"] == "build-finished" {
            if value["success"] != true { return None; }
            ended = true;
            continue;
        }
        if let Some((label, relative, manifest_path, reported_source, exe)) = composition_cargo_artifact_label(&value, pkgid) {
            let expected_source = pkg.join(relative).canonicalize().ok()?;
            if Path::new(manifest_path).canonicalize().ok()? != manifest
                || Path::new(reported_source).canonicalize().ok()? != expected_source { return None; }
            let file = composition_diagnostic_observed_file(Path::new(exe), target_root, label, cutoff)?;
            if inventory.insert(label, file).is_some() { return None; }
        }
    }
    (ended && inventory.len() == 3 && Instant::now() < cutoff).then_some(inventory)
}

#[cfg(windows)]
fn composition_diagnostic_compiler_match(
    stderr: &[u8], root: &Path,
    inventory: &std::collections::BTreeMap<&str, CompositionCompilerArtifact>, deadline: Instant,
) -> Option<usize> {
    let stderr = std::str::from_utf8(stderr).ok()?;
    if !stderr.ends_with('\n') { return None; }
    let mut reprojected = String::new();
    for line in stderr.lines().filter(|line| line.contains("Running") || line.starts_with("error: test failed, to rerun pass ")) {
        reprojected.push_str(&project_command_sgr(line)?.0);
        reprojected.push('\n');
    }
    let (label, launches) = windows_bound_cargo_harness(&reprojected, |path, target| {
        let Some(expected) = inventory.get(target) else { return false; };
        let Some(actual) = composition_diagnostic_observed_file(Path::new(path), root, target, deadline) else { return false; };
        actual.canonical == expected.canonical && actual.digest == expected.digest
    })?;
    (label == "composition").then_some(launches)
}


#[cfg(windows)]
fn composition_diagnostic_source_rebound(stock: &Command, deadline: Instant) -> bool {
    let Some(repo) = stock.get_current_dir() else { return false; };
    let Some(cutoff) = Instant::now().checked_add(std::time::Duration::from_secs(3)).map(|cutoff| cutoff.min(deadline)) else { return false; };
    [
        (&["rev-parse", "--verify", "HEAD"][..], "5bf0030a2928467f2ca907784c864754cb6a0887"),
        (&["rev-parse", "--verify", "HEAD^{tree}"][..], "70f0547c2e26ecf279aef8af4e42e6d2cc26b063"),
        (&["status", "--porcelain=v1", "--untracked-files=no"][..], ""),
    ].into_iter().all(|(args, expected)| {
        let mut command = Command::new("git");
        command.current_dir(repo).args(["--no-replace-objects", "--no-optional-locks"]).args(args)
            .env("GIT_CONFIG_GLOBAL", "NUL").env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1");
        owned_probe(&mut command, cutoff).ok().is_some_and(|out| {
            out.status.success() && out.stderr.is_empty() && std::str::from_utf8(&out.stdout).ok()
                .is_some_and(|text| text.trim_end_matches(['\r','\n']) == expected)
        })
    })
}


#[cfg(any(windows, test))]
fn parse_composition_test_list(bytes: &[u8]) -> Result<Vec<&str>, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "list_encoding")?;
    if !text.ends_with('\n') { return Err("list_shape"); }
    let mut names = Vec::new();
    for row in text.lines() {
        let name = row.strip_suffix(": test").ok_or("list_shape")?;
        if !composition_case_name(name) { return Err("list_name"); }
        if names.last().is_some_and(|prior| *prior >= name) { return Err("list_order"); }
        names.push(name);
        if names.len() > 4096 { return Err("list_count"); }
    }
    if names.is_empty() { return Err("list_count"); }
    Ok(names)
}

#[cfg(any(windows, test))]
fn registered_composition_failure<'a>(
    bytes: &'a [u8], launches: usize, registered: &[&str],
) -> Result<Vec<&'a str>, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "outer_encoding")?;
    if !text.ends_with('\n') || !(1..=3).contains(&launches) { return Err("outer_stream"); }
    let lines = text.lines().filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let parse = |s: &str| s.parse::<usize>().ok().filter(|_| s.bytes().all(|b| b.is_ascii_digit()));
    let footer = |line: &str, kind| {
        let body = line.strip_prefix(kind)?;
        let (passed, tail) = body.split_once(" passed; ")?;
        let (failed, tail) = tail.split_once(" failed; ")?;
        let (ignored, tail) = tail.split_once(" ignored; 0 measured; ")?;
        let (filtered, duration) = tail.split_once(" filtered out; finished in ")?;
        let (seconds, fraction) = duration.strip_suffix('s')?.split_once('.')?;
        parse(filtered)?;
        parse(seconds)?;
        parse(fraction)?;
        Some((parse(passed)?, parse(failed)?, parse(ignored)?))
    };
    let outer_last = lines.last().ok_or("outer_footer")?;
    let (passed, failed, ignored) = footer(outer_last, "test result: FAILED. ").ok_or("outer_footer")?;
    if !(1..=8).contains(&failed) || passed.checked_add(failed).and_then(|p| p.checked_add(ignored)) != Some(registered.len()) {
        return Err("outer_count");
    }
    let summary_at = lines.len().checked_sub(failed+2).ok_or("outer_summary_shape")?;
    if lines[summary_at] != "failures:" { return Err("outer_summary_shape"); }
    let summary = lines[summary_at+1..lines.len()-1].iter().map(|line| {
        let name = line.strip_prefix("    ").filter(|name| composition_case_name(name)).ok_or("outer_summary_shape")?;
        registered.binary_search(&name).map_err(|_| "outer_summary_membership")?;
        Ok(name)
    }).collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    if summary.len() != failed { return Err("outer_summary_shape"); }
    let header = format!("running {} {}", registered.len(), if registered.len() == 1 { "test" } else { "tests" });
    let first = format!("test {} ... ", registered.first().ok_or("list_count")?);
    let mut possible = lines[..summary_at].iter().enumerate().filter_map(|(i, line)| {
        (*line == header && lines.get(i+1).is_some_and(|line| line.starts_with(&first))).then_some(i)
    });
    let at = possible.next().ok_or("outer_header")?;
    if possible.next().is_some() { return Err("outer_header_duplicate"); }
    let prefix = &lines[..at];
    let prior = prefix.iter().filter(|line| {
        footer(line, "test result: ok. ").is_some_and(|(_, fail, _)| fail == 0)
    }).count();
    if prior != launches-1 || prefix.iter().any(|line| line.starts_with("test result: FAILED. "))
        || (launches > 1 && !prefix.last().is_some_and(|line| {
            footer(line, "test result: ok. ").is_some_and(|(_, fail, _)| fail == 0)
        })) || (launches == 1 && !prefix.is_empty()) { return Err("outer_prefix"); }
    let mut cursor = at+1;
    let mut red = Vec::new();
    let mut green = 0;
    let mut skipped = 0;
    for name in registered {
        let line = lines.get(cursor).ok_or("outer_verdict_truncated")?;
        let (observed, verdict) = line.strip_prefix("test ").and_then(|l| l.split_once(" ... ")).ok_or("outer_verdict_shape")?;
        if observed != *name { return Err("outer_verdict_order"); }
        match verdict {
            "ok" => green += 1,
            "FAILED" => red.push(observed),
            "ignored" => skipped += 1,
            _ if verdict.starts_with("ignored, ") => skipped += 1,
            _ => return Err("outer_verdict_value"),
        }
        cursor += 1;
    }
    if cursor >= summary_at || lines.get(cursor) != Some(&"failures:") { return Err("outer_payload_boundary"); }
    if (green,red.len(),skipped) != (passed,failed,ignored) || !red.iter().all(|name| summary.contains(name)) {
        return Err("outer_summary_disagreement");
    }
    Ok(red)
}

#[cfg(windows)]
fn composition_test_list(
    stock: &Command, proven: &CompositionCompilerArtifact, deadline: Instant,
) -> Result<Vec<String>, &'static str> {
    let repo = stock.get_current_dir().ok_or("list_scope")?;
    let now = Instant::now();
    let cutoff = now.checked_add(std::time::Duration::from_secs(5)).ok_or("list_budget")?
        .min(deadline.checked_sub(std::time::Duration::from_secs(900)).ok_or("list_budget")?);
    if cutoff <= now { return Err("list_budget"); }
    if composition_diagnostic_hash(&proven.canonical, cutoff) != Some(proven.digest) {
        return Err("list_identity");
    }
    let mut cmd = Command::new(&proven.canonical);
    cmd.current_dir(repo.join("crates/cockpit-verification")).args(["--list", "--format", "terse"]);
    for (key, value) in stock.get_envs() {
        if let Some(value) = value { cmd.env(key, value); }
        else { cmd.env_remove(key); }
    }
    let out = super::windows_owned_process::output_windows_command_until(
        &mut cmd, cutoff, NonZeroUsize::new(1024*1024).expect("fixed roster cap"),
    ).map_err(|_| "list_capture")?;
    if !out.status.success() || !out.stderr.is_empty() { return Err("list_terminal"); }
    if composition_diagnostic_hash(&proven.canonical, cutoff) != Some(proven.digest) {
        return Err("list_identity");
    }
    parse_composition_test_list(&out.stdout).map(|rows| rows.into_iter().map(str::to_owned).collect())
}

#[cfg(target_os = "windows")]
fn observe_composition_child(command: &mut Command, deadline: Instant) -> std::io::Result<ExitStatus> {
    let target_dir = command.get_envs()
        .find(|(key, _)| *key == "CARGO_TARGET_DIR")
        .and_then(|(_, value)| value.map(std::path::PathBuf::from));
    let begin = Instant::now();
    let artifact_provenance = target_dir.as_deref()
        .and_then(|root| composition_diagnostic_inventory(command, root, deadline));
    let inventory_elapsed = begin.elapsed().as_millis();
    let listed = artifact_provenance.as_ref().and_then(|i| i.get("composition")).ok_or("list_inventory")
        .and_then(|proven| composition_test_list(command, proven, deadline));
    let output = super::windows_owned_process::output_windows_command_until(
        command, deadline, NonZeroUsize::new(4 * 1024 * 1024).expect("fixed observation cap"),
    )?;
    if let Some(code) = output.status.code().filter(|code| *code != 0) {
        let (cargo, libtest, trailer, transcript) = classify_composition_start(&output.stdout, &output.stderr);
        println!(
            "windows_composition_stage cargo={cargo} libtest={libtest} trailer={trailer} transcript={transcript}"
        );
        if code == 101 {
            let rebound = artifact_provenance.is_some() && composition_diagnostic_source_rebound(command, deadline);
            let bound = target_dir.as_deref().zip(artifact_provenance.as_ref())
                .filter(|_| rebound)
                .and_then(|(root, inventory)| composition_diagnostic_compiler_match(&output.stderr, root, inventory, deadline))
                .map(|launches| ("composition", launches));
            let state = if bound.is_some() { "identity_matched" }
                else if artifact_provenance.is_some() && !rebound { "source_rebind_failed" }
                else if artifact_provenance.is_some() { "identity_not_matched" }
                else { "inventory_unavailable" };
            println!("windows_composition_compiler_artifact state={state} inventory_elapsed_ms={inventory_elapsed}");
            if bound.is_none() {
                println!("windows_composition_owner_refusal {}",
                    windows_composition_owner_projection(&output.stderr, target_dir.as_deref()));
            }
            let mut named = false;
            if let Some((harness, launches)) = bound {
                let count = listed.as_ref().map_or(0, Vec::len);
                let names = listed.and_then(|rows| {
                    let refs = rows.iter().map(String::as_str).collect::<Vec<_>>();
                    registered_composition_failure(&output.stdout, launches, &refs)
                });
                let reason = names.as_ref().map_or_else(|reason| *reason, |_| "closed");
                let roster = if names.is_ok() { "registered_closed" } else { "withheld" };
                println!("windows_composition_roster state={reason} listed={count}");
                println!("windows_composition_harness harness={harness} launches={launches} roster={roster}");
                if let Ok(names) = names {
                    named = true;
                    println!("windows_composition_stock_failure harness={harness} count={} cases={}", names.len(), names.join(","));
                }
            }
            if !named {
                println!("windows_composition_stock_failure harness=withheld count=0 cases=none");
            }
        }
    }
    Ok(output.status)
}


#[cfg(test)]
#[test]
fn composition_diagnostic_names_only_one_complete_bound_roster() {
    let out = b"running 2 tests\ntest known::pass ... ok\ntest known::failure ... FAILED\n\nfailures:\nnever_forward_my_diagnostic\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.25s\n";
    let error = b"error: test failed, to rerun pass `-p cockpit-verification --test composition`\n";
    assert_eq!(composition_diagnostic(out, error), Some(("composition", vec!["known::failure"])));
    assert!(composition_diagnostic(&out[..out.len()-1], error).is_none());
    assert!(composition_diagnostic(out, b"error: test failed, to rerun pass `--test other`\n").is_none());
    let duplicate = String::from_utf8_lossy(out).replace("known::pass", "known::failure");
    assert!(composition_diagnostic(duplicate.as_bytes(), error).is_none());
    let incomplete = String::from_utf8_lossy(out).replace("1 failed;", "2 failed;");
    assert!(composition_diagnostic(incomplete.as_bytes(), error).is_none());
    let repeated = [error.as_slice(), error.as_slice()].concat();
    assert!(composition_diagnostic(out, &repeated).is_none());
}

#[cfg(test)]
#[test]
fn composition_stage_preserves_independent_start_compiler_and_wire_facts() {
    assert_eq!(
        classify_composition_start(b"", b"error: could not compile `example`\n"),
        ("compiler_error_family", "not_observed", "absent", "stdout_empty")
    );
    assert_eq!(
        classify_composition_start(
            b"running 1 test\ntest sample ... ",
            b"error: test failed, to rerun pass `--test composition`\n  process didn't exit successfully: `hidden` (exit code: 9)\n"
        ),
        ("test_process_nonzero_marker", "running_without_footer", "recognized", "open_or_empty_stderr")
    );
    assert_eq!(
        classify_composition_start(
            b"running 1 test\ntest sample ... FAILED\ntest result: FAILED. unknown grammar\n",
            b"error: test failed, to rerun pass `--test unexpected`\n"
        ),
        ("unclassified", "footer_seen", "unrecognized", "closed")
    );
    assert_eq!(
        classify_composition_start(b"", b"error: could not execute process `hidden` (never executed)\n"),
        ("executable_never_started_marker", "not_observed", "absent", "stdout_empty")
    );
    assert_eq!(classify_composition_start(b"\xff", b""), ("unknown", "unknown", "unknown", "invalid_utf8"));
}

#[cfg(test)]
#[test]
fn composition_compiler_artifact_requires_exact_target_and_test_profile() {
    let root = serde_json::json!({
        "reason":"compiler-artifact","package_id":"exact-id","profile":{"test":true},
        "target":{"name":"composition","kind":["test"],"crate_types":["bin"],"src_path":"known/tests/composition.rs"},
        "manifest_path":"known/Cargo.toml","executable":"known/owned/composition-0123456789abcdef.exe"
    });
    let fields = composition_cargo_artifact_label(&root,"exact-id").unwrap();
    assert_eq!((fields.0,fields.1),("composition","tests/composition.rs"));
    assert!(composition_cargo_artifact_label(&root,"foreign-id").is_none());
    for (key, wrong) in [
        ("name",serde_json::json!("other")),
        ("kind",serde_json::json!(["bin"])),
        ("crate_types",serde_json::json!(["lib"])),
    ] {
        let mut bad = root.clone();
        bad["target"][key] = wrong;
        assert!(composition_cargo_artifact_label(&bad,"exact-id").is_none());
    }
    let mut bad = root.clone();
    bad["profile"]["test"] = serde_json::json!(false);
    assert!(composition_cargo_artifact_label(&bad,"exact-id").is_none());
    let mut bad = root.clone();
    bad["executable"] = serde_json::Value::Null;
    assert!(composition_cargo_artifact_label(&bad,"exact-id").is_none());
}

#[cfg(test)]
#[test]
fn composition_compiler_witness_still_requires_owner_artifact_and_outer_roster() {
    let root = r"D:\owned\cargo-target";
    let path = r"D:\owned\cargo-target\debug\build\cockpit-verification\0123456789abcdef\out\composition-fedcba9876543210.exe";
    let notice = format!("Running tests\\composition.rs ({path})");
    let red = "error: test failed, to rerun pass `-p cockpit-verification --test composition`";
    let colored = format!("\x1b[1m{notice}\x1b[0m\n{red}\n");
    let (target, render, detected) = project_composition_running(&colored).unwrap();
    assert_eq!((target,render,detected.as_str()),("composition","sgr",path));
    assert_eq!(project_owned_windows_path(path,root),Ok(("drive","package_build_out")));
    let transcript = format!("{}\n{red}\n", project_command_sgr(&format!("\x1b[1m{notice}\x1b[0m")).unwrap().0);
    assert!(windows_bound_cargo_harness(&transcript,|_,_|false).is_none());
    assert_eq!(windows_bound_cargo_harness(&transcript,|reported,label| reported == path && label == "composition"),Some(("composition",1)));
    let outer = "running 1 test\ntest outer ... FAILED\nfailures:\nrunning 1 test\ntest inner ... FAILED\nfailures:\n    inner\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s\nfailures:\n    outer\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s\n";
    assert_eq!(windows_outer_roster_with_private_failure_payload(outer,1),Some(vec!["outer"]));
    let bad=outer.replace("    outer","    inner");
    assert!(windows_outer_roster_with_private_failure_payload(&bad,1).is_none());
}


#[cfg(test)]
#[test]
fn listed_composition_names_require_owned_order_counts_and_summary() {
    let out = b"running 1 test\r\nignored nested prose\r\ntest old ... ok\r\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\r\n\r\nrunning 2 tests\r\ntest an::exact ... FAILED\r\ntest another ... ok\r\n\r\nfailures:\r\nopaque nested payload\r\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\r\nfailures:\r\n    an::exact\r\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\r\n";
    let names = parse_composition_test_list(b"an::exact: test\r\nanother: test\r\n").unwrap();
    assert_eq!(registered_composition_failure(out, 2, &names), Ok(vec!["an::exact"]));
    assert_eq!(registered_composition_failure(out, 1, &names), Err("outer_prefix"));
    assert_eq!(parse_composition_test_list(b"another: test\nanother: test\n"), Err("list_order"));
    assert_eq!(parse_composition_test_list(b"another: benchmark\n"), Err("list_shape"));
    let change = |x,y| std::str::from_utf8(out).unwrap().replace(x,y);
    assert_eq!(registered_composition_failure(change("    an::exact", "    another").as_bytes(),2,&names),Err("outer_summary_disagreement"));
    assert_eq!(registered_composition_failure(change("    an::exact", "    foreign").as_bytes(),2,&names),Err("outer_summary_membership"));
    assert_eq!(registered_composition_failure(change("opaque nested payload", "running 2 tests\r\ntest an::exact ... FAILED\r\narbitrary payload").as_bytes(),2,&names),Err("outer_header_duplicate"));
    assert_eq!(registered_composition_failure(change("test another ... ok", "test foreign ... ok").as_bytes(),2,&names),Err("outer_verdict_order"));
    assert_eq!(registered_composition_failure(change("0.02s", "private unknown").as_bytes(),2,&names),Err("outer_footer"));
}
