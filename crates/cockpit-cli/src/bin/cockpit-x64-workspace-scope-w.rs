use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, sync::Arc};

use anyhow::{Context, Result, ensure};
use cockpit_verification::{
    OwnerInterruptionGuard, VerificationCommand, VerificationReusePolicy,
    VerificationSupervisorLaunch, execute_bounded_with_process_observer_and_start_gate_supervised,
    task_output_capture_paths,
};
use sha2::{Digest, Sha256};

const HEAD: &str = "49717dab5dcd06e1ce36fe9f9f4bd9c446cc8c27";
const GATE: &str = "ci_workspace_coverage_regression";
const CASE: &str = "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution";
const MAX: u64 = 4 * 1024 * 1024;
const ARGS: &[&str] = &[
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--test",
    "gate_plan",
    CASE,
    "--",
    "--test-threads=1",
];

fn regular(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && fs::symlink_metadata(path)?.is_file()
    );
    Ok(())
}

fn directory(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && fs::symlink_metadata(path)?.is_dir()
    );
    Ok(())
}

fn read_stream(path: &Path, len: u64, digest: &str) -> Result<String> {
    regular(path)?;
    ensure!(len <= MAX);
    let mut file = fs::File::open(path)?;
    ensure!(file.metadata()?.len() == len && file.stream_position()? == 0);
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len);
    let actual = format!("{:x}", Sha256::digest(&bytes));
    ensure!(digest.strip_prefix("sha256:").unwrap_or(digest) == actual);
    Ok(String::from_utf8(bytes)?)
}

fn locate(stdout: &str, stderr: &str) -> Option<u16> {
    if stdout.len() > 65536
        || stderr.len() > 65536
        || !stdout.ends_with('\n')
        || !stderr.ends_with('\n')
    {
        return None;
    }
    if [stdout, stderr].into_iter().any(|s| {
        s.lines()
            .enumerate()
            .any(|(i, l)| i >= 1024 || l.len() > 2048)
    }) {
        return None;
    }
    let verdict = format!("test {CASE} ... FAILED");
    let mut start = None;
    let mut end = None;
    let mut marks = 0usize;
    let mut line = None;
    let panic = format!("thread '{CASE}' (");
    for (i, row) in stdout.lines().enumerate() {
        if row.starts_with("running ") && (row.ends_with(" test") || row.ends_with(" tests")) {
            if start.replace(i).is_some() || row != "running 1 test" {
                return None;
            }
        }
        if row == verdict {
            if start.is_none() || end.is_some() {
                return None;
            }
            marks += 1;
        }
        if row.starts_with("test result: ") {
            if end.replace(i).is_some() || !failed_footer(row) {
                return None;
            }
        }
        if let Some(rest) = row.strip_prefix(&panic) {
            let (pid, file) =
                rest.split_once(") panicked at crates/cockpit-cli/tests/gate_plan.rs:")?;
            let (n, col) = file.strip_suffix(':')?.split_once(':')?;
            let n = digits(n)?.parse::<u16>().ok()?;
            digits(pid)?;
            digits(col)?;
            if !(560..=1024).contains(&n)
                || start.is_none()
                || end.is_some()
                || marks != 1
                || line.replace(n).is_some()
            {
                return None;
            }
        }
    }
    if marks != 1
        || start? >= end?
        || !stdout
            .lines()
            .rfind(|row| !row.trim().is_empty())
            .is_some_and(failed_footer)
        || stderr
            .lines()
            .filter(|l| l.starts_with("error: test failed, to rerun pass "))
            .collect::<Vec<_>>()
            != ["error: test failed, to rerun pass \u{60}-p cockpit-cli --test gate_plan\u{60}"]
    {
        return None;
    }
    line
}

fn quoted(text: &str) -> Option<(String, &str)> {
    let text = text.strip_prefix('"')?;
    let bytes = text.as_bytes();
    let mut decoded = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        match b {
            b'"' => return Some((String::from_utf8(decoded).ok()?, &text[i..])),
            b'\\' => {
                let escaped = *bytes.get(i)?;
                i += 1;
                decoded.push(match escaped {
                    b'\\' | b'"' => escaped,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'0' => 0,
                    b'x' => {
                        let a = char::from(*bytes.get(i)?).to_digit(16)?;
                        let b = char::from(*bytes.get(i + 1)?).to_digit(16)?;
                        i += 2;
                        ((a << 4) | b) as u8
                    }
                    _ => return None,
                });
            }
            0..=31 | 127 => return None,
            _ => decoded.push(b),
        }
    }
    None
}

