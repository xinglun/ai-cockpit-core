use crate::windows_native_checks::{
    WindowsCheck, WindowsRole,
    suite_failure::{CargoPhase, Failure},
};
use std::sync::atomic::AtomicI32;
use std::time::Instant;
use std::{
    io,
    process::{Command, ExitStatus},
};

const SOURCE: &str = "d9ba2d052878b703d9e98b01b5a163eeeea799b8";
const TREE: &str = "4a297adc7de11565daf1601dde1f3912d14d2a64";
const MAX_STREAM: usize = 4 * 1024 * 1024;

pub(super) fn source_matches(source: &str, tree: &str) -> bool {
    source == SOURCE && tree == TREE
}

pub(super) fn selected(index: usize, check: &WindowsCheck) -> bool {
    index == 2
        && check.role == WindowsRole::Boundaries
        && check.name == "verify Windows agent adapter boundaries"
        && check.arguments == "test --locked -p cockpit-agent --all-targets"
        && !check.isolate_git
}

pub(super) fn capture(
    command: &mut Command,
    deadline: Instant,
    observed: &AtomicI32,
) -> io::Result<ExitStatus> {
    #[cfg(target_os = "windows")]
    {
        let output = crate::windows_owned_process::output_windows_command_until(
            command,
            deadline,
            std::num::NonZeroUsize::new(MAX_STREAM).expect("fixed diagnostic cap is nonzero"),
        )?;
        if let Some(phase) = classify(output.status.code(), &output.stdout, &output.stderr)
            && let Some(code) = failure_receipt(phase, &output, command).encode()
        {
            observed.store(code, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(output.status)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (command, deadline, observed);
        Err(io::Error::other(
            "agent boundary observation requires an owned native Windows process",
        ))
    }
}

#[cfg(windows)]
fn failure_receipt(phase: CargoPhase, output: &std::process::Output, command: &Command) -> Failure {
    let original = Failure::AgentBoundariesCargo101(phase);
    if phase != CargoPhase::Libtest {
        return original;
    }
    let owned_target = command
        .get_envs()
        .find_map(|(key, value)| (key == "CARGO_TARGET_DIR").then_some(value))
        .flatten()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("");
    let Some((stdout, stderr)) =
        normalized_complete(&output.stdout).zip(normalized_complete(&output.stderr))
    else {
        return original;
    };
    failed_target::classify(output.status.code(), &stdout, &stderr, owned_target).map_or(
        original,
        |summary| {
            let target = summary
                .target
                .and_then(|name| {
                    crate::windows_native_checks::suite_failure::AGENT_TEST_TARGETS
                        .iter()
                        .position(|candidate| *candidate == name)
                })
                .map(|i| i as u8);
            Failure::AgentBoundariesFailedSuite {
                target,
                failed: summary.failures as u16,
            }
        },
    )
}

fn normalized_complete(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_STREAM || (!bytes.is_empty() && !bytes.ends_with(b"\n")) {
        return None;
    }
    let normalized = std::str::from_utf8(bytes).ok()?.replace("\r\n", "\n");
    (!normalized
        .bytes()
        .any(|b| b < 32 && !matches!(b, b'\n' | b'\t')))
    .then_some(normalized)
}

fn classify(exit: Option<i32>, stdout: &[u8], stderr: &[u8]) -> Option<CargoPhase> {
    if exit != Some(101) {
        return None;
    }
    let stdout = normalized_complete(stdout)?;
    let stderr = normalized_complete(stderr)?;
    let mut compile = false;
    let mut link = false;
    let mut launch = false;
    for line in stderr.lines() {
        if line.len() > 4096 {
            return None;
        }
        compile |= line
            .strip_prefix("error: could not compile `")
            .and_then(|body| body.split_once('`'))
            .is_some_and(|(package, rest)| {
                !package.is_empty()
                    && package.len() <= 64
                    && package
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    && (rest.starts_with(" (") || rest.starts_with(" due to "))
            });
        link |= line
            .strip_prefix("error: linking with `")
            .and_then(|body| body.split_once("` failed: "))
            .filter(|(tool, _)| matches!(*tool, "link.exe" | "rust-lld.exe"))
            .and_then(|(_, code)| {
                code.strip_prefix("exit code: ")
                    .or_else(|| code.strip_prefix("exit status: "))
            })
            .and_then(|code| code.parse::<u32>().ok())
            .is_some_and(|code| code != 0);
        launch |= line.starts_with("error: could not execute process `")
            && line.ends_with("` (never executed)");
    }
    let has_failure_footer = stdout
        .lines()
        .any(|line| line.starts_with("test result: FAILED."));
    let libtest = crate::cargo_suite_evidence::single_reported_failed_suite(&stdout);
    if (has_failure_footer && !libtest)
        || (libtest && (compile || link || launch))
        || (launch && (compile || link))
    {
        return None;
    }
    match (compile, link, libtest, launch) {
        (true, true, false, false) => Some(CargoPhase::Link),
        (true, false, false, false) => Some(CargoPhase::Compile),
        (false, false, true, false) => Some(CargoPhase::Libtest),
        (false, false, false, true) => Some(CargoPhase::Launch),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPILE: &[u8] =
        b"error: could not compile `cockpit-agent` (lib test) due to 1 previous error\r\n";
    const LINK: &[u8] = b"error: linking with `link.exe` failed: exit code: 1104\r\nerror: could not compile `cockpit-agent` (lib test) due to 1 previous error\r\n";
    const LAUNCH: &[u8] = b"error: could not execute process `agent-test.exe` (never executed)\n";
    const FAILED: &[u8] = b"running 1 test\r\ntest real::test ... FAILED\r\n\r\nfailures:\r\n    real::test\r\n\r\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\r\n";

    #[test]
    fn exact_source_and_static_check_are_the_only_capture_selection() {
        use crate::windows_native_checks::selected_local_windows_checks;
        assert!(source_matches(SOURCE, TREE));
        assert!(!source_matches(SOURCE, SOURCE));
        assert!(!source_matches(TREE, TREE));
        let matches = selected_local_windows_checks(true)
            .enumerate()
            .filter_map(|(index, check)| selected(index, check).then_some(index))
            .collect::<Vec<_>>();
        assert_eq!(matches, [2]);
        let foreign = WindowsCheck {
            name: "verify Windows agent adapter boundaries",
            role: WindowsRole::RepositoryLifecycle,
            arguments: "test --locked -p cockpit-agent --all-targets",
            isolate_git: false,
            require_test_result: false,
        };
        assert!(!selected(2, &foreign));
    }

    #[test]
    fn capture_classification_requires_direct_cargo_101_and_complete_nonconflicting_streams() {
        assert_eq!(classify(Some(101), b"", COMPILE), Some(CargoPhase::Compile));
        assert_eq!(classify(Some(101), b"", LINK), Some(CargoPhase::Link));
        assert_eq!(classify(Some(101), FAILED, b""), Some(CargoPhase::Libtest));
        assert_eq!(classify(Some(101), b"", LAUNCH), Some(CargoPhase::Launch));
        for exit in [None, Some(0), Some(1), Some(128)] {
            assert_eq!(classify(exit, FAILED, b""), None);
        }
        assert_eq!(classify(Some(101), FAILED, COMPILE), None);
        assert_eq!(classify(Some(101), b"", &[COMPILE, LAUNCH].concat()), None);
        assert_eq!(classify(Some(101), &FAILED[..FAILED.len() - 1], b""), None);
        assert_eq!(classify(Some(101), b"", &[b'X'; 4][..]), None);
        assert_eq!(classify(Some(101), b"", &vec![b'x'; MAX_STREAM + 1]), None);
        assert_eq!(classify(Some(101), &[0xff, b'\n'], LINK), None);
        assert_eq!(
            classify(Some(101), b"test result: FAILED. truncated\n", COMPILE),
            None
        );
        assert_eq!(classify(Some(101), b"", b""), None);
    }

    #[test]
    fn exit_codec_distinguishes_cargo_phase_from_other_checks_and_unowned_codes() {
        for phase in [
            CargoPhase::Compile,
            CargoPhase::Link,
            CargoPhase::Libtest,
            CargoPhase::Launch,
        ] {
            let receipt = Failure::AgentBoundariesCargo101(phase);
            assert_eq!(Failure::decode(receipt.encode().unwrap()), Some(receipt));
            let line = receipt.line().unwrap();
            assert!(line.starts_with("release_tests_windows_failure_v2 role=boundaries check=2 "));
            assert!(line.contains("exit=101 cleanup=unknown cargo_phase="));
        }
        for foreign in [101, 0x5714_0001, 0x571c_0000, 0x571c_0005, 0x5724_0001] {
            assert_eq!(Failure::decode(foreign), None);
        }
    }
}

#[cfg(any(windows, test))]
mod failed_target {
    use crate::cargo_suite_evidence::reported_final_failed_suite;

    const MAX_STDERR_BYTES: usize = 64 * 1024;
    const MAX_STDERR_LINES: usize = 1024;
    const MAX_STDERR_LINE_BYTES: usize = 2048;
    const RERUN: &str = "error: test failed, to rerun pass ";
    use crate::windows_native_checks::suite_failure::AGENT_TEST_TARGETS as TARGETS;

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct FailedTarget {
        pub(super) target: Option<&'static str>,
        pub(super) failures: usize,
    }

    pub(super) fn classify(
        direct_exit: Option<i32>,
        stdout: &str,
        stderr: &str,
        owned_target: &str,
    ) -> Option<FailedTarget> {
        if direct_exit != Some(101) {
            return None;
        }
        let evidence = reported_final_failed_suite(stdout)?;
        Some(FailedTarget {
            target: corroborate(stderr, evidence.0, owned_target),
            failures: evidence.1,
        })
    }

    fn corroborate(stderr: &str, expected: usize, owned_target: &str) -> Option<&'static str> {
        if stderr.len() > MAX_STDERR_BYTES || !(1..=TARGETS.len()).contains(&expected) {
            return None;
        }
        let owned_target = owned_target.replace('\\', "/");
        if owned_target.is_empty() || owned_target.ends_with('/') {
            return None;
        }
        let mut seen = 0u16;
        let mut last = None;
        let mut rerun = None;
        for (index, line) in stderr.lines().enumerate() {
            if index >= MAX_STDERR_LINES || line.len() > MAX_STDERR_LINE_BYTES {
                return None;
            }
            let line = line.trim_start_matches(' ');
            if line.is_empty() {
                continue;
            }
            if rerun.is_some() {
                return None;
            }
            if let Some(hint) = line.strip_prefix(RERUN) {
                rerun = Some(parse_rerun(hint)?);
            } else if let Some(record) = line.strip_prefix("Running ") {
                let target = parse_running(record, &owned_target)?;
                let bit = 1 << target;
                if seen & bit != 0 {
                    return None;
                }
                seen |= bit;
                last = Some(target);
            } else if line.starts_with("error:") || line.starts_with("warning:") {
                return None;
            }
        }
        let last = last?;
        (rerun == Some(last) && seen.count_ones() as usize == expected).then_some(TARGETS[last])
    }

    fn parse_rerun(hint: &str) -> Option<usize> {
        if hint == "`-p cockpit-agent --lib`" {
            return Some(0);
        }
        let target = hint
            .strip_prefix("`-p cockpit-agent --test ")?
            .strip_suffix('`')?;
        TARGETS
            .iter()
            .skip(1)
            .position(|name| *name == target)
            .map(|index| index + 1)
    }

    fn parse_running(record: &str, owned_target: &str) -> Option<usize> {
        let (source, executable) = record.strip_suffix(')')?.split_once(" (")?;
        let source = source.replace('\\', "/");
        let target = if matches!(
            source.as_str(),
            "unittests src/lib.rs" | "unittests crates/cockpit-agent/src/lib.rs"
        ) {
            0
        } else {
            let name = source
                .strip_prefix("tests/")
                .or_else(|| source.strip_prefix("crates/cockpit-agent/tests/"))?
                .strip_suffix(".rs")?;
            TARGETS.iter().skip(1).position(|target| *target == name)? + 1
        };
        let executable = executable.replace('\\', "/");
        let relative = executable.strip_prefix(owned_target)?.strip_prefix('/')?;
        let (directory, filename) = relative.rsplit_once('/')?;
        let (name, hash) = filename.strip_suffix(".exe")?.rsplit_once('-')?;
        if name != TARGETS[target]
            || hash.len() != 16
            || !hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return None;
        }
        (directory == "debug/deps" || directory == format!("debug/build/cockpit-agent/{hash}/out"))
            .then_some(target)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        const TARGET: &str = "D:\\temp\\owned target";
        const LIB: &str = "     Running unittests src\\lib.rs (D:\\temp\\owned target\\debug\\build\\cockpit-agent\\0123456789abcdef\\out\\cockpit_agent-0123456789abcdef.exe)";
        const INSTALL: &str = "     Running tests\\install.rs (D:/temp/owned target/debug/deps/install-1234567890abcdef.exe)";
        const LIB_HINT: &str = "error: test failed, to rerun pass `-p cockpit-agent --lib`";
        const INSTALL_HINT: &str =
            "error: test failed, to rerun pass `-p cockpit-agent --test install`";
        const GOOD: &str = "running 1 test\ntest passed_case ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        const FAILED: &str = "running 1 test\ntest failing_case ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";

        #[test]
        fn projects_only_owned_bound_failure_count_and_catalog_target() {
            assert_eq!(
                classify(Some(101), FAILED, &format!("{LIB}\n{LIB_HINT}\n"), TARGET),
                Some(FailedTarget {
                    target: Some("cockpit_agent"),
                    failures: 1
                })
            );
            assert_eq!(
                classify(
                    Some(101),
                    &format!("{GOOD}{FAILED}"),
                    &format!("{LIB}\n{INSTALL}\n{INSTALL_HINT}\n"),
                    TARGET
                ),
                Some(FailedTarget {
                    target: Some("install"),
                    failures: 1
                })
            );
        }

        #[test]
        fn anomalous_target_never_converts_a_failure_or_guesses_identity() {
            for bad in [
                format!("{INSTALL}\n{LIB_HINT}\n"),
                format!("{LIB}\n{LIB}\n{LIB_HINT}\n"),
                format!("{INSTALL}\n{LIB}\n{LIB_HINT}\n"),
                format!("{LIB}\n{LIB_HINT}\n{LIB_HINT}\n"),
                format!("{LIB}\n{LIB_HINT}\nother payload\n"),
                format!("{LIB}\n{LIB_HINT}\n")
                    .replace("0123456789abcdef\\out", "fedcba9876543210\\out"),
                format!("{LIB}\n{LIB_HINT}\n").replace("owned target", "owned target-other"),
                format!("{LIB}\n{LIB_HINT}\n").replace("src\\lib.rs", "src\\other.rs"),
                format!("{LIB}\n{LIB_HINT}\n").replace("-p cockpit-agent", "-p cockpit-other"),
                " ".repeat(MAX_STDERR_BYTES + 1),
            ] {
                assert_eq!(
                    classify(Some(101), FAILED, &bad, TARGET),
                    Some(FailedTarget {
                        target: None,
                        failures: 1
                    })
                );
            }
            let stderr = format!("{LIB}\n{LIB_HINT}\n");
            assert_eq!(classify(Some(0), FAILED, &stderr, TARGET), None);
            assert_eq!(classify(None, FAILED, &stderr, TARGET), None);
            assert_eq!(classify(Some(101), GOOD, &stderr, TARGET), None);
            assert_eq!(
                classify(
                    Some(101),
                    &FAILED.replace("1 failed", "0 failed"),
                    &stderr,
                    TARGET
                ),
                None
            );
            assert_eq!(
                classify(
                    Some(101),
                    &FAILED.replace("test result:", "missing result:"),
                    &stderr,
                    TARGET
                ),
                None
            );
        }
    }
}
