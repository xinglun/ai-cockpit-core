#[cfg(target_os = "windows")]
pub(super) mod windows_progress;

use super::LocalNativeRequest;
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use std::{
    env,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const MAC_TOOLS: &[&str] = &[
    "ci-workflow-tools",
    "cockpit-ci-build-warning-runner",
    "cockpit-macos-cargo-child-observer",
    "cockpit-macos-cargo-observation-plan",
    "cockpit-macos-rustdoc-population",
];
const WINDOWS_TOOLS: &[&str] = &[
    "cockpit-windows-suite-aggregate.exe",
    "cockpit-ci-build-warning-runner.exe",
];

pub(super) fn execute(
    request: &LocalNativeRequest,
    lane: NativeReleaseTestLane,
    scratch: &Path,
    owner: Option<Instant>,
) -> Result<serde_json::Value> {
    let mac = lane.os() == "macos";
    let names = match lane.os() {
        "macos" => MAC_TOOLS,
        "windows" => WINDOWS_TOOLS,
        _ => anyhow::bail!("this lane uses the registered Linux workspace Gate owner"),
    };
    let directory = request
        .suite_tool_dir
        .as_ref()
        .context("approved platform tool directory missing")?;
    ensure!(
        directory.is_absolute()
            && directory.canonicalize()? == *directory
            && !directory.starts_with(&request.repo)
            && !directory.starts_with(scratch),
        "platform suite needs the fixed independently staged controller tools"
    );
    let pins = request
        .suite_tool_digests
        .as_deref()
        .context("approved platform tool digests missing")?
        .split(',')
        .collect::<Vec<_>>();
    ensure!(pins.len() == names.len(), "wrong fixed platform tool tuple");
    let files = names
        .iter()
        .map(|name| directory.join(name))
        .collect::<Vec<_>>();
    let verify = || -> Result<()> {
        for (file, expected) in files.iter().zip(&pins) {
            ensure!(
                file.canonicalize()? == *file
                    && std::fs::symlink_metadata(file)?.is_file()
                    && cockpit_release::manifest::sha256_file(file)? == *expected,
                "fixed platform suite tool differs from the approved digest"
            );
        }
        Ok(())
    };
    verify()?;
    let seconds = request
        .suite_budget_seconds
        .context("reviewed platform suite deadline missing")?;
    let mut command = Command::new(&files[0]);
    let path = native_path(request)?;
    let home = scratch.join("home");
    std::fs::create_dir(&home)?;
    command
        .env_clear()
        .current_dir(&request.repo)
        .env("PATH", path)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TMPDIR", scratch)
        .env("TMP", scratch)
        .env("TEMP", scratch)
        .env("CARGO_HOME", &request.cargo_home)
        .env("CARGO_NET_OFFLINE", "true")
        .env(
            "RUSTC",
            crate::native_gate_execution::registered_test_environment::sibling_compiler(
                &request.cargo,
            ),
        );
    if mac {
        ensure!(
            (1..=7200).contains(&seconds),
            "unreviewed Mac suite job timeout"
        );
        command
            .args([
                "mac-observe-native-test-only",
                &request.head,
                &request.tree,
                lane.target(),
            ])
            .env("GITHUB_WORKSPACE", &request.repo)
            .env("RUNNER_TEMP", scratch)
            .env("CI_MAC_CARGO", &request.cargo)
            .env("CI_MAC_WARNING_RUNNER", &files[1])
            .env("CI_MAC_CHILD_OBSERVER", &files[2])
            .env("CI_MAC_PLAN", &files[3])
            .env("CI_MAC_POPULATION", &files[4]);
        for key in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
            command.env(
                key,
                env::var_os(key).context("Mac phase requires an existing owned job scope")?,
            );
        }
    } else {
        let workflow = request
            .windows_workflow
            .as_ref()
            .context("reviewed Windows CI workflow binding missing")?;
        let expected = request
            .windows_workflow_digest
            .as_deref()
            .context("reviewed Windows workflow digest missing")?;
        ensure!(
            !workflow.starts_with(&request.repo),
            "Windows budget must come from the reviewed controller workflow"
        );
        let workflow_bytes = cockpit_cli::release_cargo_configuration::read_diagnostic_regular(
            workflow.parent().context("Windows workflow root missing")?,
            workflow,
            1024 * 1024,
        )?;
        ensure!(
            Digest::sha256_bytes(&workflow_bytes).as_str() == expected,
            "Windows workflow bytes changed from the reviewed budget source"
        );
        let approved =
            cockpit_verification::workflow_structure::windows_native_suite_budget_seconds(
                std::str::from_utf8(&workflow_bytes)?,
            )
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        ensure!(
            seconds == approved,
            "Windows suite cutoff differs from the reviewed source"
        );
        command
            .arg("--observe-native-test-only")
            .arg(&request.repo)
            .arg(scratch)
            .args([
                request.head.as_str(),
                request.tree.as_str(),
                &seconds.to_string(),
            ]);
        for key in [
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "INCLUDE",
            "LIB",
            "LIBPATH",
        ] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
    };
    let deadline = super::phase_deadline(Duration::from_secs(seconds), owner)?;
    let maximum = usize::try_from(cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES)?;
    let invoke = || cockpit_agent::run_bounded_probe_until(command, deadline, maximum, maximum);
    #[cfg(target_os = "macos")]
    let outcome = if mac {
        match (
            env::var("GITHUB_RUN_ID")
                .ok()
                .and_then(|value| value.parse::<u64>().ok()),
            env::var("GITHUB_RUN_ATTEMPT")
                .ok()
                .and_then(|value| value.parse::<u32>().ok()),
        ) {
            (Some(run), Some(attempt)) if run > 0 && attempt > 0 => mac_live_progress::watch(
                scratch,
                &request.head,
                lane.target(),
                run,
                attempt,
                invoke,
            ),
            _ => invoke(),
        }
    } else {
        invoke()
    };
    #[cfg(not(target_os = "macos"))]
    let outcome = invoke();
    #[cfg(target_os = "windows")]
    if !mac {
        windows_progress::project_windows_progress(scratch, &request.head, &request.tree);
    }
    #[cfg(target_os = "macos")]
    if mac {
        stock_case_projection::emit(scratch, &request.head, lane.target(), pins[2]);
    }
    let output = outcome?;
    if !mac
        && !output.status.success()
        && let Some(record) = output.status.code().and_then(
            cockpit_verification::workflow_structure::windows_native_checks::suite_failure::Failure::decode,
        )
        && let Some(line) = record.line()
    {
        eprintln!("{line}");
    }
    ensure!(
        output.status.success(),
        "existing native suite owner failed its own validation"
    );
    let stdout = std::str::from_utf8(&output.stdout)?;
    let (component, terminal) = if mac {
        let expected = format!(
            "mac_native_test_only class=local_phase_observation candidate={} tree={} target={} phases=6 formal_receipt=false",
            request.head,
            request.tree,
            lane.target()
        );
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "missing or repeated Mac wrapper terminal"
        );
        ("mac_workspace", expected)
    } else {
        let prefix = format!(
            "windows_native_test_only class=local_phase_observation candidate={} tree={} roles=",
            request.head, request.tree
        );
        let matching = stdout
            .lines()
            .filter(|line| {
                line.strip_prefix(&prefix).is_some_and(|rest| {
                    let Some((counts, "")) = rest.split_once(" formal_receipt=false") else {
                        return false;
                    };
                    let Some((roles, checks)) = counts.split_once(" checks=") else {
                        return false;
                    };
                    [roles, checks]
                        .iter()
                        .all(|value| value.parse::<usize>().is_ok_and(|value| value > 0))
                })
            })
            .collect::<Vec<_>>();
        let [line] = matching.as_slice() else {
            anyhow::bail!("missing or repeated Windows wrapper terminal");
        };
        ("windows_native_suites", (*line).to_owned())
    };
    verify()?;
    Ok(serde_json::json!({
        "class": "local_existing_native_suite_observation",
        "suite": component,
        "terminalDigest": Digest::sha256_bytes(terminal.as_bytes()).as_str(),
        "stdoutDigest": Digest::sha256_bytes(&output.stdout).as_str(),
        "stderrDigest": Digest::sha256_bytes(&output.stderr).as_str(),
        "directExit": 0,
        "completeNativeGateLedger": false,
        "unmanagedDescendantsUnproved": mac,
    }))
}