fn detail_category(detail: &str, preceding: &[&str]) -> Option<&'static str> {
    const WORDS: &[(&str, &[&str])] = &[
        (
            "route",
            &[
                "hosted package execution does not bind the selected gate",
                "hosted package execution did not authenticate a same-job receipt",
                "hosted receipt changed during route validation",
                "gate plan receipt does not match current repository facts",
            ],
        ),
        (
            "receipt",
            &[
                "hosted workspace package coverage did not authenticate a receipt",
                "hosted artifact and workspace receipt differ",
                "hosted receipt bytes differ across worktrees",
                "hosted orchestration does not bind the current passed receipt",
                "hosted output is not bound to the current Linux CI job",
                "hosted job and worktree HEAD identities differ",
                "hosted orchestration path is not the canonical same-job artifact",
                "hosted verification repository identity is invalid",
            ],
        ),
        (
            "observer_file_bounds",
            &["pinned process observer is not a bounded regular executable"],
        ),
        (
            "observer_path",
            &[
                "pinned process observer path is not canonical",
                "resolve pinned process observer",
            ],
        ),
        (
            "observer_mode",
            &["pinned process observer is not executable"],
        ),
        ("observer_open", &["open pinned process observer"]),
        (
            "observer_metadata",
            &["read pinned process observer metadata"],
        ),
        ("observer_read", &["read pinned process observer"]),
        (
            "observer_rustc_target",
            &[
                "rustc target configuration query failed",
                "start rustc target configuration query",
            ],
        ),
        (
            "observer_cargo_home",
            &["resolve Cargo home for runner configuration"],
        ),
        (
            "inventory",
            &["authenticated workspace coverage does not match the current inventory"],
        ),
        ("execution", &["execute bounded workspace test groups"]),
        (
            "coverage_report",
            &["authenticated workspace package coverage failed"],
        ),
    ];
    fn starts(line: &str, marker: &str) -> bool {
        line == marker
            || line
                .strip_prefix(marker)
                .is_some_and(|tail| tail.starts_with(": "))
    }
    let mut categories = WORDS
        .iter()
        .filter_map(|(phase, phrases)| phrases.iter().any(|p| starts(detail, p)).then_some(*phase));
    let phase = categories.next().unwrap_or("unclassified");
    if categories.next().is_some()
        || WORDS
            .iter()
            .filter(|(other, _)| *other != phase)
            .flat_map(|(_, words)| words.iter())
            .any(|marker| {
                detail
                    .match_indices(marker)
                    .any(|(i, _)| i > 0 && starts(&detail[i..], marker))
            })
        || preceding.iter().any(|line| {
            WORDS
                .iter()
                .flat_map(|(_, words)| words.iter())
                .any(|p| starts(line, p))
        })
    {
        return None;
    }
    if preceding.iter().any(|line| {
        starts(line, "write package report") || starts(line, "create package report directory")
    }) {
        return (phase == "coverage_report").then_some("report_write");
    }
    Some(phase)
}

fn nested_phase(row: &str) -> Option<(&'static str, u16, &'static str)> {
    if row.len() > 2048 {
        return None;
    }
    let row = row.strip_prefix("Output { status: ExitStatus(unix_wait_status(")?;
    let (status, row) = row.split_once(")), stdout: ")?;
    let status = digits(status)?.parse::<u16>().ok()?;
    let (stdout, row) = quoted(row)?;
    let (stderr, row) = quoted(row.strip_prefix(", stderr: ")?)?;
    if row != " }"
        || [stdout.as_str(), stderr.as_str()].into_iter().any(|s| {
            s.bytes()
                .any(|b| b < 32 && !matches!(b, b'\n' | b'\r' | b'\t'))
        })
    {
        return None;
    }
    let signal = status & 0x7f;
    if signal != 0 {
        return (signal <= 64 && status <= 0xff).then_some(("signal", signal, "unclassified"));
    }
    if status & 0xff != 0 || status == 0 {
        return None;
    }
    let code = status >> 8;
    if code != 2 {
        return Some(("exit", code, "unclassified"));
    }
    let rows = stderr.strip_suffix('\n')?.split('\n').collect::<Vec<_>>();
    let [preceding @ .., payload, detail] = rows.as_slice() else {
        return None;
    };
    if preceding
        .iter()
        .any(|line| line.trim_start().starts_with('{'))
    {
        return None;
    }
    let expected =
        serde_json::to_string(&cockpit_verification::gate_plan::failure_metadata(detail)).ok()?;
    if *payload != expected || detail.is_empty() {
        return None;
    }
    Some(("exit", code, detail_category(detail, preceding)?))
}

