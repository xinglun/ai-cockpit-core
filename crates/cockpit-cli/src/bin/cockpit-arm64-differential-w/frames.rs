const MAX_CASES: usize = 4096;
const MAX_ROSTER_CASE_BYTES: usize = 512;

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

const SOURCE_PATH: &str =
    "crates/cockpit-cli/src/local_repository_gates/hosted/release_tests_source.rs";
const PACKAGE_PATH: &str = "src/local_repository_gates/hosted/release_tests_source.rs";

pub(super) const PARENT: &str = "local_repository_gates::hosted::release_tests_source::real_common_registered_cargo_runs_exact_fixture_and_refuses_zero_selected";
pub(super) const HELPER: &str =
    "local_repository_gates::hosted::release_tests_source::owned_common_cargo_fixture";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Evidence {
    pub(super) status: &'static str,
    pub(super) line: Option<u32>,
    pub(super) nested_phase: Option<&'static str>,
}

const PHASES: &[&str] = &[
    "pre_dispatch_configuration",
    "observer_route",
    "owned_capture_unknown",
    "post_dispatch_configuration",
    "child_nonzero",
    "required_output_missing",
    "child_timeout",
    "child_signal",
    "cleanup_uncertain",
    "interrupted",
    "child_terminal_unknown",
    "event_metadata",
    "warning_stream",
    "test_execution_unconfirmed",
];

fn panic_line(line: &str, case: &str, source: &std::path::Path) -> Option<u32> {
    let leading = format!("thread '{case}' (");
    let (tid, location) = line.strip_prefix(&leading)?.split_once(") panicked at ")?;
    if tid.is_empty() || !tid.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (path, row, col) = {
        let mut parts = location.strip_suffix(':')?.rsplitn(3, ':');
        let col = parts.next()?;
        let row = parts.next()?;
        let path = parts.next()?;
        (path, row, col)
    };
    if path != SOURCE_PATH
        && path != PACKAGE_PATH
        && std::path::Path::new(path) != source.join(SOURCE_PATH)
    {
        return None;
    }
    if col.parse::<u16>().ok()? == 0 {
        return None;
    }
    row.parse().ok()
}

fn finite_name(case: &str, line: u32, following: &str) -> &'static str {
    match (case, line) {
        (PARENT, 1555) => "parent_child_launch",
        (PARENT, 1556) => "parent_child_nonzero",
        (PARENT, 1562) => "parent_terminal_missing",
        (HELPER, 1652) => "pinned_cargo_resolve",
        (HELPER, 1658) if following.starts_with("called \x60Result::unwrap()\x60 on an \x60Err\x60 value: Os { code: 2, kind: NotFound,") => "rustup_home_not_found",
        (HELPER, 1658) => "rustup_home_resolve",
        (HELPER, 1672) => "lease_establish",
        (HELPER, 1673) => "executable_paths",
        (HELPER, 1687) => "positive_gate",
        (HELPER, 1688) => "positive_observed_state",
        (HELPER, 1690) => "positive_dispatch_marker",
        (HELPER, 1692) => "zero_selector_refusal",
        (HELPER, 1693 | 1694) => "source_custody",
        (HELPER, 1718 | 1719 | 1720) => "ancestor_config_refusal",
        (HELPER, 1721 | 1722 | 1723) => "ancestor_refusal_side_effect",
        (HELPER, 1754 | 1755) => "committed_config_refusal",
        (HELPER, 1573) => "helper_argument_contract",
        (HELPER, 1632) => "fixture_git",
        _ => "source_assertion_unclassified",
    }
}

