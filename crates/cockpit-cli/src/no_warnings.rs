#[path = "ci_failure_record.rs"]
pub(crate) mod ci_failure_record;

#[path = "windows_clippy_first_site.rs"]
mod windows_clippy_first_site;

#[path = "windows_fixture_hint.rs"]
mod windows_fixture_hint;

#[path = "temporary_stage_path.rs"]
mod temporary_stage_path;
use temporary_stage_path::{enter, returned};

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    enter(1);
    let code = run_numbered_inner(arguments);
    returned(1, code == 0, Some(code));
    code
}

fn run_numbered_inner(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    enter(2);
    let mut arguments = arguments.into_iter();
    let Some(first) = arguments.next() else {
        eprintln!("a quality command is required");
        returned(2, false, Some(1));
        return 1;
    };

    if first == "--check-log" {
        returned(2, true, None);
        return check_log(arguments);
    }
    if first == "--scan-stdin" {
        returned(2, true, None);
        return scan_stdin(arguments);
    }

    let require_test_result = first == "--require-test-result";
    if require_test_result && arguments.next().as_deref() != Some(std::ffi::OsStr::new("--")) {
        eprintln!("--require-test-result requires -- and one test command");
        returned(2, false, Some(1));
        return 1;
    }
    let mut command = Vec::new();
    if first != "--" && !require_test_result {
        command.push(first);
    }
    command.extend(arguments);
    if command.is_empty() {
        eprintln!("a quality command is required");
        returned(2, false, Some(1));
        return 1;
    }
    let selectors = match cargo_exact_selectors(&command) {
        Ok(selectors) => selectors,
        Err(error) => {
            eprintln!("{error}");
            returned(2, false, Some(1));
            return 1;
        }
    };
    returned(2, true, None);
    run_command(command, require_test_result, selectors)
}

fn check_log(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let Some(path) = arguments.next() else {
        eprintln!("--check-log requires one complete regular log");
        return 1;
    };
    if arguments.next().is_some() {
        eprintln!("--check-log requires one complete regular log");
        return 1;
    }
    let path = Path::new(&path);
    if !matches!(
        fs::symlink_metadata(path),
        Ok(metadata) if metadata.file_type().is_file()
    ) {
        eprintln!("complete regular quality log is required");
        return 1;
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("read complete UTF-8 quality log: {error}");
            return 1;
        }
    };
    let diagnostics = warning_diagnostics(&text);
    if diagnostics.is_empty() {
        return 0;
    }
    eprintln!("quality command emitted a warning or incomplete diagnostic capture");
    eprintln!("{}", diagnostics.join("\n"));
    1
}

fn scan_stdin(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    if arguments.next().is_some() {
        eprintln!("--scan-stdin takes no arguments");
        return 1;
    }
    let mut bytes = Vec::new();
    if let Err(error) = io::stdin().read_to_end(&mut bytes) {
        eprintln!("read warning scan input: {error}");
        return 1;
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("warning scan input must be UTF-8: {error}");
            return 1;
        }
    };
    match serde_json::to_writer(io::stdout().lock(), &warning_diagnostics(&text)) {
        Ok(()) => {
            println!();
            0
        }
        Err(error) => {
            eprintln!("write warning scan result: {error}");
            1
        }
    }
}

pub(crate) fn exact_harness_selectors(
    harness: &[String],
) -> Result<Option<BTreeSet<String>>, &'static str> {
    if !harness.iter().any(|argument| argument == "--exact") {
        return Ok(None);
    }
    let mut selectors = BTreeSet::new();
    for argument in harness {
        if matches!(
            argument.as_str(),
            "--exact" | "--ignored" | "--include-ignored" | "--nocapture" | "--show-output"
        ) || argument
            .strip_prefix("--test-threads=")
            .is_some_and(|count| count.parse::<usize>().is_ok_and(|count| count > 0))
        {
            continue;
        }
        if argument.starts_with('-') || argument.trim().is_empty() {
            return Err("unsupported option or empty argument in exact Cargo test registration");
        }
        if !selectors.insert(argument.clone()) {
            return Err("duplicate harness selector in exact Cargo test registration");
        }
    }
    if selectors.is_empty() {
        return Err("exact Cargo test must register its harness selector after --");
    }
    Ok(Some(selectors))
}

