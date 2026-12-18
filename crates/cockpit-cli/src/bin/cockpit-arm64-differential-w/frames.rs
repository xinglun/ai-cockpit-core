const MAX_CASES: usize = 4096;
const MAX_ROSTER_CASE_BYTES: usize = 512;
const MAX_EXPORTED_CASE_BYTES: usize = 160;
const MAX_EXPORTED: usize = 4;

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ROSTER_CASE_BYTES
        && name.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

pub(super) fn roster(bytes: &[u8]) -> Result<Vec<&str>, &'static str> {
    let report = std::str::from_utf8(bytes).map_err(|_| "invalid_framing")?;
    if report.is_empty() {
        return Err("empty");
    }
    if !report.ends_with('\n') || report.contains('\r') {
        return Err("invalid_framing");
    }
    let mut cases = Vec::new();
    for line in report.lines() {
        let name = line.strip_suffix(": test").ok_or("unsupported_row")?;
        if !valid_name(name) {
            return Err("invalid_name");
        }
        if cases.last().is_some_and(|previous| *previous >= name) {
            return Err("duplicate_or_unsorted");
        }
        if cases.len() == MAX_CASES {
            return Err("over_limit");
        }
        cases.push(name);
    }
    if cases.is_empty() {
        Err("empty")
    } else {
        Ok(cases)
    }
}

fn number(text: &str) -> Option<usize> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: usize = text.parse().ok()?;
    (value.to_string() == text).then_some(value)
}

fn sane_duration(text: &str) -> bool {
    let Some((whole, fraction)) = text.strip_suffix('s').and_then(|t| t.split_once('.')) else {
        return false;
    };
    number(whole).is_some() && fraction.len() == 2 && fraction.bytes().all(|b| b.is_ascii_digit())
}

fn verdict_row(row: &str) -> Option<(&str, &str)> {
    let (name, outcome) = row.strip_prefix("test ")?.split_once(" ... ")?;
    match outcome {
        "ok" | "FAILED" | "ignored" => Some((name, outcome)),
        other
            if other
                .strip_prefix("ignored, ")
                .is_some_and(|reason| !reason.is_empty()) =>
        {
            Some((name, outcome))
        }
        _ => None,
    }
}

fn full_roster_footer(line: &str, declared: usize) -> bool {
    let Some((status, summary)) = line
        .strip_prefix("test result: ")
        .and_then(|s| s.split_once(". "))
    else {
        return false;
    };
    if !matches!(status, "ok" | "FAILED") {
        return false;
    }
    let mut fields = summary.split("; ");
    let total = [
        " passed",
        " failed",
        " ignored",
        " measured",
        " filtered out",
    ]
    .iter()
    .try_fold(0_usize, |total, prefix| {
        total.checked_add(number(fields.next()?.strip_suffix(prefix)?)?)
    });
    total == Some(declared)
        && fields.next().is_some_and(|field| {
            field
                .strip_prefix("finished in ")
                .is_some_and(sane_duration)
        })
        && fields.next().is_none()
}

