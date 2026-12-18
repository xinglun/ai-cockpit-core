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

const HEAD: &str = "cd5671518a24df6386a288797ac3d4f91da77b36";
const MAX: u64 = 4 * 1024 * 1024;
const PRECHECKS: &[&str] = &[
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--test",
    "repository_prechecks_regression",
    "--",
    "--test-threads=1",
];
const CONVERGENCE: &[&str] = &[
    "run",
    "--locked",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--",
    "__workflow-source-facts",
    "--repo",
    ".",
    "full-shared-convergence",
];
const CONVERGENCE_DONE: &str = "workflow convergence policy regression passed";

const PRECHECKS_FIXTURE: &str = "repository_precheck::cargo_regression::tests::wrapper_distinguishes_missing_exact_empty_suite_and_native_success";
const PRECHECKS_OWNED: &str = "local_repository_gates::hosted::release_tests_source::real_common_registered_cargo_runs_exact_fixture_and_refuses_zero_selected";
const PRECHECKS_INTEGRATION: &str = "source_precheck_runs_workflow_convergence_without_python";

fn decimal(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit())
}

fn fixture_terminal(line: &str, exact_counts: &str) -> bool {
    line.strip_prefix(exact_counts)
        .and_then(|time| time.strip_suffix('s'))
        .and_then(|time| time.split_once('.'))
        .is_some_and(|(seconds, fraction)| decimal(seconds) && fraction.len() == 2 && decimal(fraction))
}

fn fixture_panic_site(line: &str) -> bool {
    line.strip_prefix("thread 'real_failure' (")
        .and_then(|tail| tail.strip_suffix(") panicked at tests/named.rs:2:29:"))
        .is_some_and(decimal)
}

fn fixture_nested_frames(lines: &[&str]) -> bool {
    let content = lines.iter().copied().filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let [
        "running 0 tests", missing, "running 0 tests", empty,
        "running 1 test", "test chosen ... ok", chosen,
        "running 1 test", "test real_failure ... FAILED", "failures:",
        "---- real_failure stdout ----", panic,
        "assertion `left == right` failed", "  left: false", " right: true",
        "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace",
        "failures:", "    real_failure", failed,
    ] = content.as_slice() else {
        return false;
    };
    fixture_panic_site(panic)
        && fixture_terminal(missing, "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in ")
        && fixture_terminal(empty, "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in ")
        && fixture_terminal(chosen, "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in ")
        && fixture_terminal(failed, "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 1 filtered out; finished in ")
}

fn prechecks_outer_stdout(stdout: &str) -> Result<std::borrow::Cow<'_, str>, &'static str> {
    let prefix = format!("test {PRECHECKS_FIXTURE} ... ");
    let mut lines = stdout.lines();
    let mut outer = String::with_capacity(stdout.len());
    let mut projected = false;
    while let Some(line) = lines.next() {
        if line == prefix {
            if projected {
                return Err("fixture_frame");
            }
            let mut block = Vec::with_capacity(32);
            for nested in lines.by_ref() {
                if nested == "ok" {
                    break;
                }
                if block.len() == 40 || nested.len() > 256 {
                    return Err("fixture_frame");
                }
                block.push(nested);
            }
            if lines.clone().next().is_none() || !fixture_nested_frames(&block) {
                return Err("fixture_frame");
            }
            outer.push_str(&prefix);
            outer.push_str("ok\n");
            projected = true;
        } else {
            outer.push_str(line);
            outer.push('\n');
        }
    }
    Ok(if projected {
        std::borrow::Cow::Owned(outer)
    } else {
        std::borrow::Cow::Borrowed(stdout)
    })
}

#[derive(Clone, Copy)]
enum Role {
    Prechecks,
    Convergence,
}

