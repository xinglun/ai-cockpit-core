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
    use super::pending_case;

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
