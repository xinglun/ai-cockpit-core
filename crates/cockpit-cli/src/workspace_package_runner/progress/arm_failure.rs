use super::{ArmCargoLaunchAmbiguity, ArmReporterStatus};
use cockpit_verification::gate_plan::{
    NativeExecutionHost, PrePushTargetKind, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest,
};
use std::collections::BTreeSet;

const CARGO_BIN: &[&str] = &[
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
];
const STDOUT_LIMIT: usize = 4 * 1024 * 1024;
const MAX_VERDICTS: usize = 2048;
const MAX_FAILURES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace_package_runner) struct Rejection {
    pub(in crate::workspace_package_runner) status: ArmReporterStatus,
    pub(in crate::workspace_package_runner) ambiguity: Option<ArmCargoLaunchAmbiguity>,
}

impl From<ArmReporterStatus> for Rejection {
    fn from(status: ArmReporterStatus) -> Self {
        Self {
            status,
            ambiguity: None,
        }
    }
}

pub(in crate::workspace_package_runner) fn observe<'a>(
    stdout: &'a str,
    stderr: &str,
) -> Result<(&'a str, u64), Rejection> {
    observe_manifest(stdout, stderr, REGISTERED_REPOSITORY_GATE_MANIFEST)
}

fn observe_manifest<'a>(
    stdout: &'a str,
    stderr: &str,
    manifest: &[u8],
) -> Result<(&'a str, u64), Rejection> {
    use ArmReporterStatus as Status;
    cargo_harness_scope(stderr)?;
    if !valid_stream(stdout) {
        return Err(Status::StreamBoundsOrFraming.into());
    }
    let (case, elapsed_ms) = first_reported_failure(stdout).ok_or(Status::OuterFrame)?;
    if !enrolled_case(case, manifest)? {
        return Err(Status::UnregisteredFirst.into());
    }
    Ok((case, elapsed_ms))
}

fn valid_stream(text: &str) -> bool {
    text.len() <= STDOUT_LIMIT && text.ends_with('\n') && !text.contains('\r')
}

fn cargo_harness_scope(stderr: &str) -> Result<(), Rejection> {
    use ArmReporterStatus as Status;
    if stderr.is_empty() {
        return Err(Status::CargoLaunchAbsent.into());
    }
    if !valid_stream(stderr) {
        return Err(Status::StreamBoundsOrFraming.into());
    }
    let mut started = false;
    let mut ambiguity = ArmCargoLaunchAmbiguity::default();
    let mut compile_failed = false;
    for line in stderr.lines() {
        if line.len() > 4096 {
            return Err(Status::StreamBoundsOrFraming.into());
        }
        let line = crate::no_warnings::strip_ansi_csi(line);
        let line = line.trim_start();
        compile_failed |= line.starts_with("error: could not compile ");
        if line.starts_with("Running ") {
            let exact = line
                .strip_prefix("Running unittests src/main.rs (")
                .and_then(|name| name.strip_suffix(')'))
                .is_some_and(|path| !path.is_empty());
            ambiguity.foreign_or_malformed_running |= !exact;
            ambiguity.multiple_running |= started;
            started = true;
        }
    }
    ambiguity.compile_with_running = started && compile_failed;
    if ambiguity.any() {
        return Err(Rejection {
            status: Status::CargoLaunchAmbiguous,
            ambiguity: Some(ambiguity),
        });
    }
    if !started {
        return Err(Status::CargoLaunchAbsent.into());
    }
    Ok(())
}

fn enrolled_case(case: &str, manifest: &[u8]) -> Result<bool, ArmReporterStatus> {
    let manifest = load_manifest(manifest).map_err(|_| ArmReporterStatus::EnrollmentUnavailable)?;
    let host = NativeExecutionHost::from_target_facts("linux", "aarch64", true);
    Ok(manifest.gates.iter().any(|gate| {
        let Some(separator) = gate.command.iter().position(|arg| arg == "--") else {
            return false;
        };
        let cargo = &gate.command[..separator];
        let harness = &gate.command[separator + 1..];
        cargo
            .iter()
            .map(String::as_str)
            .eq(CARGO_BIN.iter().copied())
            && (gate.native_evidence.is_empty()
                || gate
                    .native_evidence
                    .iter()
                    .any(|item| item.platform.as_os() == host.os()))
            && crate::no_warnings::exact_harness_selectors(harness)
                .is_ok_and(|names| names.is_some_and(|names| names.contains(case)))
    }) || manifest.pre_push_regressions.iter().any(|entry| {
        entry.can_execute_on(host)
            && entry.package == "cockpit-cli"
            && entry.target_kind == PrePushTargetKind::Binary
            && entry.test_target == "ai-cockpit"
            && entry.manifest_path.is_none()
            && entry.exact_tests.iter().any(|name| name == case)
    }))
}

