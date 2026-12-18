use std::collections::BTreeSet;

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

pub(super) fn direct_failure<'a>(bytes: &[u8], roster: &[&'a str]) -> Option<Vec<&'a str>> {
    let report = std::str::from_utf8(bytes).ok()?;
    if !report.ends_with('\n') || report.contains('\r') || roster.is_empty() {
        return None;
    }
    let mut rows = report.trim_matches('\n').lines();
    let declared = roster.len();
    let label = if declared == 1 { "test" } else { "tests" };
    if rows.next()? != format!("running {declared} {label}") {
        return None;
    }
    let mut failed = Vec::new();
    let mut passed = 0;
    let mut ignored = 0;
    for name in roster {
        let (expected, outcome) = rows.next()?.strip_prefix("test ")?.split_once(" ... ")?;
        if expected != *name {
            return None;
        }
        match outcome {
            "ok" => passed += 1,
            "FAILED" => failed.push(*name),
            "ignored" => ignored += 1,
            other
                if other
                    .strip_prefix("ignored, ")
                    .is_some_and(|reason| !reason.is_empty()) =>
            {
                ignored += 1
            }
            _ => return None,
        }
    }
    if failed.is_empty()
        || failed.len() > MAX_EXPORTED
        || failed
            .iter()
            .any(|name| name.len() > MAX_EXPORTED_CASE_BYTES)
        || rows.next()? != ""
        || rows.next()? != "failures:"
        || rows.next()? != ""
    {
        return None;
    }
    let mut sections = BTreeSet::new();
    loop {
        let row = rows.next()?;
        if row == "failures:" {
            break;
        }
        if let Some(heading) = row.strip_prefix("---- ") {
            let name = heading.strip_suffix(" stdout ----")?;
            if !failed.contains(&name) || !sections.insert(name) {
                return None;
            }
        } else {
            let candidate = row.trim();
            if candidate.starts_with("running ")
                || candidate.starts_with("test result:")
                || candidate.starts_with("test ") && candidate.contains(" ... ")
                || candidate.starts_with("---- ")
                || candidate == "failures:"
            {
                return None;
            }
        }
    }
    for name in &failed {
        if rows.next()? != format!("    {name}") {
            return None;
        }
    }
    if rows.next()? != "" {
        return None;
    }
    let expected = format!(
        "test result: FAILED. {passed} passed; {} failed; {ignored} ignored; 0 measured; 0 filtered out; finished in ",
        failed.len()
    );
    let duration = rows.next()?.strip_prefix(expected.as_str())?;
    (sane_duration(duration) && rows.next().is_none()).then_some(failed)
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
        assert!(direct_failure(outcome.as_bytes(), &cases).is_none());
    }

    #[test]
    fn strict_outer_accepts_only_full_roster_and_consistent_failure_rollup() {
        let cases = roster(ROSTER).unwrap();
        assert_eq!(
            direct_failure(REPORT.as_bytes(), &cases),
            Some(vec!["regular_assertion"])
        );
        for mutation in [
            REPORT.replace(
                "opaque fixture text",
                "running 1 test\ntest synthetic::nested_output ... FAILED",
            ),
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
                direct_failure(mutation.as_bytes(), &cases).is_none(),
                "{mutation}"
            );
        }
    }
}
