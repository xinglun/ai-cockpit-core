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
        (
            "CARGO_TARGET_DIR".into(),
            scratch.path().join("target").into(),
        ),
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
}