fn first_reported_failure(stdout: &str) -> Option<(&str, u64)> {
    let mut prefix = stdout.trim_start_matches('\n');
    let (count, label) = next_line(&mut prefix)?
        .strip_prefix("running ")?
        .split_once(' ')?;
    let count = bounded_decimal(count, MAX_VERDICTS)?;
    if count == 0 || label != if count == 1 { "test" } else { "tests" } {
        return None;
    }
    let mut names = BTreeSet::new();
    let mut failed = BTreeSet::new();
    let mut failure_order = Vec::new();
    let (mut passed, mut ignored) = (0, 0);
    while names.len() < count {
        let row = next_line(&mut prefix)?;
        if row.len() > 512 {
            return None;
        }
        let row = row.strip_prefix("test ")?;
        if let Some((name, seconds)) = row.split_once(" has been running for over ") {
            if !super::libtest::valid_case_name(name)
                || names.contains(name)
                || bounded_decimal(seconds.strip_suffix(" seconds")?, 100_000)? == 0
            {
                return None;
            }
            continue;
        }
        let (name, status) = row.split_once(" ... ")?;
        if !super::libtest::valid_case_name(name) || !names.insert(name) {
            return None;
        }
        match status {
            "ok" => passed += 1,
            verdict if verdict == "ignored" || verdict.starts_with("ignored, ") => ignored += 1,
            "FAILED" if failed.len() < MAX_FAILURES => {
                failure_order.push(name);
                failed.insert(name);
            }
            _ => return None,
        }
    }
    let first = *failure_order.first()?;
    if !next_line(&mut prefix)?.is_empty() || next_line(&mut prefix)? != "failures:" {
        return None;
    }
    let (body, trailer) = prefix.rsplit_once("\nfailures:\n")?;
    if !consistent_failure_blocks(body, &failure_order) {
        return None;
    }
    let mut trailer = trailer.trim_end_matches('\n').rsplit('\n');
    let elapsed_ms = footer(trailer.next()?, passed, failed.len(), ignored)?;
    if !trailer.next()?.is_empty() {
        return None;
    }
    for _ in 0..failed.len() {
        if !failed.remove(trailer.next()?.strip_prefix("    ")?) {
            return None;
        }
    }
    if trailer.next().is_some() {
        return None;
    }
    Some((first, elapsed_ms))
}

fn consistent_failure_blocks(body: &str, failure_order: &[&str]) -> bool {
    if body.is_empty() {
        return true;
    }
    let mut previous = None;
    for row in body.lines() {
        if row.starts_with("---- ") && row.ends_with(" stdout ----") {
            let Some(case) = row
                .strip_prefix("---- ")
                .and_then(|row| row.strip_suffix(" stdout ----"))
            else {
                return false;
            };
            let Some(index) = failure_order.iter().position(|enrolled| *enrolled == case) else {
                return false;
            };
            if previous.is_some_and(|previous| index <= previous) {
                return false;
            }
            previous = Some(index);
        } else if previous.is_none() && !row.is_empty() {
            return false;
        }
    }
    previous.is_some()
}

fn next_line<'a>(remaining: &mut &'a str) -> Option<&'a str> {
    let (line, rest) = remaining.split_once('\n')?;
    *remaining = rest;
    Some(line)
}

fn bounded_decimal(text: &str, maximum: usize) -> Option<usize> {
    if text.is_empty() || text.len() > 6 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|number| *number <= maximum)
}

