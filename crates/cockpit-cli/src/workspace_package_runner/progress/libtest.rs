pub(super) mod dispatch_assertion;

pub(super) fn pending_case(stdout: &str) -> Option<&str> {
    let mut lines = stdout.lines().filter(|line| !line.is_empty());
    let header = lines.next()?.strip_prefix("running ")?;
    let (count, label) = header.split_once(' ')?;
    let declared = count.parse::<usize>().ok()?;
    let expected_label = if declared == 1 { "test" } else { "tests" };
    if declared == 0 || label != expected_label {
        return None;
    }
    let mut names = std::collections::BTreeSet::new();
    while let Some(line) = lines.next() {
        let (name, outcome) = line.strip_prefix("test ")?.split_once(" ... ")?;
        if !valid_case_name(name) || !names.insert(name) || names.len() > declared {
            return None;
        }
        match outcome {
            "" if lines.next().is_none() => return Some(name),
            "ok" | "FAILED" | "ignored" => {}
            _ => return None,
        }
    }
    None
}

pub(super) fn completed_failed_case(stdout: &str) -> Option<&str> {
    completed_failure_summary(stdout).map(|(case, _, _)| case)
}

pub(super) fn completed_failure_summary(stdout: &str) -> Option<(&str, usize, usize)> {
    let (_, body) = stdout.split_once("running ")?;
    let (header, body) = body.split_once('\n')?;
    let (count, label) = header.split_once(' ')?;
    let declared = count.parse::<usize>().ok()?;
    if declared == 0 || label != if declared == 1 { "test" } else { "tests" } {
        return None;
    }
    let (results, summaries) = body.split_once("\nfailures:\n")?;
    let (_, rollup) = summaries.split_once("\nfailures:\n")?;
    let (failed_names, result) = rollup.split_once("\ntest result: FAILED.")?;
    if result.lines().any(|line| line.starts_with("test result: ")) {
        return None;
    }
    let mut first = None;
    let mut failed_count = 0;
    for line in failed_names.lines().filter(|line| !line.is_empty()) {
        let name = line.strip_prefix("    ")?;
        if !valid_case_name(name)
            || !results.lines().any(|line| {
                line.strip_prefix("test ")
                    .and_then(|line| line.strip_suffix(" ... FAILED"))
                    == Some(name)
            })
        {
            return None;
        }
        first.get_or_insert(name);
        failed_count += 1;
    }
    let failed_verdicts = results
        .lines()
        .filter(|line| line.starts_with("test ") && line.ends_with(" ... FAILED"))
        .count();
    first.map(|case| (case, failed_count, failed_verdicts))
}

pub(super) fn cross_wi_refusal(
    stdout: &str,
    stderr: &str,
) -> Option<cockpit_cli::cross_wi_acceptance::refusal_diagnostic::RefusalDiagnostic> {
    use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{self, RefusalDiagnostic};
    if stderr.lines().any(refusal_diagnostic::reserved_line)
        || stdout
            .lines()
            .filter(|line| refusal_diagnostic::reserved_line(line))
            .count()
            != 1
    {
        return None;
    }
    let mut frame = None;
    visit_cross_wi_failed_block(stdout, |row| {
        if refusal_diagnostic::reserved_line(row) {
            frame = RefusalDiagnostic::from_failed_test_block(row);
        }
    })?;
    frame
}

pub(super) fn exact_cross_wi_failure_stage(
    stdout: &str,
    stderr: &str,
) -> Option<cockpit_cli::cross_wi_acceptance::refusal_diagnostic::FixtureFailureStage> {
    let mut nested = false;
    visit_cross_wi_failed_block(stdout, |row| {
        nested |= row.starts_with("running ") || row.starts_with("test ");
    })?;
    if nested {
        return None;
    }
    cockpit_cli::cross_wi_acceptance::refusal_diagnostic::FixtureFailureStage::from_exact_capture(
        stdout, stderr,
    )
}

