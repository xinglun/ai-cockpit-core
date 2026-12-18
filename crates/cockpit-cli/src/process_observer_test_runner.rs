use anyhow::{Context, Result, bail};
use cockpit_verification::gate_plan::{
    DOCUMENTATION_ACCEPTANCE_COMMAND, QUALITY_ROUTE_REGRESSION_PHASE, REPOSITORY_PRECHECK_COMMAND,
};
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    let mut arguments = arguments.into_iter();
    let Some(test_executable) = arguments.next() else {
        eprintln!("Cargo test runner received no test executable");
        return 2;
    };
    let executable_name = Path::new(&test_executable)
        .file_name()
        .unwrap_or(test_executable.as_os_str())
        .to_string_lossy();
    let arguments: Vec<_> = arguments.collect();
    if launches_nested_cargo_tests(&executable_name, &arguments) {
        return run_observed_child(
            Command::new(&test_executable).args(arguments),
            &test_executable,
        );
    }
    let exclusive = requires_exclusive_process_observer(&executable_name);
    let mut test_arguments = Vec::new();
    if exclusive {
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            if argument == "--test-threads" {
                let _ = arguments.next();
            } else if !argument
                .to_str()
                .is_some_and(|value| value.starts_with("--test-threads="))
            {
                test_arguments.push(argument);
            }
        }
        test_arguments.insert(0, OsString::from("--test-threads=1"));
        eprintln!("serializing process-observer test target: {executable_name}");
    } else {
        test_arguments.extend(arguments);
    }
    let lock_path = match process_observer_lock_path() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("resolve process observer lock path: {error:#}");
            return 2;
        }
    };
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = match options.open(&lock_path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!(
                "open process observer lock {}: {error}",
                lock_path.display()
            );
            return if cfg!(target_os = "linux") { 66 } else { 2 };
        }
    };
    let timed_observer = cfg!(target_os = "linux")
        && executable_name
            .strip_prefix("collaboration_scenario_matrix-")
            .is_some_and(|suffix| {
                suffix.len() == 16 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
    let lock_started = timed_observer.then(|| {
        eprintln!("COCKPIT_OBSERVER_LOCK:begin");
        std::time::Instant::now()
    });
    let lock_result = if exclusive {
        lock.lock()
    } else {
        lock.lock_shared()
    };
    if let Some(started) = lock_started {
        let outcome = if lock_result.is_ok() {
            "acquired"
        } else {
            "failed"
        };
        eprintln!(
            "COCKPIT_OBSERVER_LOCK:{outcome}:{}",
            started.elapsed().as_millis()
        );
    }
    if let Err(error) = lock_result {
        eprintln!(
            "lock process observer file {}: {error}",
            lock_path.display()
        );
        return 2;
    }
    let mut command = Command::new(&test_executable);
    command.args(test_arguments);
    if exclusive {
        command.env("RUST_TEST_THREADS", "1");
    }
    #[cfg(unix)]
    if let Err(error) = make_observer_lock_inheritable(&lock) {
        eprintln!(
            "inherit process observer lock {}: {error}",
            lock_path.display()
        );
        return 2;
    }
    run_observed_child(&mut command, &test_executable)
}

pub(crate) fn requires_exclusive_process_observer(target_or_executable: &str) -> bool {
    [
        "collaboration_admission",
        "collaboration_scenario_matrix",
        "cockpit_verification",
        "composition",
    ]
    .iter()
    .any(|target| {
        target_or_executable
            .strip_prefix(target)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('-'))
    })
}