fn nested_at_proven_assertion(stdout: &str) -> Option<(&'static str, u16, &'static str)> {
    let panic_prefix = format!("thread '{CASE}' (");
    let mut lines = stdout.lines();
    let header = lines.find(|line| line.starts_with(&panic_prefix))?;
    let (_, at) = header.split_once(") panicked at crates/cockpit-cli/tests/gate_plan.rs:977:")?;
    digits(at.strip_suffix(':')?)?;
    let row = lines.next()?;
    if lines.any(|line| line.starts_with("Output {"))
        || stdout
            .lines()
            .filter(|line| line.starts_with("Output {"))
            .count()
            != 1
    {
        return None;
    }
    nested_phase(row)
}

fn is_native_linux_x64_elf(header: &[u8; 20]) -> bool {
    header[..7] == *b"\x7fELF\x02\x01\x01"
        && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
        && u16::from_le_bytes([header[18], header[19]]) == 62
}

#[cfg(unix)]
fn top_level_observer_size(target: &Path) -> Option<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    const REVIEWED_NATIVE_OBSERVER_LIMIT: u64 = 64 * 1024 * 1024;
    let observer = target.join("debug/cockpit-process-observer-test-runner");
    regular(&observer).ok()?;
    let mut file = fs::File::open(observer).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
        return None;
    }
    let mut header = [0; 20];
    file.read_exact(&mut header).ok()?;
    if !is_native_linux_x64_elf(&header) {
        return None;
    }
    Some(if metadata.len() > REVIEWED_NATIVE_OBSERVER_LIMIT {
        "over_limit"
    } else {
        "within_limit"
    })
}

#[cfg(not(unix))]
fn top_level_observer_size(_: &Path) -> Option<&'static str> {
    None
}

fn digits(value: &str) -> Option<&str> {
    (!value.is_empty() && value.len() <= 16 && value.bytes().all(|b| b.is_ascii_digit()))
        .then_some(value)
}

fn failed_footer(row: &str) -> bool {
    row.strip_prefix("test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; ")
        .and_then(|rest| rest.split_once(" filtered out; finished in "))
        .and_then(|(n, time)| Some((digits(n)?, time.strip_suffix('s')?.split_once('.')?)))
        .is_some_and(|(_, (s, frac))| digits(s).is_some() && digits(frac).is_some())
}

