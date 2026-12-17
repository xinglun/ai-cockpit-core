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

pub(in crate::workspace_package_runner) fn observe<'a>(
    stdout: &'a str,
    stderr: &str,
) -> Option<(&'a str, u64)> {
    if !cargo_harness_started(stderr) {
        return None;
    }
    let (case, elapsed_ms) = first_reported_failure(stdout)?;
    enrolled_case(case).then_some((case, elapsed_ms))
}

fn cargo_harness_started(stderr: &str) -> bool {
    if stderr.len() > STDOUT_LIMIT || !stderr.ends_with('\n') || stderr.contains('\r') {
        return false;
    }
    let mut starts = 0;
    for line in stderr.lines() {
        if line.len() > 4096 {
            return false;
        }
        let line = crate::no_warnings::strip_ansi_csi(line);
        let line = line.trim_start();
        if line.starts_with("error: could not compile ") {
            return false;
        }
        if line.starts_with("Running ") {
            let Some(path) = line
                .strip_prefix("Running unittests src/main.rs (")
                .and_then(|name| name.strip_suffix(')'))
            else {
                return false;
            };
            if path.is_empty() || starts != 0 {
                return false;
            }
            starts = 1;
        }
    }
    starts == 1
}

fn enrolled_case(case: &str) -> bool {
    let Ok(manifest) = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST) else {
        return false;
    };
    let host = NativeExecutionHost::from_target_facts("linux", "aarch64", true);
    manifest.gates.iter().any(|gate| {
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
    })
}

fn first_reported_failure(stdout: &str) -> Option<(&str, u64)> {
    if stdout.len() > STDOUT_LIMIT || !stdout.ends_with('\n') || stdout.contains('\r') {
        return None;
    }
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
        assert_eq!(observe(&valid, CARGO), Some((FIRST, 1230)));
        let silent = format!(
            "\nrunning 1 test\ntest {FIRST} ... FAILED\n\nfailures:\n\nfailures:\n    {FIRST}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.23s\n\n"
        );
        assert_eq!(observe(&silent, CARGO), Some((FIRST, 1230)));
        let mixed = valid.replace(&format!("---- {FIRST} stdout ----\n{nested}\n\n"), "");
        assert_eq!(observe(&mixed, CARGO), Some((FIRST, 1230)));
        assert!(observe(&valid, "").is_none());
        assert!(observe(&valid, &format!("{CARGO}{CARGO}")).is_none());
        for foreign in [
            "Running unittests src/lib.rs (other)\n",
            "Running tests/other.rs (other)\n",
            "Running unittests src/main.rs ()\n",
        ] {
            assert!(observe(&valid, &format!("{foreign}{CARGO}")).is_none());
            assert!(observe(&valid, &format!("{CARGO}{foreign}")).is_none());
        }
        assert!(
            observe(
                &valid,
                &format!("{CARGO}error: could not compile private\n")
            )
            .is_none()
        );
        let unknown = framed("an_unregistered_fixture", SECOND, nested);
        assert_eq!(
            first_reported_failure(&unknown),
            Some(("an_unregistered_fixture", 1230))
        );
        assert!(observe(&unknown, CARGO).is_none());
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
            assert!(observe(&malformed, CARGO).is_none());
        }
        assert!(observe(&framed(FIRST, SECOND, &"x".repeat(STDOUT_LIMIT)), CARGO).is_none());
    }
}