pub(super) fn native_path(request: &LocalNativeRequest) -> Result<std::ffi::OsString> {
    let mut paths = vec![
        request
            .cargo
            .parent()
            .context("Cargo parent missing")?
            .to_path_buf(),
        request
            .git
            .parent()
            .context("Git parent missing")?
            .to_path_buf(),
    ];
    #[cfg(unix)]
    paths.extend([Path::new("/usr/bin").into(), Path::new("/bin").into()]);
    #[cfg(windows)]
    paths.push(super::windows_drive_path::canonical_exact(
        &std::path::PathBuf::from(env::var_os("SystemRoot").context("Windows SystemRoot missing")?)
            .join("System32"),
    )?);
    ensure!(
        paths
            .iter()
            .all(|path| path.is_absolute() && !path.starts_with(&request.repo)),
        "native suite path is not isolated from candidate sources"
    );
    for (name, approved) in [("cargo", &request.cargo), ("git", &request.git)] {
        let label = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let visible = paths.iter().find_map(|directory| {
            let file = directory.join(&label);
            file.is_file().then_some(file)
        });
        #[cfg(windows)]
        let visible = visible
            .as_deref()
            .map(super::windows_drive_path::canonical_exact)
            .transpose()?;
        ensure!(
            visible.as_ref() == Some(approved),
            "native suite executable search differs from the pinned tool: {name}"
        );
    }
    #[cfg(windows)]
    let paths = paths
        .iter()
        .map(|directory| super::windows_drive_path::path_for_search_directory(directory))
        .collect::<Result<Vec<_>>>()?;
    Ok(env::join_paths(paths)?)
}