pub(super) fn direct_failure<'a>(
    bytes: &[u8],
    roster: &[&'a str],
) -> Result<Vec<&'a str>, &'static str> {
    let report = std::str::from_utf8(bytes).map_err(|_| "outer_stream_invalid")?;
    if !report.ends_with('\n') || report.contains('\r') || roster.is_empty() {
        return Err("outer_stream_invalid");
    }
    let mut rows = report.trim_matches('\n').lines();
    let declared = roster.len();
    let label = if declared == 1 { "test" } else { "tests" };
    if rows.next() != Some(format!("running {declared} {label}").as_str()) {
        return Err("outer_header");
    }
    let mut failed = Vec::new();
    let mut passed = 0;
    let mut ignored = 0;
    for name in roster {
        let (observed, outcome) = rows.next().and_then(verdict_row).ok_or("outer_rows")?;
        if observed != *name {
            return Err("outer_rows");
        }
        match outcome {
            "ok" => passed += 1,
            "FAILED" => failed.push(*name),
            _ => ignored += 1,
        }
    }
    if failed.is_empty()
        || failed.len() > MAX_EXPORTED
        || failed
            .iter()
            .any(|name| name.len() > MAX_EXPORTED_CASE_BYTES)
    {
        return Err("outer_failure_bounds");
    }
    if rows.next() != Some("") || rows.next() != Some("failures:") || rows.next() != Some("") {
        return Err("outer_failures_intro");
    }
    let expected = format!(
        "test result: FAILED. {passed} passed; {} failed; {ignored} ignored; 0 measured; 0 filtered out; finished in ",
        failed.len()
    );
    let duration = rows
        .next_back()
        .and_then(|row| row.strip_prefix(expected.as_str()))
        .ok_or("outer_tail")?;
    if !sane_duration(duration) || rows.next_back() != Some("") {
        return Err("outer_tail");
    }
    for name in failed.iter().rev() {
        if rows.next_back() != Some(format!("    {name}").as_str()) {
            return Err("outer_tail");
        }
    }
    if rows.next_back() != Some("failures:") {
        return Err("outer_tail");
    }
    if let Some(first) = rows.next() {
        let section = first
            .strip_prefix("---- ")
            .and_then(|line| line.strip_suffix(" stdout ----"));
        if !section.is_some_and(|name| failed.contains(&name)) {
            return Err("outer_panic_boundary");
        }
    }
    for row in rows {
        let candidate = row.trim();
        if full_roster_footer(candidate, declared)
            || verdict_row(candidate).is_some_and(|(name, _)| roster.binary_search(&name).is_ok())
        {
            return Err("outer_conflicting_scope");
        }
    }
    Ok(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROSTER: &[u8] = b"accepted: test\nintentionally_ignored: test\nregular_assertion: test\n";
    const REPORT: &str = "\nrunning 3 tests\ntest accepted ... ok\ntest intentionally_ignored ... ignored, reason\ntest regular_assertion ... FAILED\n\nfailures:\n\n---- regular_assertion stdout ----\n\nopaque fixture text\n\n\nfailures:\n    regular_assertion\n\ntest result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n";

    #[test]
    fn strict_roster_rejects_duplicates_non_tests_untrusted_names_and_truncation() {
        assert_eq!(roster(ROSTER).unwrap().len(), 3);
        for bad in [
            "a: test\na: test\n",
            "z: test\na: test\n",
            "x: benchmark\n",
            "x;fake: test\n",
            "alone: test",
        ] {
            assert!(roster(bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn known_long_linux_name_is_required_in_roster_but_cannot_be_exported() {
        let name = "local_repository_gates::hosted::release_tests_source::paired_coordination::tests::specialized_source_enrollment_refuses_renamed_rows_changed_argv_and_generic_commands";
        assert_eq!(name.len(), 166);
        let list = format!("{name}: test\n");
        let cases = roster(list.as_bytes()).unwrap();
        assert_eq!(cases, [name]);
        let outcome = format!(
            "\nrunning 1 test\ntest {name} ... FAILED\n\nfailures:\n\nfailures:\n    {name}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n"
        );
        assert!(direct_failure(outcome.as_bytes(), &cases).is_err());
    }

    #[test]
    fn strict_outer_accepts_only_full_roster_and_consistent_failure_rollup() {
        let cases = roster(ROSTER).unwrap();
        assert_eq!(
            direct_failure(REPORT.as_bytes(), &cases),
            Ok(vec!["regular_assertion"])
        );
        let protected = REPORT.replace(
            "opaque fixture text",
            "running 1 test\ntest synthetic::nested_output ... FAILED\n\nfailures:\n\n---- synthetic::nested_output stdout ----\n\nfailures:\n    synthetic::nested_output\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        );
        assert_eq!(
            direct_failure(protected.as_bytes(), &cases),
            Ok(vec!["regular_assertion"])
        );
        for mutation in [
            REPORT.replace("opaque fixture text", "test accepted ... FAILED"),
            REPORT.replace("opaque fixture text", "test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"),
            REPORT.replace("test accepted ... ok", "test accepted ... \nrunning 1 test\ntest synthetic::nested_output ... ok\nok"),
            REPORT.replace("test accepted ... ok", "test another::name ... ok"),
            REPORT.replace("    regular_assertion", "    accepted"),
            REPORT.replace("1 passed; 1 failed", "0 passed; 2 failed"),
            REPORT.replace(
                "---- regular_assertion stdout ----",
                "---- accepted stdout ----",
            ),
            format!("{REPORT}running 1 test\n"),
            REPORT.trim_end().to_owned(),
        ] {
            assert!(
                direct_failure(mutation.as_bytes(), &cases).is_err(),
                "{mutation}"
            );
        }
    }
}