pub(super) fn exact_assertion(
    case: &str,
    stdout: &[u8],
    stderr: &[u8],
    source: &std::path::Path,
) -> Evidence {
    let mut found = None;
    for bytes in [stdout, stderr] {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return withheld("output_unbound");
        };
        let mut lines = text.lines().peekable();
        while let Some(line) = lines.next() {
            if let Some(row) = panic_line(line, case, source) {
                if found.is_some() {
                    return withheld("ambiguous_panic");
                }
                let following = lines.peek().copied().unwrap_or_default();
                let nested_phase = if row == 1687 && case == HELPER {
                    let quote = [
                        "called \x60Result::unwrap()\x60 on an \x60Err\x60 value: SourceGateFailure { phase: \"",
                        "registered source Gate stopped at ",
                    ];
                    quote.iter().find_map(|prefix| {
                        let found = following.strip_prefix(prefix)?;
                        PHASES.iter().copied().find(|phase| {
                            found == *phase
                                || found
                                    .strip_prefix(phase)
                                    .is_some_and(|tail| tail.starts_with('"'))
                        })
                    })
                } else {
                    None
                };
                found = Some(Evidence {
                    status: finite_name(case, row, following),
                    line: Some(row),
                    nested_phase,
                });
            }
        }
    }
    found.unwrap_or_else(|| withheld("panic_unbound"))
}

pub(super) fn witnessed_helper(stdout: &[u8]) -> bool {
    std::str::from_utf8(stdout).is_ok_and(|text| {
        text.lines()
            .filter(|line| *line == "common-local-terminal")
            .count()
            == 1
    })
}

pub(super) fn withheld(status: &'static str) -> Evidence {
    Evidence {
        status,
        line: None,
        nested_phase: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format_row(case: &str, row: u32, details: &str) -> String {
        format!("thread '{case}' (112) panicked at {SOURCE_PATH}:{row}:10:\n{details}\n")
    }

    #[test]
    fn exact_source_owner_line_and_missing_home_are_typed() {
        let source = std::path::Path::new("/checked");
        let nested = format_row(
            HELPER,
            1658,
            "called \x60Result::unwrap()\x60 on an \x60Err\x60 value: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }",
        );
        let parent = format_row(PARENT, 1556, "\n");
        assert_eq!(
            exact_assertion(HELPER, b"", nested.as_bytes(), source).status,
            "rustup_home_not_found"
        );
        assert_eq!(
            exact_assertion(PARENT, parent.as_bytes(), nested.as_bytes(), source).status,
            "parent_child_nonzero"
        );
        assert_eq!(
            exact_assertion(HELPER, b"", parent.as_bytes(), source).status,
            "panic_unbound"
        );
        assert_eq!(
            exact_assertion(HELPER, nested.as_bytes(), nested.as_bytes(), source).status,
            "ambiguous_panic"
        );
        let foreign = nested.replace(SOURCE_PATH, "/foreign/release_tests_source.rs");
        assert_eq!(
            exact_assertion(HELPER, b"", foreign.as_bytes(), source).status,
            "panic_unbound"
        );
    }

    #[test]
    fn cargo_phase_only_accepts_known_token_at_exact_positive_gate_line() {
        let source = std::path::Path::new("/checked");
        let typed = format_row(
            HELPER,
            1687,
            "called \x60Result::unwrap()\x60 on an \x60Err\x60 value: SourceGateFailure { phase: \"pre_dispatch_configuration\", ... }",
        );
        assert_eq!(
            exact_assertion(HELPER, b"", typed.as_bytes(), source).nested_phase,
            Some("pre_dispatch_configuration")
        );
        let foreign = typed.replace("pre_dispatch_configuration", "credentials=/raw");
        assert_eq!(
            exact_assertion(HELPER, b"", foreign.as_bytes(), source).nested_phase,
            None
        );
        let wrong = typed.replace(":1687:", ":1658:");
        assert_eq!(
            exact_assertion(HELPER, b"", wrong.as_bytes(), source).nested_phase,
            None
        );
        assert!(witnessed_helper(b"\ncommon-local-terminal\n"));
        assert!(!witnessed_helper(
            b"\ncommon-local-terminal\ncommon-local-terminal\n"
        ));
    }
}