#[cfg(target_os = "macos")]
mod mac_live_progress {
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read},
        os::unix::fs::OpenOptionsExt,
        path::Path,
        sync::mpsc::{self, RecvTimeoutError},
        time::Duration,
    };

    const PHASES: [&str; 6] = [
        "precompile",
        "plan",
        "scanner",
        "roles",
        "cleanup",
        "aggregate",
    ];
    const MAX_RECORD: u64 = 48;
    const MAX_ELAPSED_MS: u64 = 7_200_000;

    fn bounded_record(path: &Path, maximum: u64) -> io::Result<Option<String>> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid Mac progress record");
        let handle = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let meta = handle.metadata()?;
        if !meta.is_file() || meta.len() > maximum {
            return Err(invalid());
        }
        let mut payload = String::new();
        File::take(handle, maximum + 1).read_to_string(&mut payload)?;
        if payload.len() as u64 != meta.len() {
            return Err(invalid());
        }
        Ok(Some(payload))
    }

    fn record(
        path: &Path,
        leave: bool,
        previous: u64,
    ) -> io::Result<Option<(u64, &'static str, u8)>> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid Mac progress record");
        let Some(payload) = bounded_record(path, MAX_RECORD)? else {
            return Ok(None);
        };
        let (elapsed, result) = payload
            .strip_suffix('\n')
            .and_then(|line| line.split_once(' '))
            .ok_or_else(invalid)?;
        let elapsed = elapsed.parse::<u64>().map_err(|_| invalid())?;
        if !(previous..=MAX_ELAPSED_MS).contains(&elapsed) {
            return Err(invalid());
        }
        let (class, code) = match (leave, result) {
            (false, "enter") => ("enter", 0),
            (true, "error") => ("error", 0),
            (true, result) => ("exit", result.parse::<u8>().map_err(|_| invalid())?),
            _ => return Err(invalid()),
        };
        Ok(Some((elapsed, class, code)))
    }

    const ROLE_TRACKS: [(&str, &str, &[&str]); 12] = [
        ("batch", "all", &["role_join", "short_root_cleanup"]),
        (
            "role",
            "libraries-docs",
            &["setup", "wrapper_wait", "receipt_install"],
        ),
        (
            "role",
            "harness-a",
            &["setup", "wrapper_wait", "receipt_install"],
        ),
        (
            "role",
            "harness-b",
            &["setup", "wrapper_wait", "receipt_install"],
        ),
        ("dispatch", "libraries", &["observer_wait", "receipt_copy"]),
        ("dispatch", "rustdoc", &["observer_wait", "receipt_copy"]),
        ("dispatch", "harness-a", &["observer_wait", "receipt_copy"]),
        ("dispatch", "harness-b", &["observer_wait", "receipt_copy"]),
        ("cargo", "libraries", CARGO_STAGES),
        ("cargo", "rustdoc", CARGO_STAGES),
        ("cargo", "harness-a", CARGO_STAGES),
        ("cargo", "harness-b", CARGO_STAGES),
    ];

    const CARGO_STAGES: &[&str] = &[
        "spawn_handshake",
        "failed_child_reap",
        "cargo_wait",
        "relay_drain",
        "receipt_join",
        "receipt_validation",
        "receipt_seal",
    ];

    struct RoleStage {
        scope: &'static str,
        lane: &'static str,
        stage: &'static str,
        state: RoleStageState,
    }

    enum RoleStageState {
        New,
        Entered(u64),
        Complete,
    }

    fn role_stages() -> Vec<RoleStage> {
        ROLE_TRACKS
            .iter()
            .flat_map(|&(scope, lane, stages)| {
                stages.iter().map(move |&stage| RoleStage {
                    scope,
                    lane,
                    stage,
                    state: RoleStageState::New,
                })
            })
            .collect()
    }

    struct Scope<'a> {
        candidate: &'a str,
        target: &'a str,
        run: u64,
        attempt: u32,
    }

    impl RoleStage {
        fn emit(&self, bound: &Scope<'_>, event: &str, elapsed: u64, code: Option<u8>) {
            let Scope {
                candidate,
                target,
                run,
                attempt,
            } = bound;
            let Self {
                scope, lane, stage, ..
            } = self;
            let status = code.map_or_else(|| "none".to_owned(), |code| code.to_string());
            eprintln!(
                "release_tests_mac_role_progress candidate={candidate} target={target} run={run} attempt={attempt} scope={scope} lane={lane} stage={stage} event={event} clock=producer_elapsed elapsed_ms={elapsed} code={status} formal=false"
            );
        }

        fn poll(&mut self, directory: &Path, bound: &Scope<'_>, stopping: bool) {
            loop {
                let (leave, previous) = match self.state {
                    RoleStageState::New => (false, 0),
                    RoleStageState::Entered(elapsed) => (true, elapsed),
                    RoleStageState::Complete => break,
                };
                let Self {
                    scope, lane, stage, ..
                } = self;
                let suffix = if leave { "leave" } else { "enter" };
                let path = directory.join(format!("{scope}.{lane}.{stage}.{suffix}"));
                match record(&path, leave, previous) {
                    Ok(Some((elapsed, event, code))) => {
                        self.emit(bound, event, elapsed, (event == "exit").then_some(code));
                        self.state = if leave {
                            RoleStageState::Complete
                        } else {
                            RoleStageState::Entered(elapsed)
                        };
                    }
                    Ok(None) => {
                        if stopping && leave {
                            self.emit(bound, "unmatched", previous, None);
                        } else if stopping && *scope == "role" && *stage == "setup" {
                            self.emit(bound, "not_observed", 0, None);
                        }
                        break;
                    }
                    Err(_) => {
                        self.emit(bound, "observation_rejected", previous, None);
                        self.state = RoleStageState::Complete;
                        break;
                    }
                }
            }
        }
    }

    fn poll_child_terminals(directory: &Path, scope: &Scope<'_>, reported: &mut [[bool; 3]; 4]) {
        for (lane, reported) in MAC_CHILD_LANES.into_iter().zip(reported) {
            for (kind, already) in CHILD_TERMINAL_MARKERS.into_iter().zip(reported) {
                if *already {
                    continue;
                }
                let marker = directory.join(format!("cargo.{lane}.{kind}.child"));
                let contents = match bounded_record(
                    &marker,
                    if kind == "first_nonzero" {
                        256
                    } else {
                        MAX_RECORD
                    },
                ) {
                    Ok(None) => continue,
                    Ok(Some(contents)) => contents,
                    Err(_) => {
                        *already = true;
                        continue;
                    }
                };
                *already = true;
                let Some(evidence) = parse_child_terminal(kind, &contents) else {
                    continue;
                };
                let ChildTerminal {
                    elapsed,
                    ordinal,
                    status,
                    value,
                    observed,
                    planned,
                    target_binding,
                } = evidence;
                let Scope {
                    candidate,
                    target,
                    run,
                    attempt,
                } = scope;
                let binding = target_binding.map_or_else(String::new, |[plan_digest, target_kind, package, cargo_target]| {
                    format!(" plan_sha256={plan_digest} target_kind={target_kind} package={package} cargo_target={cargo_target}")
                });
                eprintln!(
                    "release_tests_mac_child_terminal candidate={candidate} target={target} run={run} attempt={attempt} lane={lane} observation={kind} clock=producer_elapsed elapsed_ms={elapsed} ordinal={ordinal} terminal={status} value={value} matched={observed} planned={planned}{binding} formal=false"
                );
            }
        }
    }

    const MAC_CHILD_LANES: [&str; 4] = ["libraries", "rustdoc", "harness-a", "harness-b"];
    const CHILD_TERMINAL_MARKERS: [&str; 3] = ["first_clean", "first_nonzero", "terminal_tally"];

    struct ChildTerminal<'a> {
        elapsed: u64,
        ordinal: u64,
        status: &'a str,
        value: u64,
        observed: u64,
        planned: u64,
        target_binding: Option<[&'a str; 4]>,
    }

    fn parse_child_terminal<'a>(kind: &str, contents: &'a str) -> Option<ChildTerminal<'a>> {
        let mut parts = contents.strip_suffix('\n')?.split(' ');
        let elapsed = parts.next()?.parse::<u64>().ok()?;
        let ordinal = parts.next()?.parse::<u64>().ok()?;
        let status = parts.next()?;
        let value = parts.next()?.parse::<u64>().ok()?;
        let observed = parts.next()?.parse::<u64>().ok()?;
        let planned = parts.next()?.parse::<u64>().ok()?;
        if elapsed > MAX_ELAPSED_MS
            || !(1..=4096).contains(&planned)
            || observed > planned
            || ordinal > planned
        {
            return None;
        }
        let valid = matches!(
            (kind, status, value, ordinal, observed),
            ("first_clean", "exit", 0, 1.., 1..)
                | ("first_nonzero", "exit", 1..=255, 1.., 1..)
                | ("first_nonzero", "signal", 1..=127, 1.., 1..)
                | ("terminal_tally", "tally", 0, 0, _)
        );
        if !valid {
            return None;
        }
        let target_binding = if kind == "first_nonzero" {
            (|| {
                let fields = [parts.next()?, parts.next()?, parts.next()?, parts.next()?];
                let [plan, kind, package, target] = fields;
                let token = |value: &str| {
                    value.len() <= 64
                        && value
                            .as_bytes()
                            .first()
                            .is_some_and(u8::is_ascii_alphanumeric)
                        && value
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                };
                (parts.next().is_none()
                    && plan.len() == 64
                    && plan
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                    && matches!(kind, "doc" | "lib" | "bin" | "test")
                    && token(package)
                    && token(target))
                .then_some(fields)
            })()
        } else {
            if parts.next().is_some() {
                return None;
            }
            None
        };
        Some(ChildTerminal {
            elapsed,
            ordinal,
            status,
            value,
            observed,
            planned,
            target_binding,
        })
    }

    pub(super) fn watch<T>(
        scratch: &Path,
        candidate: &str,
        target: &str,
        run: u64,
        attempt: u32,
        invoke: impl FnOnce() -> T,
    ) -> T {
        let directory = scratch.join("mac-live-progress");
        if fs::create_dir(&directory).is_err() {
            return invoke();
        }
        let (stop, stopped) = mpsc::channel();
        std::thread::scope(move |scope| {
            let watcher = std::thread::Builder::new().spawn_scoped(scope, move || {
                let scope = Scope { candidate, target, run, attempt };
                let mut roles = role_stages();
                let mut child_terminals = [[false; 3]; 4];
                let mut role_window = false;
                let mut phase = 0;
                let mut leave = false;
                let mut last_elapsed = 0;
                let mut stopping = false;
                loop {
                    if role_window {
                        poll_child_terminals(&directory, &scope, &mut child_terminals);
                        for stage in &mut roles {
                            stage.poll(&directory, &scope, false);
                        }
                    }
                    let Some(name) = PHASES.get(phase) else { break; };
                    let suffix = if leave { "leave" } else { "enter" };
                    match record(&directory.join(format!("{name}.{suffix}")), leave, last_elapsed) {
                        Ok(Some((elapsed, class, code))) => {
                            let status = if class == "exit" { code.to_string() } else { "none".to_owned() };
                            eprintln!("release_tests_mac_progress candidate={candidate} target={target} run={run} attempt={attempt} phase={name} event={class} elapsed_ms={elapsed} code={status} formal=false");
                            last_elapsed = elapsed;
                            if *name == "roles" && !leave { role_window = true; }
                            if leave {
                                if class == "error" || code != 0 { break; }
                                phase += 1;
                            }
                            leave = !leave;
                        }
                        Ok(None) if !stopping => {
                            stopping = match stopped.recv_timeout(Duration::from_secs(1)) {
                                Ok(()) | Err(RecvTimeoutError::Disconnected) => true,
                                Err(RecvTimeoutError::Timeout) => false,
                            };
                        }
                        Ok(None) => {
                            if leave {
                                eprintln!("release_tests_mac_progress candidate={candidate} target={target} run={run} attempt={attempt} phase={name} event=unmatched elapsed_ms={last_elapsed} code=none formal=false");
                            }
                            break;
                        }
                        Err(_) => {
                            eprintln!("release_tests_mac_progress candidate={candidate} target={target} run={run} attempt={attempt} phase={name} event=observation_rejected elapsed_ms={last_elapsed} code=none formal=false");
                            break;
                        }
                    }
                }
                if role_window {
                    poll_child_terminals(&directory, &scope, &mut child_terminals);
                    for stage in &mut roles {
                        stage.poll(&directory, &scope, true);
                    }
                }
            });
            let result = invoke();
            let _ = stop.send(());
            if let Ok(watcher) = watcher {
                let _ = watcher.join();
            }
            result
        })
    }
}