fn visit_cross_wi_failed_block(stdout: &str, mut visit: impl FnMut(&str)) -> Option<()> {
    use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::CASE;
    let mut rows = stdout.trim_matches('\n').lines();
    let header = rows.next()?.strip_prefix("running ")?;
    let (count, label) = header.split_once(' ')?;
    let declared = decimal_count(count)?;
    if declared == 0 || label != if declared == 1 { "test" } else { "tests" } {
        return None;
    }
    let mut verdicts = std::collections::BTreeSet::new();
    let (mut passed, mut ignored) = (0, 0);
    let mut failed = false;
    for _ in 0..declared {
        let (name, verdict) = rows.next()?.strip_prefix("test ")?.split_once(" ... ")?;
        if !valid_case_name(name) || !verdicts.insert(name) {
            return None;
        }
        match (name == CASE, verdict) {
            (true, "FAILED") => failed = true,
            (false, "ok") => passed += 1,
            (false, "ignored") => ignored += 1,
            _ => return None,
        }
    }
    if !failed
        || !rows.next()?.is_empty()
        || rows.next()? != "failures:"
        || !rows.next()?.is_empty()
    {
        return None;
    }
    if rows.next()? != format!("---- {CASE} stdout ----") {
        return None;
    }
    loop {
        let row = rows.next()?;
        if row == "failures:" {
            break;
        }
        if row.starts_with("---- ") || row.starts_with("test result: ") {
            return None;
        }
        visit(row);
    }
    if rows.next()? != format!("    {CASE}") || !rows.next()?.is_empty() {
        return None;
    }
    let duration = parse_failure_footer(rows.next()?, passed, ignored)?;
    if rows.any(|row| !row.is_empty()) || !valid_reported_duration(duration) {
        return None;
    }
    Some(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DispatchRosterRejection {
    Header,
    Verdicts,
    Sections,
    Interleaved,
    Rollup,
    Footer,
    Trailing,
}

pub(super) fn strict_dispatch_failure_mask(
    stdout: &str,
    roster: &[&str],
) -> Result<u8, DispatchRosterRejection> {
    use DispatchRosterRejection as Rejection;
    let mut rows = stdout.lines().filter(|line| !line.is_empty()).peekable();
    if roster.len() != 4 || rows.next() != Some("running 4 tests") {
        return Err(Rejection::Header);
    }
    let case_bit = |name: &str| {
        roster
            .iter()
            .position(|case| *case == name)
            .map(|i| 1u8 << i)
    };
    let mut seen = 0;
    let mut failed = 0u8;
    for _ in roster {
        let (name, verdict) = rows
            .next()
            .and_then(|row| row.strip_prefix("test ")?.split_once(" ... "))
            .ok_or(Rejection::Verdicts)?;
        let bit = case_bit(name)
            .filter(|bit| bit & seen == 0)
            .ok_or(Rejection::Verdicts)?;
        seen |= bit;
        match verdict {
            "FAILED" => failed |= bit,
            "ok" => {}
            _ => return Err(Rejection::Verdicts),
        }
    }
    let count = failed.count_ones() as usize;
    if count == 0 || rows.next() != Some("failures:") {
        return Err(Rejection::Sections);
    }
    let mut sections = 0;
    for _ in 0..count {
        let name = rows
            .next()
            .and_then(|row| row.strip_prefix("---- ")?.strip_suffix(" stdout ----"))
            .ok_or(Rejection::Sections)?;
        let bit = case_bit(name)
            .filter(|bit| bit & failed != 0 && bit & sections == 0)
            .ok_or(Rejection::Sections)?;
        sections |= bit;
        while let Some(row) = rows.peek() {
            if *row == "failures:" || row.starts_with("---- ") {
                break;
            }
            if row.starts_with("running ")
                || row.starts_with("test result: ")
                || row.starts_with("test ")
            {
                return Err(Rejection::Interleaved);
            }
            rows.next();
        }
    }
    if rows.next() != Some("failures:") {
        return Err(Rejection::Sections);
    }
    let mut rollup = 0;
    for _ in 0..count {
        let name = rows
            .next()
            .and_then(|row| row.strip_prefix("    "))
            .ok_or(Rejection::Rollup)?;
        rollup |= case_bit(name)
            .filter(|bit| bit & failed != 0 && bit & rollup == 0)
            .ok_or(Rejection::Rollup)?;
    }
    let footer = rows.next().ok_or(Rejection::Footer)?;
    let duration = parse_tallied_failure_footer(footer, roster.len() - count, count, 0, Some(0))
        .ok_or(Rejection::Footer)?;
    if !valid_reported_duration(duration) {
        return Err(Rejection::Footer);
    }
    if rows.next().is_some() {
        return Err(Rejection::Trailing);
    }
    Ok(failed)
}

fn decimal_count(value: &str) -> Option<usize> {
    (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

fn parse_failure_footer(footer: &str, passed: usize, ignored: usize) -> Option<&str> {
    parse_tallied_failure_footer(footer, passed, 1, ignored, None)
}

fn parse_tallied_failure_footer(
    footer: &str,
    passed: usize,
    failed: usize,
    ignored: usize,
    filtered_out: Option<usize>,
) -> Option<&str> {
    let mut parts = footer.strip_prefix("test result: FAILED. ")?.split("; ");
    for (suffix, expected) in [
        (" passed", Some(passed)),
        (" failed", Some(failed)),
        (" ignored", Some(ignored)),
        (" measured", Some(0)),
        (" filtered out", filtered_out),
    ] {
        let actual = decimal_count(parts.next()?.strip_suffix(suffix)?)?;
        if expected.is_some_and(|expected| expected != actual) {
            return None;
        }
    }
    let duration = parts
        .next()?
        .strip_prefix("finished in ")?
        .strip_suffix('s')?;
    parts.next().is_none().then_some(duration)
}

fn valid_reported_duration(duration: &str) -> bool {
    let Some((whole, fractional)) = duration.split_once('.') else {
        return false;
    };
    decimal_count(whole).is_some()
        && fractional.len() == 2
        && fractional.bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) fn fork_join_stage<'a>(stdout: &'a str, case: &str) -> Option<(&'a str, u64)> {
    if case
        != "workspace_isolated_materialization::fork_join::red_prerequisite_timeout_and_source_mutation_cannot_join"
    {
        return None;
    }
    let header = format!("---- {case} stdout ----");
    let mut lines = stdout.lines();
    lines.find(|line| *line == header)?;
    lines
        .take_while(|line| !line.starts_with("---- ") && *line != "failures:")
        .filter_map(|line| {
            let (stage, ms) = line.strip_prefix("COCKPIT_FORK_JOIN:")?.split_once(':')?;
            if !valid_fork_join_stage(stage)
                || ms.is_empty()
                || !ms.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let ms = ms.parse::<u64>().ok().filter(|ms| *ms <= 90000)?;
            Some((stage, ms))
        })
        .last()
}

pub(super) fn valid_fork_join_stage(stage: &str) -> bool {
    matches!(
        stage,
        "fixture_hash"
            | "quality_checkout"
            | "workspace_checkout"
            | "quality_identity"
            | "workspace_identity"
            | "quality_copy"
            | "workspace_copy"
            | "quality_before_spawn"
            | "workspace_before_spawn"
            | "quality_probe"
            | "timeout_workspace_probe"
            | "quality_postjoin"
            | "workspace_postjoin"
            | "quality_cleanup"
            | "workspace_cleanup"
    )
}

pub(super) const FINALIZATION_TEST: &str =
    "finalization_cases_keep_typed_next_action_equal_across_cli_mcp_views_and_locales";

pub(super) fn valid_finalization_case(case: &str) -> bool {
    matches!(
        case,
        "RETAINED"
            | "RETAINED-PROTECTED"
            | "DELETED"
            | "ABANDONED"
            | "CORRUPT"
            | "IDENTITY-MISMATCH"
            | "CLEANUP-PENDING"
    )
}

pub(super) fn valid_finalization_operation(operation: &str) -> bool {
    matches!(
        operation,
        "fixture_git"
            | "attach"
            | "start"
            | "plan"
            | "preflight"
            | "checkpoint"
            | "verify"
            | "finish"
            | "archive"
            | "receipt"
            | "finalize"
            | "finalize_verify"
            | "mcp_outcomes"
            | "cli_machine_outcome"
            | "cli_handoff"
    )
}

pub(super) fn pending_finalization_work(stderr: &str) -> Option<(&str, &str)> {
    let mut pending = None;
    for line in stderr.lines() {
        let Some(marker) = line.strip_prefix("COCKPIT_FINALIZATION:") else {
            continue;
        };
        let mut parts = marker.split(':');
        let (case, operation, phase) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some()
            || !valid_finalization_case(case)
            || !valid_finalization_operation(operation)
        {
            return None;
        }
        match (phase, pending) {
            ("begin", None) => pending = Some((case, operation)),
            ("end", Some(current)) if current == (case, operation) => pending = None,
            _ => return None,
        }
    }
    pending
}

pub(super) fn valid_case_name(name: &str) -> bool {
    name.len() <= 192
        && name.split("::").all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

#[cfg(test)]
mod tests {
    use super::{completed_failed_case, pending_case};

    #[test]
    fn completed_failure_requires_a_matching_case_row_and_summary() {
        for name in ["manifest::fixture", "recovery::branch"] {
            let report = format!(
                "\nrunning 1 test\ntest {name} ... FAILED\n\nfailures:\n\n---- {name} stdout ----\nprivate text\n\nfailures:\n    {name}\n\ntest result: FAILED. 0 passed; 1 failed; finished in 0.01s\n"
            );
            assert_eq!(completed_failed_case(&report), Some(name));
            assert_eq!(
                completed_failed_case(&report.replace(" ... FAILED", " ... ok")),
                None
            );
            assert_eq!(
                completed_failed_case(&report.replace("    ", "    /private/")),
                None
            );
        }
    }

    #[test]
    fn reports_only_a_typed_stage_from_the_failed_case_section() {
        let case = "workspace_isolated_materialization::fork_join::red_prerequisite_timeout_and_source_mutation_cannot_join";
        let sample = format!(
            "\n---- {case} stdout ----\nCOCKPIT_FORK_JOIN:timeout_workspace_probe:123\nprivate/path\n\nfailures:\n"
        );
        assert_eq!(
            super::fork_join_stage(&sample, case),
            Some(("timeout_workspace_probe", 123))
        );
        assert_eq!(super::fork_join_stage(&sample, "different"), None);
        assert_eq!(
            super::fork_join_stage(
                &sample.replace("timeout_workspace_probe", "/private/path"),
                case
            ),
            None
        );
        assert_eq!(
            super::fork_join_stage(&sample.replace("123", "90001"), case),
            None
        );
    }

    #[test]
    fn finalization_progress_only_retains_unfinished_allowlisted_work() {
        let first = "COCKPIT_FINALIZATION:RETAINED:attach:begin
COCKPIT_FINALIZATION:RETAINED:attach:end
";
        let pending = "COCKPIT_FINALIZATION:DELETED:mcp_outcomes:begin
";
        assert_eq!(
            super::pending_finalization_work(&format!("{first}{pending}")),
            Some(("DELETED", "mcp_outcomes"))
        );
        assert_eq!(super::pending_finalization_work(first), None);
        assert_eq!(
            super::pending_finalization_work(&format!("{first}{pending}{pending}")),
            None
        );
        assert_eq!(
            super::pending_finalization_work(&pending.replace("DELETED", "/private")),
            None
        );
    }

    #[test]
    fn reports_the_serial_case_with_a_start_but_no_result() {
        assert_eq!(
            pending_case("\nrunning 2 tests\ntest a_completed ... ok\ntest group::b_waiting ... "),
            Some("group::b_waiting")
        );
    }

    #[test]
    fn ignores_completed_ambiguous_and_unbounded_external_text() {
        for invalid in [
            "test group::b_waiting ... ",
            "running 1 test\nrunning 1 test\ntest case ... ",
            "running 1 test\ntest case ... FAILED\n",
            "running 1 test\ntest case ... \nordinary output\n",
            "running 1 test\ntest /private/file ... ",
            "running 1 test\ntest case ... \ntest result: ok. ...",
            "running 1 test\ntest case\u{1b} ... ",
            "running 1 test\ntest a:::b ... ",
        ] {
            assert_eq!(pending_case(invalid), None, "{invalid:?}");
        }
        let long = format!("running 1 test\ntest {} ... ", "a".repeat(193));
        assert_eq!(pending_case(&long), None);
    }
}

#[cfg(test)]
mod cross_wi_refusal_tests {
    use super::*;
    use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{
        CASE, Fixture, Phase, RefusalDiagnostic, RefusalKind,
    };

    #[test]
    fn only_the_exact_failed_output_block_can_carry_the_refusal() {
        let expected = RefusalDiagnostic {
            fixture: Fixture::Reusable,
            phase: Phase::Recovered,
            kind: RefusalKind::UnknownOnly,
        };
        let frame = expected.test_frame();
        let raw = format!(
            "running 1 test\ntest {CASE} ... FAILED\n\nfailures:\n\n---- {CASE} stdout ----\n{frame}\n\nfailures:\n    {CASE}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s\n"
        );
        assert_eq!(cross_wi_refusal(&raw, ""), Some(expected));
        assert_eq!(cross_wi_refusal(&raw, &frame), None);
        let with_positive = raw
            .replace("running 1 test", "running 2 tests")
            .replace(
                &format!("test {CASE}"),
                &format!("test other ... ok\ntest {CASE}"),
            )
            .replace("0 passed;", "1 passed;");
        assert_eq!(cross_wi_refusal(&with_positive, ""), Some(expected));
        for bad in [
            format!("{frame}\n{raw}"),
            raw.replace(&frame, &format!("{frame}\n{frame}")),
            raw.replace("stdout ----", "stderr ----"),
            raw.replace("1 failed;", "0 failed;"),
            raw.replace("0 passed;", "1 passed;"),
            raw.replace("0 ignored;", "1 ignored;"),
            raw.replace("0 measured;", "1 measured;"),
            raw.replace("0 filtered out;", "n/a filtered out;"),
            raw.replace("0.10s", "0.1s"),
            raw.replace("0 filtered out; ", ""),
            raw.replace("finished in 0.10s", "finished in 0.10s; 1 failed"),
            format!("{raw}trailing record"),
            raw.replace("running 1 test", "running 2 tests").replace(
                &format!("test {CASE} ... FAILED"),
                &format!("test {CASE} ... ok\ntest {CASE} ... FAILED"),
            ),
            raw.replace(
                &format!("---- {CASE} stdout ----"),
                &format!("---- {CASE} stdout ----\n---- {CASE} stdout ----"),
            ),
            raw.replace(&format!("    {CASE}"), &format!("    {CASE}\n    {CASE}")),
            raw.replace("test result: FAILED.", "test result: ok."),
            raw.replace(CASE, "foreign_test"),
            raw.replace(&frame, &format!("{frame} extra")),
            raw.replace(&frame, "")
                .replace("running 1 test", &format!("running 1 test\n{frame}")),
        ] {
            assert_eq!(cross_wi_refusal(&bad, ""), None, "{bad}");
        }
    }
    #[test]
    fn exact_chain_rejects_success_foreign_duplicate_and_malformed_frames() {
        use cockpit_repository::CollaborationExecutionError;
        let error = CollaborationExecutionError::Blocked {
            work_item_id: "/private/workitem".into(),
            blockers: vec![],
            unknowns: vec!["private-contract-value".into()],
        };
        let kind = RefusalKind::from_error(&error).unwrap();
        let frame = kind.child_frame();
        assert!(!frame.contains("private"));
        assert!(
            RefusalDiagnostic::from_child(
                Some(0),
                frame.as_bytes(),
                Fixture::Ordinary,
                Phase::Initial
            )
            .is_none()
        );
        assert!(
            RefusalDiagnostic::from_child(
                None,
                frame.as_bytes(),
                Fixture::Ordinary,
                Phase::Initial
            )
            .is_none()
        );
        for bad in [
            format!(
                "{frame}
{frame}"
            ),
            format!("{frame} /private"),
            format!("other:{frame}"),
        ] {
            assert!(
                RefusalDiagnostic::from_child(
                    Some(1),
                    bad.as_bytes(),
                    Fixture::Ordinary,
                    Phase::Initial
                )
                .is_none()
            );
        }
        for fixture in [Fixture::Ordinary, Fixture::Reusable] {
            for phase in [Phase::Initial, Phase::Recovered] {
                let observed =
                    RefusalDiagnostic::from_child(Some(1), frame.as_bytes(), fixture, phase)
                        .unwrap();
                assert_eq!(observed.kind, RefusalKind::UnknownOnly);
                assert_eq!(
                    RefusalDiagnostic::from_fixture(Some(1), &observed.fixture_frame()),
                    Some(observed)
                );
                assert_eq!(
                    RefusalDiagnostic::from_failed_test_block(&observed.test_frame()),
                    Some(observed)
                );
                assert_eq!(
                    RefusalDiagnostic::from_failed_test_block(&observed.fixture_frame()),
                    None
                );
                assert_eq!(
                    RefusalDiagnostic::from_fixture(Some(1), &observed.test_frame()),
                    None
                );
                assert_eq!(
                    RefusalDiagnostic::from_fixture(
                        Some(1),
                        &format!(
                            "{}
{}",
                            observed.fixture_frame(),
                            observed.fixture_frame()
                        )
                    ),
                    None
                );
            }
        }
    }
}