fn footer(line: &str, passed: usize, failed: usize, ignored: usize) -> Option<u64> {
    let mut terms = line.strip_prefix("test result: FAILED. ")?.split("; ");
    for (suffix, expected) in [
        (" passed", passed),
        (" failed", failed),
        (" ignored", ignored),
        (" measured", 0),
        (" filtered out", 0),
    ] {
        if bounded_decimal(terms.next()?.strip_suffix(suffix)?, MAX_VERDICTS)? != expected {
            return None;
        }
    }
    let duration = terms.next()?.strip_prefix("finished in ")?;
    let (whole, fraction) = duration.strip_suffix('s')?.split_once('.')?;
    if fraction.len() != 2
        || bounded_decimal(whole, 900).is_none()
        || bounded_decimal(fraction, 99).is_none()
        || terms.next().is_some()
    {
        return None;
    }
    super::reported_millis(duration).filter(|elapsed| *elapsed <= 900_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "workspace_package_runner::owned_failure::tests::refusal_frame_stays_bounded_and_only_attaches_to_completed_cross_wi_group";
    const SECOND: &str = "workspace_package_runner::progress::libtest::cross_wi_refusal_tests::only_the_exact_failed_output_block_can_carry_the_refusal";

    #[test]
    fn arm_owned_reporter_validates_serial_first_enrolled_case() {
        let framed = |first: &str, second: &str, body: &str| {
            format!(
                "\nrunning 3 tests\ntest {first} ... FAILED\ntest {second} ... FAILED\ntest known::skip ... ignored, synthetic reason\n\nfailures:\n\n---- {first} stdout ----\n{body}\n\n---- {second} stdout ----\nfixture details\n\nfailures:\n    {second}\n    {first}\n\ntest result: FAILED. 0 passed; 2 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.23s\n\n"
            )
        };
        let nested = "running 1 test\ntest not::enrolled ... FAILED\n\nfailures:\n    not::enrolled\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
        const CARGO: &str = "   Running unittests src/main.rs (private synthetic path)\nerror: test failed, to rerun pass `--bin ai-cockpit`\n";
        let valid = framed(FIRST, SECOND, nested);
        assert_eq!(observe(&valid, CARGO), Ok((FIRST, 1230)));
        let silent = format!(
            "\nrunning 1 test\ntest {FIRST} ... FAILED\n\nfailures:\n\nfailures:\n    {FIRST}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.23s\n\n"
        );
        assert_eq!(observe(&silent, CARGO), Ok((FIRST, 1230)));
        let mixed = valid.replace(&format!("---- {FIRST} stdout ----\n{nested}\n\n"), "");
        assert_eq!(observe(&mixed, CARGO), Ok((FIRST, 1230)));
        assert!(observe(&valid, "").is_err());
        assert!(observe(&valid, &format!("{CARGO}{CARGO}")).is_err());
        for foreign in [
            "Running unittests src/lib.rs (other)\n",
            "Running tests/other.rs (other)\n",
            "Running unittests src/main.rs ()\n",
        ] {
            assert!(observe(&valid, &format!("{foreign}{CARGO}")).is_err());
            assert!(observe(&valid, &format!("{CARGO}{foreign}")).is_err());
        }
        assert!(
            observe(
                &valid,
                &format!("{CARGO}error: could not compile private\n")
            )
            .is_err()
        );
        let unknown = framed("an_unregistered_fixture", SECOND, nested);
        assert_eq!(
            first_reported_failure(&unknown),
            Some(("an_unregistered_fixture", 1230))
        );
        assert!(observe(&unknown, CARGO).is_err());
        for malformed in [
            framed(SECOND, SECOND, nested),
            valid.replace("running 3 tests", "running 2 tests"),
            valid.replace("2 failed; 1 ignored", "1 failed; 1 ignored"),
            valid.replace(&format!("    {FIRST}\n\n"), "    unknown::foreign\n\n"),
            valid.replace(
                &format!("---- {FIRST} stdout ----"),
                "---- wrong::block stdout ----",
            ),
            valid.replace(
                &format!("---- {SECOND} stdout ----"),
                "---- foreign::later stdout ----",
            ),
            valid.replace(
                &format!("---- {SECOND} stdout ----"),
                &format!("---- {FIRST} stdout ----"),
            ),
            valid.replace(
                &format!("---- {FIRST} stdout ----"),
                &format!("---- {SECOND} stdout ----"),
            ),
            silent.replace(
                "\nfailures:\n\nfailures:\n",
                "\nfailures:\nstray\n\nfailures:\n",
            ),
            valid.replace(&format!("test {FIRST}"), "test non::ASCIIé"),
            format!("{valid}ambiguous trailer\n"),
            valid.trim_end_matches('\n').to_string(),
        ] {
            assert!(observe(&malformed, CARGO).is_err());
        }
        use ArmReporterStatus as Status;
        fn observe_status(stdout: &str, stderr: &str) -> Result<(), ArmReporterStatus> {
            observe(stdout, stderr)
                .map(|_| ())
                .map_err(|rejection| rejection.status)
        }
        assert_eq!(observe_status(&valid, ""), Err(Status::CargoLaunchAbsent));
        assert_eq!(
            observe_status(&valid, "   Finished test profile in 2.00s\n"),
            Err(Status::CargoLaunchAbsent)
        );
        assert_eq!(
            observe_status(&valid, &format!("{CARGO}{CARGO}")),
            Err(Status::CargoLaunchAmbiguous)
        );
        assert_eq!(
            observe_status(&framed(FIRST, SECOND, &"x".repeat(STDOUT_LIMIT)), CARGO),
            Err(Status::StreamBoundsOrFraming)
        );
        assert_eq!(
            observe_status(&valid, &format!("{CARGO}{}\n", "x".repeat(4097))),
            Err(Status::StreamBoundsOrFraming)
        );
        assert_eq!(
            observe_status(valid.trim_end_matches('\n'), CARGO),
            Err(Status::StreamBoundsOrFraming)
        );
        assert_eq!(
            observe_status(&valid.replace('\n', "\r\n"), CARGO),
            Err(Status::StreamBoundsOrFraming)
        );
        assert_eq!(
            observe_status(
                &valid.replace("2 failed; 1 ignored", "1 failed; 1 ignored"),
                CARGO
            ),
            Err(Status::OuterFrame)
        );
        assert_eq!(
            observe_status(&unknown, CARGO),
            Err(Status::UnregisteredFirst)
        );
        assert_eq!(
            observe_manifest(&valid, CARGO, b"{").map_err(|rejection| rejection.status),
            Err(Status::EnrollmentUnavailable)
        );
        assert_eq!(
            observe_status(
                &valid,
                &format!("error: could not compile private\n{CARGO}")
            ),
            Err(Status::CargoLaunchAmbiguous)
        );
        assert_eq!(
            observe_status(&valid, "error: could not compile private\n"),
            Err(Status::CargoLaunchAbsent)
        );
        assert_eq!(
            observe_status(
                &valid,
                &format!("error: could not compile private\n{}\n", "x".repeat(4097))
            ),
            Err(Status::StreamBoundsOrFraming)
        );
        const FOREIGN: &str = "   Running unittests src/lib.rs (synthetic fixture)\n";
        const COMPILE: &str = "error: could not compile synthetic fixture\n";
        for (stderr, foreign, multiple, compile) in [
            (FOREIGN.to_owned(), true, false, false),
            (format!("{CARGO}{CARGO}"), false, true, false),
            (format!("{COMPILE}{CARGO}"), false, false, true),
            (format!("{CARGO}{COMPILE}"), false, false, true),
            (format!("{FOREIGN}{CARGO}"), true, true, false),
            (format!("{COMPILE}{FOREIGN}"), true, false, true),
            (format!("{CARGO}{COMPILE}{CARGO}"), false, true, true),
            (format!("{FOREIGN}{COMPILE}{CARGO}"), true, true, true),
        ] {
            assert_eq!(
                observe(&valid, &stderr),
                Err(Rejection {
                    status: Status::CargoLaunchAmbiguous,
                    ambiguity: Some(ArmCargoLaunchAmbiguity {
                        foreign_or_malformed_running: foreign,
                        multiple_running: multiple,
                        compile_with_running: compile,
                    }),
                })
            );
        }
        assert_eq!(
            observe(&valid, &format!("{COMPILE}{CARGO}{}\n", "x".repeat(4097))),
            Err(Status::StreamBoundsOrFraming.into())
        );
    }
}
