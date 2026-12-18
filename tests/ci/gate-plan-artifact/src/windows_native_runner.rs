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
            #[cfg(windows)]
            if let Some(cutoff) = deadline {
                ensure!(index == 3 && role == WindowsRole::Boundaries
                    && check.arguments == "test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1"
                    && !check.isolate_git, "unexpected composition diagnostic owner");
                observe_isolated_composition_cases(&command, cutoff).inspect_err(|_| {
                    record_owner_failure(marker, Failure::Check(index, Reason::Rejected));
                })?;
                continue;
            }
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
    ensure!(head == "e225a1b68abf941cffff85af2532d688d4fa91f5", "Windows isolated composition requires exact candidate");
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
        "windows_native_test_only class=local_composition_single_observation candidate={head} tree={tree} roles=1 checks=1 formal_receipt=false"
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
    !name.is_empty() && name.len() <= 144 && name.split("::").all(|label| {
        label.as_bytes().first().is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
            && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

#[cfg(windows)]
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

#[cfg(windows)]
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
) -> Option<CompositionCompilerArtifact> {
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
    let out = cargo(&["test","--locked","-p","cockpit-verification","--test","composition","--no-run","--message-format=json"])?;
    if !out.status.success() { return None; }
    let stdout = std::str::from_utf8(&out.stdout).ok()?;
    if !stdout.ends_with('\n') { return None; }
    let manifest = pkg.join("Cargo.toml").canonicalize().ok()?;
    let mut inventory = None;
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
            if label != "composition" || inventory.replace(file).is_some() { return None; }
        }
    }
    (ended && Instant::now() < cutoff).then_some(inventory)?
}

#[cfg(windows)]
fn composition_diagnostic_source_rebound(stock: &Command, deadline: Instant) -> bool {
    let Some(repo) = stock.get_current_dir() else { return false; };
    let Some(cutoff) = Instant::now().checked_add(std::time::Duration::from_secs(3)).map(|cutoff| cutoff.min(deadline)) else { return false; };
    [
        (&["rev-parse", "--verify", "HEAD"][..], "e225a1b68abf941cffff85af2532d688d4fa91f5"),
        (&["rev-parse", "--verify", "HEAD^{tree}"][..], "11c07f0eeeea51e08149a4e12299d5653def2170"),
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


#[cfg(windows)]
fn parse_composition_test_list(bytes: &[u8]) -> Result<Vec<&str>, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "list_encoding")?;
    if !text.ends_with('\n') { return Err("list_shape"); }
    let mut names = Vec::new();
    for row in text.lines() {
        let name = row.strip_suffix(": test").ok_or("list_shape")?;
        if !composition_case_name(name) { return Err("list_name"); }
        if names.last().is_some_and(|prior| *prior >= name) { return Err("list_order"); }
        names.push(name);
        if names.len() > 64 { return Err("list_count"); }
    }
    if names.is_empty() { return Err("list_count"); }
    Ok(names)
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


#[cfg(any(windows, test))]
fn single_composition_terminal(bytes: &[u8], name: &str, code: Option<i32>) -> (&'static str, &'static str) {
    if !composition_case_name(name) { return ("unknown","selection"); }
    let Some(text) = std::str::from_utf8(bytes).ok().filter(|text| text.ends_with('\n')) else { return ("unknown","capture"); };
    let mut lines = text.lines().filter(|line| !line.is_empty());
    if lines.next() != Some("running 1 test") { return ("unknown","selection"); }
    let Some(start) = lines.next().and_then(|line| line.strip_prefix("test ")) else { return ("unknown","selection"); };
    let Some(verdict) = start.strip_prefix(name).and_then(|value| value.strip_prefix(" ... ")) else { return ("unknown","selection"); };
    if code == Some(101) { return ("failed","selected"); }
    if code != Some(0) { return ("unknown","terminal"); }
    let Some(last) = lines.last() else { return ("unknown","terminal"); };
    let footer = |prefix| last.strip_prefix(prefix).and_then(|tail| tail.split_once(" filtered out; finished in ")).is_some_and(|(filtered, time)| {
        filtered.parse::<usize>().is_ok() && time.strip_suffix('s').and_then(|time| time.split_once('.'))
            .is_some_and(|(seconds, fraction)| [seconds,fraction].into_iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())))
    });
    if verdict == "ok" && footer("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; ") { return ("passed","selected"); }
    if (verdict == "ignored" || verdict.starts_with("ignored, "))
        && footer("test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; ")
    { return ("ignored","selected"); }
    ("unknown","terminal")
}