fn run() -> Result<&'static str> {
    ensure!(cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )));
    let mut paths = env::args_os().skip(1).map(PathBuf::from);
    let source = paths.next().context("source")?;
    let cargo = paths.next().context("cargo")?;
    let cargo_home = paths.next().context("cargo home")?;
    let rustup_home = paths.next().context("rustup home")?;
    ensure!(paths.next().is_none());
    for path in [&source, &cargo_home, &rustup_home] {
        directory(path)?;
    }
    ensure!(
        !cargo.starts_with(&source)
            && !cargo_home.starts_with(&source)
            && !source.starts_with(&cargo_home)
            && !rustup_home.starts_with(&source)
            && !source.starts_with(&rustup_home)
    );
    ensure!(cargo.file_name().is_some_and(|n| n == "cargo"));
    regular(&cargo)?;
    regular(&cargo.with_file_name("rustc"))?;
    for name in ["credentials", "credentials.toml", "config", "config.toml"] {
        ensure!(
            matches!(fs::symlink_metadata(cargo_home.join(name)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        );
    }
    let guard = OwnerInterruptionGuard::install()?;
    let scratch = tempfile::tempdir_in("/tmp")?;
    let target = scratch.path().join("target");
    ensure!(
        matches!(fs::symlink_metadata(&target), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    );
    let capture = scratch.path().join("capture");
    fs::create_dir(&capture)?;
    let path = env::join_paths([
        cargo.parent().context("pin")?,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let command = VerificationCommand::new(
        GATE,
        cargo.to_str().context("path")?,
        ARGS.iter().map(|s| (*s).to_string()).collect(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(&source)
    .with_cleared_environment()
    .with_environment(vec![
        ("PATH".into(), path),
        ("HOME".into(), scratch.path().into()),
        ("TMPDIR".into(), scratch.path().into()),
        ("CARGO_HOME".into(), cargo_home.into()),
        ("RUSTUP_HOME".into(), rustup_home.into()),
        ("RUSTUP_AUTO_INSTALL".into(), "0".into()),
        ("CARGO_NET_OFFLINE".into(), "true".into()),
        ("CARGO_TARGET_DIR".into(), target.as_os_str().into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_NO_LAZY_FETCH".into(), "1".into()),
        ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
    ])
    .with_timeout_seconds(900);
    let digest = command.command_digest();
    let runtime = env::current_exe()?.with_file_name("ai-cockpit");
    regular(&runtime)?;
    let deadline = Instant::now() + Duration::from_secs(900);
    let result = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_, _, _| Ok(()),
        Arc::new(|_, spawn| spawn()),
        VerificationSupervisorLaunch::new(runtime, vec!["__verification-supervisor".into()])
            .with_owner_deadline(deadline)
            .with_task_output_capture(capture.clone(), MAX),
    )?;
    let [record] = result.execution_records.as_slice() else {
        return Ok("unconfirmed");
    };
    if guard.signal().is_some()
        || record.node_id != GATE
        || record.command_digest != digest
        || !record.spawned
        || record.unmanaged_descendants_unproved
        || record.cleanup_uncertainty.is_some()
    {
        return Ok("unconfirmed");
    }
    if record.timed_out {
        return Ok("timeout");
    }
    let Some(streams) = record.task_output_capture.as_ref() else {
        return Ok("capture");
    };
    if !streams.complete
        || streams.max_bytes > MAX
        || !streams.stdout.complete
        || !streams.stderr.complete
        || streams.stdout.failure.is_some()
        || streams.stderr.failure.is_some()
        || !streams
            .stdout
            .bytes_written
            .checked_add(streams.stderr.bytes_written)
            .is_some_and(|n| n <= MAX)
    {
        return Ok("capture");
    }
    let (out, err) = task_output_capture_paths(&capture, &record.node_id);
    let stdout = read_stream(&out, streams.stdout.bytes_written, &streams.stdout.sha256)?;
    let stderr = read_stream(&err, streams.stderr.bytes_written, &streams.stderr.sha256)?;
    match (record.exit_code, record.termination_signal) {
        (Some(101), None) => {
            if let Some(line) = locate(&stdout, &stderr) {
                println!(
                    "x64_scope_assertion candidate={HEAD} gate={GATE} exit=101 line={line} formal=false cold=true"
                );
                if line == 977 {
                    if let Some((kind, value, phase)) = nested_at_proven_assertion(&stdout) {
                        let top_level_size = if phase.starts_with("observer_") {
                            top_level_observer_size(&target).unwrap_or("unconfirmed")
                        } else {
                            "unconfirmed"
                        };
                        println!(
                            "x64_scope_nested candidate={HEAD} gate={GATE} kind={kind} value={value} phase={phase} top_level_size={top_level_size} formal=false cold=true"
                        );
                    }
                }
                return Ok("assertion_located");
            }
            Ok("exit101_unlocalized")
        }
        (Some(0), None) if record.passed => Ok("no_reproduction"),
        (Some(_), None) => Ok("other_exit"),
        (None, Some(_)) => Ok("signal"),
        _ => Ok("unconfirmed"),
    }
}

fn main() {
    let phase = run().unwrap_or("withheld");
    println!(
        "x64_scope_terminal candidate={HEAD} gate={GATE} phase={phase} formal=false cold=true"
    );
    if phase != "no_reproduction" {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_outer_assertion_locator_refuses_ambiguity() {
        let panic = format!(
            "thread '{CASE}' (8334) panicked at crates/cockpit-cli/tests/gate_plan.rs:819:9:"
        );
        let footer = "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 43 filtered out; finished in 2.60s";
        let good = format!(
            "\nrunning 1 test\ntest {CASE} ... FAILED\n\nfailures:\n{panic}\nassertion\n\n{footer}\n\n"
        );
        let stderr =
            "error: test failed, to rerun pass \u{60}-p cockpit-cli --test gate_plan\u{60}\n";
        assert_eq!(locate(&good, stderr), Some(819));
        for bad in [
            good.replace("running 1 test", "running 2 tests"),
            good.replace("819", "1200"),
            good.replace("gate_plan.rs", "foreign.rs"),
            good.replace(&panic, &format!("{panic}\n{panic}")),
            format!("{good}{footer}\n"),
            good.trim_end().into(),
        ] {
            assert_eq!(locate(&bad, stderr), None);
        }
        for bad in [
            format!("{stderr}{stderr}"),
            stderr.replace("--test gate_plan", "--test foreign"),
        ] {
            assert_eq!(locate(&good, &bad), None);
        }
    }
    #[test]
    #[cfg(unix)]
    fn nested_output_is_exact_actual_debug_and_never_exports_payload() {
        let detail = "authenticated workspace package coverage failed";
        let payload =
            serde_json::to_string(&cockpit_verification::gate_plan::failure_metadata(detail))
                .unwrap();
        let output = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s\\n%s\\n' \"$1\" \"$2\" >&2; exit 2",
                "synthetic",
                &payload,
                detail,
            ])
            .output()
            .unwrap();
        let row = format!("{output:?}");
        let panic = format!(
            "thread '{CASE}' (42) panicked at crates/cockpit-cli/tests/gate_plan.rs:977:9:"
        );
        assert_eq!(nested_phase(&row), Some(("exit", 2, "coverage_report")));
        assert_eq!(
            nested_at_proven_assertion(&format!("{panic}\n{row}\n")),
            Some(("exit", 2, "coverage_report"))
        );
        assert_eq!(
            nested_at_proven_assertion(&format!("{panic}\n{row}\n{row}\n")),
            None
        );
        assert_eq!(
            nested_at_proven_assertion(&format!("{panic}\n\n{row}\n")),
            None
        );
        assert_eq!(
            nested_at_proven_assertion(&format!("{}\n{row}\n", panic.replace("977", "978"))),
            None
        );
        for invalid in [
            row.replace("unix_wait_status(512)", "unix_wait_status(0)"),
            row.replace("unix_wait_status(512)", "unix_wait_status(127)"),
            row.replace("unix_wait_status(512)", "unix_wait_status(265)"),
            row.replace("quality_route_failed", "made_up"),
            row.replace(
                detail,
                &format!("{detail}: hosted package execution does not bind the selected gate"),
            ),
            format!("{row} trailing"),
            row.replace("stdout: \"\"", "stdout: \"\\x00\""),
            row.replace(detail, &"a".repeat(2049)),
        ] {
            assert_eq!(nested_phase(&invalid), None, "invalid frame admitted");
        }
        assert_eq!(
            nested_phase(&row.replace("unix_wait_status(512)", "unix_wait_status(9)")),
            Some(("signal", 9, "unclassified"))
        );
        let valid_unknown = row.replace(detail, "new deliberately unclassified cause");
        assert_eq!(
            nested_phase(&valid_unknown),
            Some(("exit", 2, "unclassified"))
        );
        let report_write =
            row.replace("stderr: \"", "stderr: \"write package report: synthetic\\n");
        assert_eq!(
            nested_phase(&report_write),
            Some(("exit", 2, "report_write"))
        );
        let duplicate_metadata = row.replace("stderr: \"", "stderr: \"{}\\n");
        assert_eq!(nested_phase(&duplicate_metadata), None);
        let mixed_phase = row.replace(
            "stderr: \"",
            "stderr: \"execute bounded workspace test groups\\n",
        );
        assert_eq!(nested_phase(&mixed_phase), None);
    }
    #[test]
    #[cfg(unix)]
    fn observer_classification_and_top_level_limit_are_independent() {
        use std::io::Write;
        use std::os::unix::fs::{PermissionsExt, symlink};

        let fixture = tempfile::tempdir().unwrap();
        let target = fixture.path().canonicalize().unwrap();
        fs::create_dir(target.join("debug")).unwrap();
        let file = target.join("debug/cockpit-process-observer-test-runner");
        let mut executable = fs::File::create(&file).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        let mut header = [0_u8; 20];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[16] = 3;
        header[18] = 62;
        executable.write_all(&header).unwrap();
        executable.set_len(64 * 1024 * 1024).unwrap();
        assert_eq!(top_level_observer_size(&target), Some("within_limit"));
        executable.set_len(64 * 1024 * 1024 + 1).unwrap();
        assert_eq!(top_level_observer_size(&target), Some("over_limit"));
        let outside = target.join("outside");
        fs::rename(&file, &outside).unwrap();
        symlink(&outside, &file).unwrap();
        assert_eq!(top_level_observer_size(&target), None);

        for (detail, category) in [
            (
                "pinned process observer is not a bounded regular executable",
                "observer_file_bounds",
            ),
            (
                "read pinned process observer metadata: synthetic",
                "observer_metadata",
            ),
            ("read pinned process observer: synthetic", "observer_read"),
            (
                "rustc target configuration query failed: synthetic",
                "observer_rustc_target",
            ),
        ] {
            assert_eq!(detail_category(detail, &[]), Some(category));
        }
        assert_eq!(
            detail_category(
                "open pinned process observer: read pinned process observer metadata: synthetic",
                &[]
            ),
            None
        );
    }
}