impl Role {
    fn gate(self) -> &'static str {
        match self {
            Self::Prechecks => "ci_repository_prechecks_regression",
            Self::Convergence => "ci_workflow_convergence",
        }
    }

    fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::Prechecks => PRECHECKS,
            Self::Convergence => CONVERGENCE,
        }
    }

    fn from_role(value: &std::ffi::OsStr) -> Option<Self> {
        match value.to_str()? {
            "prechecks" => Some(Self::Prechecks),
            "convergence" => Some(Self::Convergence),
            _ => None,
        }
    }

    fn success(self, stdout: &str, stderr: &str) -> Result<(u16, usize), &'static str> {
        use cockpit_verification::cargo_suite_evidence::{
            cargo_test_suites, selector_has_unique_successful_verdict,
            suite_has_consistent_successful_terminal,
        };
        if stdout.len() > 320 * 1024
            || stderr.len() > 128 * 1024
            || !stdout.ends_with('\n')
            || (!stderr.is_empty() && !stderr.ends_with('\n'))
        {
            return Err("capture_shape");
        }
        if stdout
            .lines()
            .chain(stderr.lines())
            .any(|line| line.trim_start().starts_with("warning:"))
        {
            return Err("warning");
        }
        let projected;
        let stdout = if matches!(self, Self::Prechecks) {
            projected = prechecks_outer_stdout(stdout)?;
            projected.as_ref()
        } else {
            stdout
        };
        let (suites, malformed) = cargo_test_suites(stdout);
        let last = stdout.lines().rfind(|line| !line.trim().is_empty()).ok_or("terminal_boundary")?;
        if malformed {
            return Err("malformed_frames");
        }
        if !suites.iter().all(|suite| {
            suite_has_consistent_successful_terminal(suite) && suite.has_passing_terminal()
        }) {
            return Err("inconsistent_frame");
        }
        match self {
            Self::Prechecks => {
                if suites.len() != 2 {
                    return Err("suite_count");
                }
                if !last.starts_with("test result: ok. ") {
                    return Err("terminal_boundary");
                }
                for (index, selector) in [
                    (0, PRECHECKS_FIXTURE),
                    (0, PRECHECKS_OWNED),
                    (1, PRECHECKS_INTEGRATION),
                ] {
                    if !selector_has_unique_successful_verdict(&suites, selector)
                        || !selector_has_unique_successful_verdict(&suites[index..=index], selector)
                    {
                        return Err("selector");
                    }
                }
            }
            Self::Convergence => {
                if !(8..=32).contains(&suites.len())
                    || last != CONVERGENCE_DONE
                    || stdout
                        .lines()
                        .filter(|line| *line == CONVERGENCE_DONE)
                        .count()
                        != 1
                    || ![
                        "workflow_convergence_exercises_native_local_gate_reports",
                        "current_repository_route_binds_inventory_and_rejects_retired_tiers",
                        "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution",
                    ]
                    .into_iter()
                    .all(|selector| selector_has_unique_successful_verdict(&suites, selector))
                {
                    return Err("terminal_boundary");
                }
            }
        }
        let mut passed = 0u16;
        for line in stdout
            .lines()
            .filter(|line| line.starts_with("test result: "))
        {
            let count = line
                .strip_prefix("test result: ok. ").ok_or("count")?
                .split_once(" passed; ").ok_or("count")?
                .0;
            if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
                return Err("count");
            }
            passed = passed.checked_add(count.parse::<u16>().map_err(|_| "count")?).ok_or("count")?;
        }
        (passed > 0 && passed <= 4096).then_some((passed, suites.len())).ok_or("count")
    }

    fn failed_child(self, stdout: &str, stderr: &str) -> &'static str {
        use cockpit_verification::cargo_suite_evidence::single_reported_failed_suite;
        if stderr.len() > 128 * 1024 || !stderr.ends_with('\n') || !stdout.ends_with('\n') {
            return "unknown";
        }
        let mut hints = stderr.lines().filter_map(|line| {
            line.strip_prefix("error: test failed, to rerun pass \u{60}")
                .and_then(|v| v.strip_suffix('\u{60}'))
        });
        let (Some(hint), None) = (hints.next(), hints.next()) else {
            return "unknown";
        };
        if single_reported_failed_suite(stdout) {
            match (self, hint) {
                (Self::Prechecks, "-p cockpit-cli --bin ai-cockpit") => "prechecks_unit",
                (Self::Prechecks, "-p cockpit-cli --test repository_prechecks_regression") => {
                    "prechecks_integration"
                }
                (Self::Convergence, "-p cockpit-cli --test windows_suite_aggregation") => {
                    "windows_aggregation"
                }
                (Self::Convergence, "-p cockpit-cli --test impact_plan") => "impact_plan",
                (Self::Convergence, "-p cockpit-cli --test workflow_static_policy") => {
                    "workflow_static"
                }
                (Self::Convergence, "-p cockpit-cli --test workflow_dynamic_convergence") => {
                    "workflow_dynamic"
                }
                (Self::Convergence, "-p cockpit-cli --test gate_plan") => "gate_plan",
                (Self::Convergence, "-p cockpit-verification --test gate_plan_parity") => {
                    "gate_plan_parity"
                }
                (Self::Convergence, "-p cockpit-verification --lib") => "verification_library",
                _ => "unknown",
            }
        } else {
            "unknown"
        }
    }

    fn terminal(self, phase: &str, exit: &str, child: &str, passed: u16, suites: usize, detail: &str) {
        println!(
            "x64_common_terminal candidate={HEAD} gate={} phase={phase} exit={exit} child={child} passed={passed} suites={suites} detail={detail} formal=false cold=true",
            self.gate()
        );
    }
}

