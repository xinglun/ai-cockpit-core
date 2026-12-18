#[path = "../../cockpit-verification/src/workflow_structure/windows_agent_adapter_failure_phase.rs"]
pub(crate) mod windows_agent_adapter_failure_phase;
#[path = "no_warnings/windows_agent_phase.rs"]
mod windows_agent_phase;

#[path = "ci_failure_record.rs"]
pub(crate) mod ci_failure_record;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    run_scoped(arguments, false)
}

pub(crate) fn run_scoped(
    arguments: impl IntoIterator<Item = OsString>,
    allow_owned_adapter: bool,
) -> i32 {
    let mut arguments = arguments.into_iter();
    let Some(first) = arguments.next() else {
        eprintln!("a quality command is required");
        return 1;
    };

    if first == windows_agent_adapter_failure_phase::WARNING_MODE {
        if allow_owned_adapter && cfg!(target_os = "windows") {
            return run_owned_windows_agent_adapter(std::iter::once(first).chain(arguments));
        }
        return 1;
    }

    if first == "--check-log" {
        return check_log(arguments);
    }
    if first == "--scan-stdin" {
        return scan_stdin(arguments);
    }

    let require_test_result = first == "--require-test-result";
    if require_test_result && arguments.next().as_deref() != Some(std::ffi::OsStr::new("--")) {
        eprintln!("--require-test-result requires -- and one test command");
        return 1;
    }
    let mut command = Vec::new();
    if first != "--" && !require_test_result {
        command.push(first);
    }
    command.extend(arguments);
    if command.is_empty() {
        eprintln!("a quality command is required");
        return 1;
    }
    let selectors = match cargo_exact_selectors(&command) {
        Ok(selectors) => selectors,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    run_command(command, require_test_result, selectors, None)
}

fn run_owned_windows_agent_adapter(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    use windows_agent_adapter_failure_phase::{ARGV, WARNING_MODE};
    let mut arguments = arguments.into_iter();
    let observed = arguments.next().as_deref() == Some(std::ffi::OsStr::new(WARNING_MODE));
    let expected = ["--require-test-result", "--", "cargo"]
        .into_iter()
        .chain(ARGV.split_ascii_whitespace());
    let command: Vec<_> = arguments.collect();
    if !observed
        || !command
            .iter()
            .map(OsString::as_os_str)
            .eq(expected.map(std::ffi::OsStr::new))
    {
        return 1;
    }
    run_command(
        command.into_iter().skip(2).collect(),
        true,
        None,
        Some(WARNING_MODE),
    )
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
    owned_mode: Option<&str>,
) -> i32 {
    let require_test_result = require_test_result || exact_selectors.is_some();
    let process = match Command::new(&command[0])
        .args(&command[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(process) => process,
        Err(error) => {
            ci_failure_record::record("quality_command", None, "spawn_failed", None, &[], false);
            eprintln!("start quality command: {error}");
            return 1;
        }
    };
    use windows_agent_adapter_failure_phase::{ARGV, WARNING_MODE};
    let exact = std::iter::once("cargo").chain(ARGV.split_ascii_whitespace());
    if owned_mode == Some(WARNING_MODE)
        && command
            .iter()
            .map(OsString::as_os_str)
            .eq(exact.map(std::ffi::OsStr::new))
    {
        finish_with_agent_failure_phase(process, require_test_result, exact_selectors, true, None)
    } else {
        finish_spawned_command(process, require_test_result, exact_selectors)
    }
}
pub(crate) fn finish_spawned_command(
    process: std::process::Child,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
) -> i32 {
    finish_spawned_command_with_status(process, require_test_result, exact_selectors).0
}

pub(crate) fn finish_spawned_command_with_status(
    process: std::process::Child,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
) -> (i32, Option<std::process::ExitStatus>) {
    let mut direct = None;
    let code = finish_with_agent_failure_phase(
        process,
        require_test_result,
        exact_selectors,
        false,
        Some(&mut direct),
    );
    (code, direct)
}

fn finish_with_agent_failure_phase(
    mut process: std::process::Child,
    require_test_result: bool,
    exact_selectors: Option<BTreeSet<String>>,
    observe_agent_failure: bool,
    direct: Option<&mut Option<std::process::ExitStatus>>,
) -> i32 {
    let stdout = process.stdout.take().expect("piped stdout exists");
    let stderr = process.stderr.take().expect("piped stderr exists");
    let stdout_thread = thread::spawn(move || {
        relay(
            BufReader::new(stdout),
            io::stdout(),
            require_test_result,
            exact_selectors,
            observe_agent_failure.then_some(true),
        )
    });
    let stderr_thread = thread::spawn(move || {
        relay(
            BufReader::new(stderr),
            io::stderr(),
            false,
            None,
            observe_agent_failure.then_some(false),
        )
    });
    let status = match process.wait() {
        Ok(status) => status,
        Err(error) => {
            ci_failure_record::record("quality_command", None, "wait_failed", None, &[], false);
            eprintln!("wait for quality command: {error}");
            return 1;
        }
    };
    if let Some(direct) = direct {
        *direct = Some(status);
    }
    let stdout_result = stdout_thread.join();
    let stderr_result = stderr_thread.join();
    let child_code = child_exit_code(&status);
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
            stdout_cases.map_or(&[], |observation| observation.failed_cases.as_slice()),
            stdout_cases.is_some_and(|observation| observation.failed_cases_truncated),
        );
        if observe_agent_failure
            && let (Ok(Ok(out)), Ok(Ok(err))) = (&stdout_result, &stderr_result)
            && let Some(phase) =
                windows_agent_phase::Markers::project(&out.agent_markers, &err.agent_markers)
            && let Some(transport) = phase.encode_inner(child_code)
        {
            return transport;
        }
        if observe_agent_failure
            && windows_agent_adapter_failure_phase::Phase::decode_inner(child_code).is_some()
        {
            return -1;
        }
        return child_code;
    }
    let mut diagnostics = Vec::new();
    let mut relay_failed = false;
    for (index, result) in [stdout_result, stderr_result].into_iter().enumerate() {
        match result {
            Ok(Ok(mut observation)) => {
                diagnostics.append(&mut observation.warnings);
                if index == 0 && require_test_result && !observation.test_result_confirmed {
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
        return 1;
    }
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

struct RelayObservation {
    warnings: Vec<String>,
    test_result_confirmed: bool,
    failed_cases: Vec<String>,
    failed_cases_truncated: bool,
    agent_markers: windows_agent_phase::Markers,
}

fn relay<R: Read, W: Write>(
    mut reader: BufReader<R>,
    mut writer: W,
    require_test_result: bool,
    mut exact_selectors: Option<BTreeSet<String>>,
    agent_stream: Option<bool>,
) -> io::Result<RelayObservation> {
    let mut diagnostics = Vec::new();
    let mut agent_markers = windows_agent_phase::Markers::default();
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
        diagnostics.extend(warning_diagnostics(line));
        if let Some(stdout) = agent_stream {
            agent_markers.add(line, stdout);
        }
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
    Ok(RelayObservation {
        warnings: diagnostics,
        test_result_confirmed: final_test_result && !unexpected_test_record,
        failed_cases,
        failed_cases_truncated: truncated,
        agent_markers,
    })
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
            let observation = super::relay(
                std::io::BufReader::new(output.as_bytes()),
                std::io::sink(),
                true,
                Some(selectors.clone()),
                None,
            )
            .unwrap();
            assert_eq!(observation.test_result_confirmed, expected, "{lines}");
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