fn cargo_exact_selectors(command: &[OsString]) -> Result<Option<BTreeSet<String>>, &'static str> {
    let cargo = Path::new(&command[0])
        .file_name()
        .is_some_and(|name| name == "cargo" || name == "cargo.exe");
    if !cargo || !command.get(1).is_some_and(|arg| arg == "test") {
        return Ok(None);
    }
    let Some((_, harness)) = command
        .iter()
        .position(|arg| arg == "--")
        .map(|separator| command.split_at(separator + 1))
    else {
        return Ok(None);
    };
    if !harness.iter().any(|arg| arg == "--exact") {
        return Ok(None);
    }
    let harness = harness
        .iter()
        .map(|arg| {
            arg.clone()
                .into_string()
                .map_err(|_| "exact test registration must be UTF-8")
        })
        .collect::<Result<Vec<_>, _>>()?;
    exact_harness_selectors(&harness)
}

fn run_command(
    command: Vec<OsString>,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
) -> i32 {
    let require_test_result = require_test_result || exact_selectors.is_some();
    let diagnostic = StockPhaseTrace::from_current_command(&command, require_test_result);
    if let Some(trace) = &diagnostic {
        trace.emit("cargo_spawn_enter", None);
        trace.library_phase(52, true, true, None);
    }
    enter(3);
    let process = match Command::new(&command[0])
        .args(&command[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(process) => {
            returned(3, true, None);
            if let Some(trace) = &diagnostic {
                trace.library_phase(52, false, true, None);
            }
            process
        }
        Err(error) => {
            returned(3, false, None);
            if let Some(trace) = &diagnostic {
                trace.emit("cargo_spawn_io", None);
                trace.library_phase(52, false, false, None);
            }
            ci_failure_record::record("quality_command", None, "spawn_failed", None, &[], false);
            eprintln!("start quality command: {error}");
            return 1;
        }
    };
    if let Some(trace) = diagnostic {
        trace.emit("cargo_spawned", None);
        finish_spawned_command_observed_inner(
            process,
            require_test_result,
            exact_selectors,
            |_, _| {},
            Some(&trace),
        )
    } else {
        finish_spawned_command(process, require_test_result, exact_selectors)
    }
}
#[path = "windows_stock12_frame.rs"]
mod windows_stock12_frame;

struct StockPhaseTrace {
    library_path: Option<std::sync::Arc<windows_stock12_frame::Capture>>,
    check: u8,
    started: std::time::Instant,
    seen: std::sync::atomic::AtomicU8,
    first_site: std::sync::Mutex<windows_clippy_first_site::FirstClippySite>,
    fixture: std::sync::Mutex<windows_fixture_hint::Observer>,
}
impl StockPhaseTrace {
    fn from_current_command(command: &[OsString], require: bool) -> Option<Self> {
        if !cfg!(windows) {
            return None;
        }
        let diag = std::env::var_os("CI_FAILURE_DIAGNOSTIC_DIR")?;
        if Path::new(&diag).file_name().and_then(|v| v.to_str()) != Some("diagnostics") {
            return None;
        }
        if std::env::var("CARGO_NET_OFFLINE").as_deref() != Ok("true") {
            return None;
        }
        let rest = command.split_first()?;
        if rest.0 != "cargo" {
            return None;
        }
        let scope = std::env::var("CI_FAILURE_DIAGNOSTIC_SCOPE").ok()?;
        let check = Self::select(&scope, rest.1, require)?;
        let exact12 = check == 12
            && rest.1
                == [
                    "test",
                    "--locked",
                    "-p",
                    "cockpit-repository",
                    "--lib",
                    "--",
                    "--skip",
                    "lifecycle::",
                    "--skip",
                    "contract_amendment::",
                    "--skip",
                    "archived_reopen::",
                ];

        let exact11 = check == 11
            && rest.1
                == [
                    "test",
                    "--locked",
                    "-p",
                    "cockpit-repository",
                    "--lib",
                    "--",
                    "lifecycle::",
                    "contract_amendment::",
                    "archived_reopen::",
                ];
        let library_path = (exact11 || exact12)
            .then(|| windows_stock12_frame::Capture::open(Path::new(&diag), check))
            .flatten()
            .map(std::sync::Arc::new);
        Some(Self {
            library_path,
            check,
            started: std::time::Instant::now(),
            seen: 0.into(),
            first_site: Default::default(),
            fixture: Default::default(),
        })
    }
    fn starts(args: &[OsString], known: &[&str]) -> bool {
        args.len() >= known.len() && args.iter().zip(known).all(|(a, b)| a == *b)
    }
    fn select(scope: &str, args: &[OsString], require: bool) -> Option<u8> {
        if scope == "windows-boundaries"
            && Self::starts(args, &["clippy", "--locked", "--workspace"])
        {
            return Some(0);
        }
        if !require
            || !Self::starts(
                args,
                &[
                    "test",
                    "--locked",
                    "-p",
                    "cockpit-repository",
                    "--lib",
                    "--",
                ],
            )
        {
            return None;
        }
        match scope {
            "windows-repository-library-lifecycle"
                if args.get(6).is_some_and(|v| v == "lifecycle::") =>
            {
                Some(11)
            }
            "windows-repository-library-remaining"
                if args.get(6).is_some_and(|v| v == "--skip") =>
            {
                Some(12)
            }
            _ => None,
        }
    }
    fn library_phase(&self, step: u8, enter: bool, ok: bool, rc: Option<i32>) {
        if let Some(capture) = &self.library_path {
            capture.phase(step, enter, ok, rc);
        }
    }

    fn emit(&self, phase: &str, exit: Option<i32>) {
        use std::io::Write;
        let exit = exit.map_or_else(|| "none".to_owned(), |n| n.to_string());
        let elapsed = self.started.elapsed().as_millis().min(9_999_999);
        let _ = writeln!(
            std::io::stderr().lock(),
            "windows_stock_phase_hint_v1 check={} phase={phase} ms={elapsed} cargo_exit={exit} formal=false",
            self.check
        );
    }
    fn phase(check: u8, output: &str) -> Option<u8> {
        let text = output.trim();
        if check == 0 {
            if text.starts_with("Updating ")
                || text.starts_with("Downloading ")
                || text.starts_with("Downloaded ")
            {
                return Some(1);
            }
            if text.starts_with("Checking ") || text.starts_with("Compiling ") {
                return Some(2);
            }
            if text.starts_with("error: linking with ") {
                return Some(4);
            }
            if text
                .strip_prefix("error[")
                .and_then(|x| x.split_once("]:"))
                .is_some_and(|(c, _)| {
                    c.strip_prefix('E')
                        .is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
                })
            {
                return Some(3);
            }
        } else {
            if text.starts_with("Running unittests ") && text.ends_with(')') {
                return Some(5);
            }
            if text
                .strip_prefix("running ")
                .and_then(|t| t.strip_suffix(" tests").or_else(|| t.strip_suffix(" test")))
                .is_some_and(|n| {
                    !n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit())
                })
            {
                return Some(6);
            }
        }
        None
    }
    fn observe_line(&self, line: &str, stderr: bool) {
        if self.check == 11
            && !stderr
            && let Ok(mut fixture) = self.fixture.lock()
        {
            fixture.observe(line);
        }
        if self.check == 0
            && stderr
            && let Ok(mut site) = self.first_site.lock()
        {
            site.observe(line);
        }
        if let Some(stage) = Self::phase(self.check, line) {
            self.seen
                .fetch_max(stage, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn summary(&self, elapsed_ms: u128, status: std::process::ExitStatus) {
        if let (11, Some(code), Some(path), Ok(fixture)) = (
            self.check,
            status.code(),
            &self.library_path,
            self.fixture.lock(),
        ) {
            if code == 101 {
                path.finish_fixtures(fixture.complete(), code);
            } else {
                path.finish_fixtures(std::iter::empty::<&str>(), code);
            }
        }
        let stage = self.seen.load(std::sync::atomic::Ordering::Relaxed);
        if let Some(code) = status.code()
            && (stage != 0 || self.check == 0 && code != 0)
        {
            let site = if self.check == 0 && code != 0 {
                let site = self
                    .first_site
                    .lock()
                    .ok()
                    .map_or_else(|| "unknown".to_owned(), |site| site.render());
                format!(" {site}")
            } else {
                String::new()
            };
            let _ = writeln!(
                io::stderr().lock(),
                "windows_stock_phase_summary_v1 {} {stage} {elapsed_ms} {code}{site}",
                self.check
            );
        }
    }
}

pub(crate) enum CommandBoundary {
    WaitEnter,
    WaitExit,
    RelayEnter,
    RelayExit,
}

pub(crate) fn finish_spawned_command(
    process: std::process::Child,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
) -> i32 {
    finish_spawned_command_observed(process, require_test_result, exact_selectors, |_, _| {})
}

pub(crate) fn finish_spawned_command_observed(
    process: std::process::Child,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
    observe: impl Fn(CommandBoundary, Option<i32>),
) -> i32 {
    finish_spawned_command_observed_inner(
        process,
        require_test_result,
        exact_selectors,
        observe,
        None,
    )
}

fn finish_spawned_command_observed_inner(
    mut process: std::process::Child,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
    observe: impl Fn(CommandBoundary, Option<i32>),
    diagnostic: Option<&StockPhaseTrace>,
) -> i32 {
    let stdout = process.stdout.take().expect("piped stdout exists");
    let stderr = process.stderr.take().expect("piped stderr exists");
    let shared = diagnostic.map(|trace| {
        std::sync::Arc::new(StockPhaseTrace {
            check: trace.check,
            library_path: trace.library_path.clone(),
            started: trace.started,
            seen: 0.into(),
            first_site: Default::default(),
            fixture: Default::default(),
        })
    });
    let stdout_diagnostic = shared.clone();
    let stderr_diagnostic = shared.clone();
    let stdout_thread = thread::spawn(move || {
        if let Some(trace) = &stdout_diagnostic {
            trace.library_phase(53, true, true, None);
        }
        enter(4);
        let result = relay_with_hint(
            BufReader::new(stdout),
            io::stdout(),
            require_test_result,
            exact_selectors,
            stdout_diagnostic.as_deref().map(|trace| (trace, false)),
        );
        returned(4, result.is_ok(), None);
        if let Some(trace) = &stdout_diagnostic {
            trace.library_phase(53, false, result.is_ok(), None);
        }
        result
    });
    let stderr_thread = thread::spawn(move || {
        if let Some(trace) = &stderr_diagnostic {
            trace.library_phase(54, true, true, None);
        }
        enter(5);
        let result = relay_with_hint(
            BufReader::new(stderr),
            io::stderr(),
            false,
            None,
            stderr_diagnostic.as_deref().map(|trace| (trace, true)),
        );
        returned(5, result.is_ok(), None);
        if let Some(trace) = &stderr_diagnostic {
            trace.library_phase(54, false, result.is_ok(), None);
        }
        result
    });
    if let Some(trace) = diagnostic {
        trace.emit("cargo_wait_enter", None);
        trace.library_phase(55, true, true, None);
    }
    let wait_started = diagnostic.map(|_| std::time::Instant::now());
    observe(CommandBoundary::WaitEnter, None);
    enter(6);
    let status = match process.wait() {
        Ok(status) => {
            returned(6, status.success(), status.code());
            if let Some(trace) = diagnostic {
                trace.library_phase(55, false, status.success(), status.code());
            }
            status
        }
        Err(error) => {
            returned(6, false, None);
            observe(CommandBoundary::WaitExit, None);
            if let Some(trace) = diagnostic {
                trace.emit("cargo_wait_io", None);
                trace.library_phase(55, false, false, None);
            }
            ci_failure_record::record("quality_command", None, "wait_failed", None, &[], false);
            eprintln!("wait for quality command: {error}");
            return 1;
        }
    };
    let cargo_ms = wait_started.map(|start| start.elapsed().as_millis().min(9_999_999));
    let child_code = child_exit_code(&status);
    observe(CommandBoundary::WaitExit, Some(child_code));
    if let Some(trace) = diagnostic {
        trace.emit("cargo_wait_leave", status.code());
    }
    observe(CommandBoundary::RelayEnter, None);
    enter(7);
    if let Some(trace) = diagnostic {
        trace.library_phase(56, true, true, None);
    }
    let stdout_result = stdout_thread.join();
    let stderr_result = stderr_thread.join();
    returned(
        7,
        stdout_result.as_ref().is_ok_and(Result::is_ok)
            && stderr_result.as_ref().is_ok_and(Result::is_ok),
        None,
    );
    if let Some(trace) = diagnostic {
        let complete = stdout_result.as_ref().is_ok_and(Result::is_ok)
            && stderr_result.as_ref().is_ok_and(Result::is_ok);
        trace.library_phase(56, false, complete, None);
        if complete
            && trace.check == 12
            && let (Some(capture), Some(code)) = (&trace.library_path, status.code())
        {
            capture.finish(code);
        }
        trace.emit(
            if complete {
                "cargo_relay_complete"
            } else {
                "cargo_relay_incomplete"
            },
            None,
        );
        if complete && let (Some(shared), Some(cargo_ms)) = (&shared, cargo_ms) {
            shared.summary(cargo_ms, status);
        }
    }
    observe(
        CommandBoundary::RelayExit,
        (stdout_result.as_ref().is_ok_and(Result::is_ok)
            && stderr_result.as_ref().is_ok_and(Result::is_ok))
        .then_some(0),
    );
    enter(8);
    if child_code != 0 {
        let stdout_cases = stdout_result
            .as_ref()
            .ok()
            .and_then(|result| result.as_ref().ok());
        ci_failure_record::record(
            "quality_command",
            None,
            "command_failed",
            status.code(),
            stdout_cases.map_or(&[], |(_, _, cases, _)| cases.as_slice()),
            stdout_cases.is_some_and(|(_, _, _, truncated)| *truncated),
        );
        returned(8, false, Some(child_code));
        return child_code;
    }
    let mut diagnostics = Vec::new();
    let mut relay_failed = false;
    for (index, result) in [stdout_result, stderr_result].into_iter().enumerate() {
        match result {
            Ok(Ok((mut found, test_result, _, _))) => {
                diagnostics.append(&mut found);
                if index == 0 && require_test_result && !test_result {
                    eprintln!(
                        "quality command requires one complete, nonempty passing test result"
                    );
                    relay_failed = true;
                }
            }
            Ok(Err(error)) => {
                eprintln!("relay quality command output: {error}");
                relay_failed = true;
            }
            Err(_) => {
                eprintln!("quality command output relay stopped unexpectedly");
                relay_failed = true;
            }
        }
    }
    if relay_failed || !diagnostics.is_empty() {
        ci_failure_record::record(
            "quality_command",
            None,
            "output_rejected",
            status.code(),
            &[],
            false,
        );
        eprintln!("quality command has warnings or incomplete output; zero warnings is required");
        returned(8, false, Some(1));
        return 1;
    }
    returned(8, true, Some(0));
    0
}

fn failed_case(line: &str) -> Option<&str> {
    let name = line
        .trim()
        .strip_prefix("test ")?
        .strip_suffix(" ... FAILED")?;
    (name.len() <= 192
        && name.split("::").all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        }))
    .then_some(name)
}

#[cfg(test)]
fn relay<R: Read, W: Write>(
    reader: BufReader<R>,
    writer: W,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
) -> io::Result<(Vec<String>, bool, Vec<String>, bool)> {
    relay_with_hint(reader, writer, require_test_result, exact_selectors, None)
}

fn relay_with_hint<R: Read, W: Write>(
    mut reader: BufReader<R>,
    mut writer: W,
    require_test_result: bool,
    mut exact_selectors: Option<BTreeSet<String>>,
    diagnostic: Option<(&StockPhaseTrace, bool)>,
) -> io::Result<(Vec<String>, bool, Vec<String>, bool)> {
    let mut diagnostics = Vec::new();
    let expected_count = exact_selectors.as_ref().map(BTreeSet::len);
    let mut final_test_result = false;
    let mut unexpected_test_record = false;
    let mut failed_cases = Vec::new();
    let mut truncated = false;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if reader.read_until(b'\n', &mut bytes)? == 0 {
            break;
        }
        writer.write_all(&bytes)?;
        writer.flush()?;
        let line = std::str::from_utf8(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if let Some((trace, stderr)) = diagnostic {
            trace.observe_line(line, stderr);
            if trace.check == 12
                && !stderr
                && let Some(capture) = &trace.library_path
            {
                capture.line(&bytes);
            }
        }
        diagnostics.extend(warning_diagnostics(line));
        if let Some(name) = failed_case(line)
            && !failed_cases.iter().any(|case| case == name)
        {
            if failed_cases.len() < ci_failure_record::MAX_CASES {
                failed_cases.push(name.to_owned());
            } else {
                truncated = true;
            }
        }
        if require_test_result && !line.trim().is_empty() {
            let normalized = strip_ansi_csi(line);
            let normalized = normalized.trim();
            if let Some(selectors) = exact_selectors.as_mut()
                && let Some(name) = normalized
                    .strip_prefix("test ")
                    .and_then(|result| result.strip_suffix(" ... ok"))
                && !selectors.remove(name)
            {
                unexpected_test_record = true;
            }
            final_test_result = bytes.ends_with(b"\n")
                && complete_nonempty_test_result(normalized)
                    .is_some_and(|count| expected_count.is_none_or(|expected| count == expected));
        }
    }
    if let Some(selectors) = exact_selectors.filter(|remaining| !remaining.is_empty()) {
        eprintln!(
            "exact Cargo test execution missing: {}",
            selectors.into_iter().collect::<Vec<_>>().join(", ")
        );
        final_test_result = false;
    }
    if unexpected_test_record {
        eprintln!("exact Cargo test execution contains unexpected or repeated passing records");
    }
    Ok((
        diagnostics,
        final_test_result && !unexpected_test_record,
        failed_cases,
        truncated,
    ))
}

fn complete_nonempty_test_result(line: &str) -> Option<usize> {
    let (count, rest) = line
        .strip_prefix("test result: ok. ")
        .and_then(|rest| rest.split_once(" passed; 0 failed; "))?;
    let (ignored, rest) = rest.split_once(" ignored; ")?;
    let (measured, rest) = rest.split_once(" measured; ")?;
    let (filtered, _) = rest.split_once(" filtered out; finished in ")?;
    let count = count.parse::<usize>().ok()?;
    (count > 0
        && [ignored, measured, filtered]
            .iter()
            .all(|field| field.parse::<usize>().is_ok())
        && line.ends_with('s'))
    .then_some(count)
}

pub(crate) fn child_exit_code(status: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

pub fn warning_diagnostics(output: &str) -> Vec<String> {
    output
        .split([
            '\n', '\r', '\u{000b}', '\u{000c}', '\u{001c}', '\u{001d}', '\u{001e}', '\u{0085}',
            '\u{2028}', '\u{2029}',
        ])
        .filter_map(|raw| {
            let line = strip_ansi_csi(raw);
            (is_warning(&line) || is_incomplete(&line)).then_some(line)
        })
        .collect()
}

pub(crate) fn strip_ansi_csi(input: &str) -> String {
    let characters = input.chars().collect::<Vec<_>>();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < characters.len() {
        if characters[index] == '\u{001b}'
            && characters.get(index + 1) == Some(&'[')
            && let Some(end) = characters[index + 2..]
                .iter()
                .position(|character| ('@'..='~').contains(character))
        {
            index += end + 3;
        } else {
            output.push(characters[index]);
            index += 1;
        }
    }
    output
}

fn is_warning(line: &str) -> bool {
    let trimmed = line.trim_start();
    if starts_warning_prefix(trimmed)
        || trimmed.starts_with("WARNING:")
        || line.starts_with("::warning ")
        || line.starts_with("::warning::")
    {
        return true;
    }
    let mut suffix = line;
    if let Some(rest) = suffix.strip_prefix("(node:") {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            suffix = match rest.get(digits..) {
                Some(rest) => rest.strip_prefix(") ").unwrap_or(suffix),
                None => suffix,
            };
        }
    }
    if let Some(rest) = suffix.strip_prefix("[DEP") {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            suffix = match rest.get(digits..) {
                Some(rest) => rest.strip_prefix("] ").unwrap_or(suffix),
                None => suffix,
            };
        }
    }
    if ["DeprecationWarning:", "FutureWarning:", "RuntimeWarning:"]
        .iter()
        .any(|prefix| suffix.starts_with(prefix))
    {
        return true;
    }
    ["DeprecationWarning:", "FutureWarning:", "RuntimeWarning:"]
        .iter()
        .any(|kind| line_number_warning(line, kind))
}