#[cfg(windows)]
fn composition_boundary<'a>(bytes: &'a [u8], name: &str) -> Option<&'a str> {
    use std::str;
    let prefix = "windows_composition_boundary_v1 ";
    let text = str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let mut records = text.lines().filter(|line| line.starts_with(prefix));
    let line = records.next()?;
    if line.len() > 320 || records.next().is_some() { return None; }
    let [case, phase, worktree, spawned, records, node_spawned, exit, evidence, cleanup] =
        line.strip_prefix(prefix)?.split(' ').collect::<Vec<_>>().as_slice().try_into().ok()?;
    fn boolean(raw: &str, key: &str) -> bool {
        matches!(raw.strip_prefix(key), Some("true" | "false"))
    }
    fn count(raw: &str, key: &str) -> bool {
        raw.strip_prefix(key).and_then(|raw| raw.parse::<u8>().ok().filter(|v| *v <= 99 && v.to_string() == raw)).is_some()
    }
    let exit = exit.strip_prefix("exit=")?;
    (case.strip_prefix("case=")? == name
        && matches!(phase.strip_prefix("phase=")?, "attempt_unavailable" | "precondition" | "worktree_add" | "merge" | "executable_binding" | "other")
        && boolean(worktree, "worktree=") && boolean(node_spawned, "node_spawned=") && boolean(evidence, "evidence=")
        && count(spawned, "spawned=") && count(records, "records=")
        && (exit == "unknown" || exit.parse::<i32>().is_ok_and(|value| value.to_string() == exit))
        && matches!(cleanup.strip_prefix("cleanup=")?, "cleaned" | "deferred" | "retained" | "failed" | "unknown")
    ).then_some(line)
}

#[cfg(windows)]
fn composition_operand(bytes: &[u8]) -> Option<&str> {
    let prefix = "windows_composition_operand_v1 ";
    let mut lines = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?
        .lines().filter(|line| line.starts_with(prefix));
    let line = lines.next()?;
    if line.len() > 160 || lines.next().is_some() { return None; }
    let [path, family, raw, portable] = line.strip_prefix(prefix)?
        .split(' ').collect::<Vec<_>>().as_slice().try_into().ok()?;
    let status = |value: &str, key| value.strip_prefix(key).is_some_and(|text|
        text == "unknown" || text.parse::<i32>().is_ok_and(|code| code.to_string() == text));
    let path = path.strip_prefix("prefix=")?;
    (matches!(path, "verbatim_drive" | "drive" | "unc" | "other")
        && matches!(family.strip_prefix("family=")?, "normalization" | "invalid_argument" | "path_length" | "repository_identity" | "path_create_or_open" | "unknown")
        && status(raw, "raw=") && status(portable, "portable=")
        && (path == "verbatim_drive" || (raw == "raw=unknown" && portable == "portable=unknown"))
    ).then_some(line)
}