#[cfg(target_os = "macos")]
mod stock_case_projection {
    use serde::Deserialize;
    use std::{fs::OpenOptions, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

    const CAP: u64 = 1_048_576;
    const TARGETS: [(&str, &str, usize, &str, &str, &str); 3] = [
        (
            "libraries-docs",
            "libraries",
            12,
            "cockpit-repository",
            "cockpit_repository",
            "crates/cockpit-repository/src/lib.rs",
        ),
        (
            "harness-a",
            "harness-a",
            57,
            "cockpit-cli",
            "repository_prechecks_regression",
            "crates/cockpit-cli/tests/repository_prechecks_regression.rs",
        ),
        (
            "harness-b",
            "harness-b",
            3,
            "cockpit-cli",
            "ai-cockpit",
            "crates/cockpit-cli/src/main.rs",
        ),
    ];

    #[derive(Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Scope {
        candidate: String,
        program: String,
        observer: String,
        run: u64,
        attempt: u32,
        ordinal: usize,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Outcome {
        scope: Scope,
        exit: Option<i32>,
        signal: Option<i32>,
        stdout_eof: bool,
        stderr_eof: bool,
        cases: Option<Cases>,
        withheld_reason: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Cases {
        completed: usize,
        failed: usize,
        names: Vec<String>,
        projection: String,
    }

    fn file<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
        let f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let meta = f.metadata().ok()?;
        if !meta.is_file() || meta.len() > CAP {
            return None;
        }
        let mut data = Vec::new();
        f.take(CAP + 1).read_to_end(&mut data).ok()?;
        if data.len() as u64 != meta.len() {
            return None;
        }
        serde_json::from_slice(&data).ok()
    }
    fn digest(value: &str) -> bool {
        value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    }
    fn named(value: &str) -> bool {
        !value.is_empty()
            && value.len() <= 192
            && value.split("::").all(|segment| {
                !segment.is_empty()
                    && segment
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
    }
    fn collect(
        scratch: &Path,
        target: (&str, &str, usize, &str, &str, &str),
        observer: &str,
        run: u64,
        attempt: u32,
    ) -> (&'static str, Option<Outcome>) {
        let (role, lane, ordinal, package, name, source) = target;
        let check = || -> Option<Scope> {
            let plan: serde_json::Value =
                file(&scratch.join("mac-local-plan").join(format!("{lane}.json")))?;
            if plan["run"].as_u64()? != run || plan["attempt"].as_u64()? != u64::from(attempt) {
                return None;
            }
            let member = plan["entries"].as_array()?.get(ordinal - 1)?;
            if member["identity"]["package"] != package
                || member["identity"]["target"] != name
                || !member["identity"]["source"].as_str()?.ends_with(source)
            {
                return None;
            }
            let scope = Scope {
                candidate: plan["candidate"].as_str()?.to_owned(),
                program: member["sha256"].as_str()?.to_owned(),
                observer: observer.to_owned(),
                run,
                attempt,
                ordinal,
            };
            if ![&scope.candidate, &scope.program, &scope.observer]
                .iter()
                .all(|x| digest(x))
            {
                return None;
            }
            Some(scope)
        };
        let Some(expected) = check() else {
            return ("plan_unavailable", None);
        };
        let sidecar = scratch.join("mac-role-work").join(role);
        let Some(entered): Option<Scope> = file(&sidecar.join("stock-case.in.json")) else {
            return ("entry_unavailable", None);
        };
        if entered != expected {
            return ("entry_unbound", None);
        }
        let Some(done): Option<Outcome> = file(&sidecar.join("stock-case.out.json")) else {
            return ("entered_no_bound_terminal", None);
        };
        if done.scope != expected {
            return ("terminal_unbound", None);
        }
        if !matches!(
            (done.exit, done.signal),
            (Some(0..=255), None) | (None, Some(1..=127))
        ) {
            return ("terminal_invalid", None);
        }
        if done.cases.is_some() == done.withheld_reason.is_some() {
            return ("cases_schema_unbound", None);
        }
        if let Some(reason) = &done.withheld_reason
            && !matches!(
                reason.as_str(),
                "missing_direct_eof"
                    | "non_libtest_exit"
                    | "partial_line"
                    | "ambiguous_pretty"
                    | "missing_population"
                    | "missing_summary"
                    | "unbound_population"
                    | "unexpected_failure_header"
                    | "unbound_failure_roster"
            )
        {
            return ("cases_schema_unbound", None);
        }
        if let Some(cases) = &done.cases {
            let mut unique = std::collections::BTreeSet::new();
            if !done.stdout_eof
                || !done.stderr_eof
                || !matches!(cases.projection.as_str(), "strict_rows" | "pretty_footer")
                || done.signal.is_some()
                || !matches!(done.exit, Some(0 | 101))
                || !(1..=4096).contains(&cases.completed)
                || cases.failed != cases.names.len()
                || cases.failed > cases.completed
                || (done.exit == Some(0)) != (cases.failed == 0)
                || !cases
                    .names
                    .iter()
                    .all(|name| named(name) && unique.insert(name))
            {
                return ("cases_unbound", None);
            }
        }
        ("terminal", Some(done))
    }
    pub(super) fn emit(scratch: &Path, head: &str, host: &str, observer: &str) {
        let Some(run) = std::env::var("GITHUB_RUN_ID")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|x| *x > 0)
        else {
            return;
        };
        let Some(attempt) = std::env::var("GITHUB_RUN_ATTEMPT")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|x| *x > 0)
        else {
            return;
        };
        for t @ (_, lane, ordinal, _, _, _) in TARGETS {
            let (state, result) = collect(scratch, t, observer, run, attempt);
            let prefix = format!(
                "release_tests_mac_stock_case candidate={head} target={host} run={run} attempt={attempt} lane={lane} ordinal={ordinal}"
            );
            eprintln!("{prefix} state={state} formal=false");
            if let Some(value) = result {
                eprintln!(
                    "{prefix} exit={:?} signal={:?} stdout_eof={} stderr_eof={} observer_sha256={observer} formal=false",
                    value.exit, value.signal, value.stdout_eof, value.stderr_eof
                );
                if let Some(cases) = value.cases {
                    eprintln!(
                        "{prefix} completed={} failed={} projection={} formal=false",
                        cases.completed, cases.failed, cases.projection
                    );
                    for (i, name) in cases.names.iter().enumerate() {
                        eprintln!("{prefix} failure_index={} test={name} formal=false", i + 1);
                    }
                } else if let Some(reason) = value.withheld_reason {
                    eprintln!("{prefix} cases_withheld={reason} formal=false");
                }
            }
        }
    }
}