fn starts_warning_prefix(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("warning") else {
        return false;
    };
    let rest = if let Some(bracketed) = rest.strip_prefix('[') {
        let Some(end) = bracketed.find(']') else {
            return false;
        };
        if end == 0 || bracketed[..end].contains(['\r', '\n']) {
            return false;
        }
        &bracketed[end + 1..]
    } else {
        rest
    };
    rest.starts_with(':')
}

fn line_number_warning(line: &str, kind: &str) -> bool {
    line.match_indices(": ").any(|(offset, _)| {
        let suffix = &line[offset + 2..];
        let Some(after_kind) = suffix.strip_prefix(kind.trim_end_matches(':')) else {
            return false;
        };
        if !after_kind.starts_with(":") {
            return false;
        }
        let before = &line[..offset];
        let Some((_, number)) = before.rsplit_once(':') else {
            return false;
        };
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

pub(crate) fn is_incomplete(line: &str) -> bool {
    matches!(line, "[diagnostic truncated]" | "[output truncated]")
        || line.starts_with("Warning: truncated output")
}

#[cfg(test)]
mod tests {
    use super::warning_diagnostics;

    #[test]
    fn exact_receipt_rejects_missing_wrong_or_repeated_success_records() {
        let selectors = std::collections::BTreeSet::from(["a".to_owned(), "b".to_owned()]);
        for (lines, expected) in [
            ("test a ... ok\ntest b ... ok\n", true),
            ("test a ... ok\n", false),
            ("test a ... ok\ntest wrong ... ok\n", false),
            ("test a ... ok\ntest b ... ok\ntest wrong ... ok\n", false),
            ("test a ... ok\ntest b ... ok\ntest a ... ok\n", false),
        ] {
            let output = format!(
                "{lines}test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n"
            );
            let (_, complete, _, _) = super::relay(
                std::io::BufReader::new(output.as_bytes()),
                std::io::sink(),
                true,
                Some(selectors.clone()),
            )
            .unwrap();
            assert_eq!(complete, expected, "{lines}");
        }
    }

    #[test]
    fn recognizes_existing_warning_prefixes_without_plain_word_matches() {
        let diagnostics = warning_diagnostics(
            " warning[clippy::all]: lint\nWARNING: tool warning\n::warning file=x::x\n(node:42) [DEP0040] DeprecationWarning: api\nfile.py:12: FutureWarning: api\nplain warning word\n",
        );
        assert_eq!(diagnostics.len(), 5);
    }

    #[test]
    fn local_soft_process_diagnostic_is_not_a_build_warning() {
        assert!(
            warning_diagnostics(
                "local process diagnostic [performance budget] AC-PERF-001: 可能存在性能问题：文档验收 CLI 调用次数；实际值 3，参考值 2。建议 Agent 调查，例如检查是否存在重复调用。\n"
            )
            .is_empty()
        );
    }
}