#[cfg(windows)]
fn observe_isolated_composition_cases(stock: &Command, deadline: Instant) -> Result<()> {
    let target = stock.get_envs().find(|(key, _)| *key == "CARGO_TARGET_DIR")
        .and_then(|(_, value)| value.map(std::path::PathBuf::from)).context("composition target root")?;
    let Some(artifact) = composition_diagnostic_inventory(stock,&target,deadline) else {
        println!("windows_single_composition_setup state=inventory_unavailable");
        anyhow::bail!("bounded composition artifact inventory unavailable");
    };
    let roster = match composition_test_list(stock,&artifact,deadline) {
        Ok(rows) => rows,
        Err(reason) => {
            println!("windows_single_composition_setup state={reason}");
            anyhow::bail!("bounded composition roster unavailable");
        }
    };
    let Some(cutoff) = Instant::now().checked_add(std::time::Duration::from_secs(900)).map(|t| t.min(deadline)) else {
        anyhow::bail!("composition scope deadline not representable");
    };
    let repo = stock.get_current_dir().context("composition source root")?;
    let selected = [
        "attempt_record_filename_is_portable_and_preserves_logical_identity",
        "failed_precondition_spawns_zero_expensive_processes_and_persists_attempt",
    ];
    ensure!(selected.iter().all(|name| roster.iter().any(|case| case == name)), "exact pair absent from runtime roster");
    let mut rows = Vec::new();
    let mut count = [0;5];
    for name in selected {
        let (status, reason, code, boundary, operand) = if Instant::now() >= cutoff {
            ("not_run","deadline",None,None,None)
        } else {
            let mut case = Command::new(&artifact.canonical);
            case.current_dir(repo.join("crates/cockpit-verification"))
                .args(["--exact",name,"--test-threads=1","--nocapture"]);
            for (key, value) in stock.get_envs() {
                if let Some(value) = value { case.env(key, value); }
                else { case.env_remove(key); }
            }
            match super::windows_owned_process::output_windows_command_until(
                &mut case, cutoff, NonZeroUsize::new(4*1024*1024).expect("fixed per-case capture cap"),
            ) {
                Ok(observed) => {
                    let code = observed.status.code();
                    let (status,reason) = single_composition_terminal(&observed.stdout,name,code);
                    let boundary = (reason == "selected")
                        .then(|| composition_boundary(&observed.stderr, name))
                        .flatten().map(str::to_owned);
                    let operand = (status == "failed" && reason == "selected" &&
                        name == "attempt_record_filename_is_portable_and_preserves_logical_identity")
                        .then(|| composition_operand(&observed.stderr)).flatten().map(str::to_owned);
                    (status,reason,code,boundary,operand)
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => ("unknown","deadline",None,None,None),
                Err(_) => ("unknown","capture",None,None,None),
            }
        };
        count[match status { "passed" => 0, "failed" => 1, "ignored" => 2, "unknown" => 3, _ => 4 }] += 1;
        rows.push((name,status,reason,code,boundary,operand));
    }
    if !composition_diagnostic_source_rebound(stock,deadline)
        || composition_diagnostic_observed_file(&artifact.canonical, &target, "composition", deadline)
            .is_none_or(|file| file.canonical != artifact.canonical || file.digest != artifact.digest)
    {
        println!("windows_single_composition_setup state=source_or_artifact_changed");
        anyhow::bail!("composition source or artifact changed");
    }
    for (name,status,reason,code,boundary,operand) in rows {
        let code = code.map_or_else(|| "unknown".to_owned(), |c| c.to_string());
        println!("windows_single_composition_case name={name} state={status} evidence={reason} exit={code}");
        if let Some(boundary) = boundary { println!("{boundary}"); }
        if let Some(operand) = operand { println!("{operand}"); }
    }
    let [passed,failed,ignored,unknown,not_run] = count;
    let listed = selected.len();
    let result = if failed > 0 { "reproduced" }
        else if unknown > 0 || not_run > 0 || passed == 0 { "incomplete" }
        else { "not_reproduced" };
    println!("windows_single_composition_summary state={result} listed={listed} passed={passed} failed={failed} ignored={ignored} unknown={unknown} not_run={not_run}");
    ensure!(result == "not_reproduced", "isolated composition cases not all settled");
    Ok(())
}

#[cfg(test)]
#[test]
fn single_case_state_requires_exact_selection_and_independent_exit() {
    assert_eq!(single_composition_terminal(b"running 1 test\r\ntest stable::one ... FAILED\r\n", "stable::one",Some(101)),("failed","selected"));
    assert_eq!(single_composition_terminal(b"running 0 tests\ntest stable::one ... FAILED\n", "stable::one",Some(101)),("unknown","selection"));
    assert_eq!(single_composition_terminal(b"running 1 test\ntest wrong ... FAILED\n", "stable::one",Some(101)),("unknown","selection"));
    assert_eq!(single_composition_terminal(b"running 1 test\ntest stable::one ... FAILED\n", "stable::one",Some(1)),("unknown","terminal"));
    assert_eq!(single_composition_terminal(b"running 1 test\ntest stable::one ... FAILED", "stable::one",Some(101)),("unknown","capture"));
    let pass = b"running 1 test\ntest stable::one ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 27 filtered out; finished in 0.01s\n";
    assert_eq!(single_composition_terminal(pass,"stable::one",Some(0)),("passed","selected"));
    let skipped = b"running 1 test\ntest stable::one ... ignored, fixture\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 27 filtered out; finished in 0.01s\n";
    assert_eq!(single_composition_terminal(skipped,"stable::one",Some(0)),("ignored","selected"));
}