fn run_role(
    role: Role,
    source: &Path,
    cargo: &Path,
    runtime: &Path,
    scratch: &Path,
    environment: &[(std::ffi::OsString, std::ffi::OsString)],
    guard: &OwnerInterruptionGuard,
) -> Result<bool> {
    let gate = role.gate();
    for ancestor in source.ancestors() {
        let config = ancestor.join(".cargo");
        for name in ["config", "config.toml"] {
            let path = config.join(name);
            if ancestor == source && name == "config.toml" {
                regular(&path)?;
            } else {
                ensure!(
                    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
                );
            }
        }
    }
    let capture = scratch.join(gate);
    fs::create_dir(&capture)?;
    let command = VerificationCommand::new(
        gate,
        cargo.to_str().context("cargo path")?,
        role.arguments().iter().map(|s| (*s).to_owned()).collect(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(source)
    .with_cleared_environment()
    .with_environment(environment.to_vec())
    .with_timeout_seconds(900);
    let digest = command.command_digest();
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
        anyhow::bail!("one terminal required");
    };
    ensure!(
        guard.signal().is_none()
            && record.node_id == gate
            && record.command_digest == digest
            && record.spawned
            && !record.unmanaged_descendants_unproved
            && record.cleanup_uncertainty.is_none()
    );
    if record.timed_out {
        role.terminal("timeout", "unknown", "unknown", 0, 0, "none");
        return Ok(false);
    }
    let Some(streams) = record.task_output_capture.as_ref() else {
        anyhow::bail!("capture missing");
    };
    ensure!(
        streams.complete
            && streams.max_bytes <= MAX
            && streams.stdout.complete
            && streams.stderr.complete
            && streams.stdout.failure.is_none()
            && streams.stderr.failure.is_none()
            && streams
                .stdout
                .bytes_written
                .checked_add(streams.stderr.bytes_written)
                .is_some_and(|n| n <= MAX)
    );
    let (out, err) = task_output_capture_paths(&capture, &record.node_id);
    let stdout = read_stream(&out, streams.stdout.bytes_written, &streams.stdout.sha256)?;
    let stderr = read_stream(&err, streams.stderr.bytes_written, &streams.stderr.sha256)?;
    match (record.exit_code, record.termination_signal) {
        (Some(0), None) if record.passed => {
            match role.success(&stdout, &stderr) {
                Ok((count, suites)) => {
                    role.terminal("observed", "0", "none", count, suites, "none");
                    return Ok(true);
                }
                Err(detail) => role.terminal("coverage_unconfirmed", "0", "unknown", 0, 0, detail),
            }
        }
        (Some(code @ 1..=255), None) => {
            let child = if code == 101 {
                role.failed_child(&stdout, &stderr)
            } else {
                "unknown"
            };
            role.terminal("nonzero", &code.to_string(), child, 0, 0, "none");
        }
        (None, Some(_)) => role.terminal("signal", "unknown", "unknown", 0, 0, "none"),
        _ => anyhow::bail!("unconfirmed"),
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn success(names: &[&str]) -> String {
        let n = names.len();
        format!(
            "running {n} {}\n{}\ntest result: ok. {n} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n",
            if n == 1 { "test" } else { "tests" },
            names
                .iter()
                .map(|s| format!("test {s} ... ok"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    }

    #[test]
    fn full_scope_and_bounded_incomplete_receipts_are_distinct() {
        assert_eq!(
            Role::from_role(std::ffi::OsStr::new("prechecks"))
                .unwrap()
                .arguments(),
            PRECHECKS
        );
        assert_eq!(
            Role::from_role(std::ffi::OsStr::new("convergence"))
                .unwrap()
                .arguments(),
            CONVERGENCE
        );
        assert!(Role::from_role(std::ffi::OsStr::new("other")).is_none());
        let prechecks = format!(
            "{}{}",
            success(&[PRECHECKS_FIXTURE, PRECHECKS_OWNED]),
            success(&[PRECHECKS_INTEGRATION])
        );
        assert_eq!(
            Role::Prechecks.success(&prechecks, "completed\n"),
            Ok((3, 2))
        );
        assert!(
            Role::Prechecks
                .success(
                    &success(&["source_precheck_runs_workflow_convergence_without_python"]),
                    "completed\n"
                )
                .is_err()
        );
        for (out, err, reason) in [
            (prechecks.clone(), String::from("warning: synthetic\n"), "warning"),
            (prechecks.clone(), String::from("unterminated"), "capture_shape"),
            (format!("{prechecks}running 1 test\n"), String::new(), "malformed_frames"),
            (prechecks.replacen("1 passed;", "0 passed;", 1), String::new(), "inconsistent_frame"),
            (format!("{prechecks}{prechecks}"), String::new(), "suite_count"),
            (format!("{prechecks}trailer\n"), String::new(), "terminal_boundary"),
            (prechecks.replace("source_precheck_runs_workflow_convergence_without_python", "foreign"), String::new(), "selector")
        ] {
            assert_eq!(Role::Prechecks.success(&out, &err), Err(reason));
        }
        let genuine = std::fs::read_to_string(std::env::var_os("PINNED_FIXTURE_STDOUT").expect("controlled pinned fixture stdout")).unwrap();
        let (stock, malformed) = cockpit_verification::cargo_suite_evidence::cargo_test_suites(&genuine);
        assert!(malformed && stock.len() > 1);
        let actual_prefixed = format!("test {PRECHECKS_FIXTURE} ... ");
        let block = genuine.split_once(&format!("{actual_prefixed}\n")).unwrap().1.split_once("\nok\n").unwrap().0;
        let nested = prechecks.replace(&format!("{actual_prefixed}ok"), &format!("{actual_prefixed}\n{block}\nok"));
        assert_eq!(Role::Prechecks.success(&nested, ""), Ok((3, 2)));
        for changed in [
            nested.replace("running 0 tests", "running 7 tests"),
            nested.replace("test chosen ... ok", "test foreign ... ok"),
            nested.replace("test real_failure ... FAILED", "test real_failure ... ok"),
            nested.replace("left: false", "left: true"),
            nested.replace("\nok\n", "\nFAILED\n"),
            format!("{nested}{nested}"),
        ] {
            assert_eq!(Role::Prechecks.success(&changed, ""), Err("fixture_frame"));
        }
        let misplaced = format!("{}{}", success(&[PRECHECKS_OWNED]), success(&[PRECHECKS_FIXTURE, PRECHECKS_INTEGRATION]));
        assert_eq!(Role::Prechecks.success(&misplaced, ""), Err("selector"));
        let mut convergence = String::new();
        for name in [
            "sample",
            "workflow_convergence_exercises_native_local_gate_reports",
            "sample2",
            "sample3",
            "current_repository_route_binds_inventory_and_rejects_retired_tiers",
            "sample4",
            "sample5",
            "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution",
        ] {
            convergence.push_str(&success(&[name]));
        }
        convergence.push_str("workflow convergence policy regression passed\n");
        assert_eq!(
            Role::Convergence.success(&convergence, "done\n"),
            Ok((8, 8))
        );
        assert!(
            Role::Convergence
                .success(
                    &convergence.replace("workflow convergence policy regression passed\n", ""),
                    "done\n"
                )
                .is_err()
        );
        assert!(
            Role::Convergence
                .success(&convergence, "warning: example\n")
                .is_err()
        );
        let failed = "running 1 test\ntest known ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.03s\n";
        let hint = "error: test failed, to rerun pass \u{60}-p cockpit-cli --test repository_prechecks_regression\u{60}\n";
        assert_eq!(
            Role::Prechecks.failed_child(failed, hint),
            "prechecks_integration"
        );
        assert_eq!(
            Role::Prechecks.failed_child(failed, &format!("{hint}{hint}")),
            "unknown"
        );
        assert_eq!(Role::Convergence.failed_child(failed, hint), "unknown");
    }
}
fn run(role: Role, mut paths: impl Iterator<Item = PathBuf>) -> Result<bool> {
    ensure!(cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )));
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
    let runtime = env::current_exe()?.with_file_name("ai-cockpit");
    regular(&runtime)?;
    let path = env::join_paths([
        cargo.parent().context("pin")?,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let environment = vec![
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
    ];
    run_role(
        role,
        &source,
        &cargo,
        &runtime,
        scratch.path(),
        &environment,
        &guard,
    )
}

fn main() {
    let mut arguments = env::args_os().skip(1);
    let Some(role) = arguments.next().as_deref().and_then(Role::from_role) else {
        std::process::exit(2);
    };
    match run(role, arguments.map(PathBuf::from)) {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(_) => {
            role.terminal("withheld", "unknown", "unknown", 0, 0, "none");
            std::process::exit(1);
        }
    }
}