fn launches_nested_cargo_tests(executable_name: &str, arguments: &[OsString]) -> bool {
    let name = executable_name
        .strip_suffix(".exe")
        .unwrap_or(executable_name);
    if name
        .strip_prefix("repository_prechecks_regression-")
        .is_some_and(|hash| hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return true;
    }
    let registered = match name {
        "cockpit-repository-prechecks" => Some(REPOSITORY_PRECHECK_COMMAND.as_slice()),
        "ai-cockpit" => Some(DOCUMENTATION_ACCEPTANCE_COMMAND.as_slice()),
        _ => None,
    };
    if registered.is_some_and(|command| {
        command
            .iter()
            .position(|token| *token == "--")
            .is_some_and(|boundary| {
                command[boundary + 1..]
                    .iter()
                    .map(|token| OsStr::new(*token))
                    .eq(arguments.iter().map(OsString::as_os_str))
            })
    }) {
        return true;
    }
    match (name, arguments) {
        ("ai-cockpit", [command, option, repository]) => {
            command == "__source-repository-prechecks"
                && option == "--repo"
                && !repository.is_empty()
        }
        ("cockpit-repository-prechecks", []) => true,
        ("cockpit-repository-prechecks", [option, repository]) => {
            option == "--repo" && !repository.is_empty()
        }
        ("ai-cockpit", [command, option, repository, phase])
            if command == "__workflow-source-facts"
                && option == "--repo"
                && !repository.is_empty() =>
        {
            matches!(
                phase.to_str(),
                Some(
                    QUALITY_ROUTE_REGRESSION_PHASE
                        | "full-convergence"
                        | "full-shared-convergence"
                        | "convergence"
                        | "local-convergence"
                        | "development-check"
                        | "development-dispatcher"
                )
            )
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BinObserverBoundary {
    Missing,
    Withheld,
    ReturnUnobserved,
    ReturnedSuccess,
    ReturnedNonzero,
    ReturnedWithoutCode,
    StatusIoUnknown,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) const BIN_OBSERVER_INVOCATION_ENV: &str =
    "AI_COCKPIT_BIN_OBSERVER_DIAGNOSTIC_INVOCATION";
#[cfg(any(target_os = "linux", test))]
const BIN_OBSERVER_PREFIX: &str = "COCKPIT_BIN_OBSERVER_V1:";

#[cfg(any(target_os = "linux", test))]
fn valid_bin_invocation(invocation: &str) -> bool {
    invocation.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

#[cfg(any(target_os = "linux", test))]
fn bin_observer_scope(command: &mut Command, test_executable: &OsStr) -> Option<String> {
    let from_owner = std::env::var_os(BIN_OBSERVER_INVOCATION_ENV)?;
    command.env_remove(BIN_OBSERVER_INVOCATION_ENV);
    let invocation = from_owner.into_string().ok()?;
    let hash = Path::new(test_executable)
        .file_name()?
        .to_str()?
        .strip_prefix("ai_cockpit-")?;
    (hash.len() == 16
        && hash.bytes().all(|x| x.is_ascii_hexdigit())
        && valid_bin_invocation(&invocation))
    .then_some(invocation)
}

#[cfg(any(target_os = "linux", test))]
fn observer_frame(invocation: &str, event: &str) {
    use std::io::Write;
    let _ = writeln!(
        std::io::stderr().lock(),
        "{BIN_OBSERVER_PREFIX}{invocation}:{event}"
    );
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn bin_observer_boundary(
    stdout: &str,
    stderr: &str,
    invocation: &str,
) -> BinObserverBoundary {
    use BinObserverBoundary::*;
    if !valid_bin_invocation(invocation)
        || stdout
            .lines()
            .any(|row| row.starts_with(BIN_OBSERVER_PREFIX))
    {
        return Withheld;
    }
    let mut lines = stderr
        .split_inclusive('\n')
        .filter_map(|row| row.strip_prefix(BIN_OBSERVER_PREFIX));
    let Some(start) = lines.next() else {
        return Missing;
    };
    if bin_observer_event(start, invocation) != Some("enter") {
        return Withheld;
    }
    match (lines.next(), lines.next()) {
        (None, None) => ReturnUnobserved,
        (Some(row), None) => match bin_observer_event(row, invocation) {
            Some("success") => ReturnedSuccess,
            Some("nonzero") => ReturnedNonzero,
            Some("without_code") => ReturnedWithoutCode,
            Some("status_io") => StatusIoUnknown,
            _ => Withheld,
        },
        _ => Withheld,
    }
}

#[cfg(any(target_os = "linux", test))]
fn bin_observer_event<'a>(row: &'a str, invocation: &str) -> Option<&'a str> {
    row.strip_prefix(invocation)?
        .strip_prefix(':')?
        .strip_suffix('\n')
}

fn run_observed_child(command: &mut Command, test_executable: &std::ffi::OsStr) -> i32 {
    #[cfg(any(target_os = "linux", test))]
    let invocation = bin_observer_scope(command, test_executable);
    #[cfg(any(target_os = "linux", test))]
    if let Some(invocation) = &invocation {
        observer_frame(invocation, "enter");
    }
    let observed = command.status();
    #[cfg(any(target_os = "linux", test))]
    if let Some(invocation) = &invocation {
        let event = match &observed {
            Ok(status) if status.success() => "success",
            Ok(status) if status.code().is_some() => "nonzero",
            Ok(_) => "without_code",
            Err(_) => "status_io",
        };
        observer_frame(invocation, event);
    }
    match observed {
        Ok(status) => process_exit_code(status),
        Err(error) => {
            let error = match error.kind() {
                std::io::ErrorKind::NotFound => "No such file or directory".to_string(),
                std::io::ErrorKind::PermissionDenied => "Permission denied".to_string(),
                _ => error.to_string(),
            };
            eprintln!(
                "flock: failed to execute {}: {error}",
                Path::new(test_executable).display()
            );
            69
        }
    }
}

#[cfg(unix)]
fn make_observer_lock_inheritable(lock: &std::fs::File) -> rustix::io::Result<()> {
    use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};

    let mut flags = fcntl_getfd(lock)?;
    flags.remove(FdFlags::CLOEXEC);
    fcntl_setfd(lock, flags)
}

fn process_observer_lock_path() -> Result<PathBuf> {
    if let Some(path) =
        std::env::var_os("AI_COCKPIT_PROCESS_OBSERVER_LOCK").filter(|path| !path.is_empty())
    {
        return Ok(PathBuf::from(path));
    }
    let temporary_directory = std::env::var_os("TMPDIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_temp_directory);
    let user_id = if let Some(user_id) = std::env::var_os("UID").filter(|value| !value.is_empty()) {
        user_id
    } else {
        #[cfg(unix)]
        {
            let output = Command::new("id")
                .arg("-u")
                .output()
                .context("query process observer user id")?;
            if !output.status.success() {
                bail!(
                    "user id query exited with {}",
                    process_exit_code(output.status)
                )
            }
            let value =
                String::from_utf8(output.stdout).context("decode process observer user id")?;
            OsString::from(value.trim())
        }
        #[cfg(not(unix))]
        {
            std::env::var_os("USERNAME")
                .or_else(|| std::env::var_os("USER"))
                .context("resolve process observer user name")?
        }
    };
    if user_id.is_empty() {
        bail!("process observer user id is empty")
    }
    Ok(temporary_directory.join(format!(
        "ai-cockpit-process-observer-{}.lock",
        user_id.to_string_lossy()
    )))
}

fn default_temp_directory() -> PathBuf {
    #[cfg(unix)]
    {
        PathBuf::from("/tmp")
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir()
    }
}

fn process_exit_code(status: std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        128 + status.signal().unwrap_or(0)
    }
    #[cfg(not(unix))]
    {
        1
    }
}
