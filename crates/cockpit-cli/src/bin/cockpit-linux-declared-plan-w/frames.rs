use std::path::Path;

pub(super) const CASE: &str =
    "cli_and_mcp_share_a_read_only_plan_and_unauthorized_execution_only_records_rejection";

pub(super) fn exact_roster(out: &[u8]) -> bool {
    std::str::from_utf8(out)
        .is_ok_and(|out| out.lines().collect::<Vec<_>>() == [format!("{CASE}: test")])
}

fn frame(out: &str, is_success: bool) -> bool {
    let expected = if is_success { "ok" } else { "FAILED" };
    let totals = if is_success {
        "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in "
    } else {
        "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in "
    };
    let nonempty = out
        .lines()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    nonempty.first() == Some(&"running 1 test")
        && nonempty
            .get(1)
            .is_some_and(|line| *line == format!("test {CASE} ... {expected}"))
        && nonempty
            .last()
            .and_then(|line| line.strip_prefix(totals))
            .and_then(|tail| tail.strip_suffix('s'))
            .is_some_and(|time| {
                !time.is_empty()
                    && time
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b'.')
            })
}

pub(super) fn pass_frame(out: &[u8]) -> bool {
    std::str::from_utf8(out).is_ok_and(|out| frame(out, true))
}

pub(super) fn assertion_line(out: &[u8], err: &[u8], candidate: &Path) -> Option<u32> {
    let (out, err) = (
        std::str::from_utf8(out).ok()?,
        std::str::from_utf8(err).ok()?,
    );
    if !frame(out, false) {
        return None;
    }
    let prefix = format!("thread '{CASE}' (");
    let mut known = out
        .lines()
        .chain(err.lines())
        .filter_map(|line| line.strip_prefix(&prefix));
    let header = known.next()?;
    if known.next().is_some() {
        return None;
    }
    let (tid, location) = header.split_once(") panicked at ")?;
    if tid.is_empty() || !tid.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut location = location.strip_suffix(':')?.rsplitn(3, ':');
    let column = location.next()?.parse::<u32>().ok()?;
    let line = location.next()?.parse::<u32>().ok()?;
    let source = location.next()?;
    let canonical = candidate.join("crates/cockpit-cli/tests/declared_node_plan.rs");
    if column == 0
        || !(1..=453).contains(&line)
        || !(matches!(
            source,
            "tests/declared_node_plan.rs" | "crates/cockpit-cli/tests/declared_node_plan.rs"
        ) || Path::new(source).as_os_str() == canonical.as_os_str())
    {
        return None;
    }
    Some(line)
}

pub(super) fn command_family(
    stdout: &[u8],
    stderr: &[u8],
    candidate: &Path,
) -> Option<&'static str> {
    if assertion_line(stdout, stderr, candidate) != Some(31) {
        return None;
    }
    let mut matched = None;
    let prefix = format!("thread '{CASE}' (");
    for stream in [
        std::str::from_utf8(stdout).ok()?,
        std::str::from_utf8(stderr).ok()?,
    ] {
        let lines = stream.lines().collect::<Vec<_>>();
        for window in lines.windows(2) {
            if window[0].starts_with(&prefix) {
                let (word, _) = window[1].split_once(": ")?;
                let family = match word {
                    "attach" => "attach",
                    "profile" => "profile_confirm",
                    "start" => "start",
                    "preflight" => "preflight",
                    "checkpoint" => "checkpoint",
                    "work-item" => "work_item_controls",
                    "verify" => "verify_read_only_plan",
                    _ => return None,
                };
                if matched.replace(family).is_some() {
                    return None;
                }
            }
        }
    }
    matched
}

pub(super) fn verify_phase_terminal(
    stdout: &[u8],
    stderr: &[u8],
    candidate: &Path,
) -> Option<(Option<i32>, &'static str)> {
    if assertion_line(stdout, stderr, candidate) != Some(67) {
        return None;
    }
    let prefix = format!("thread '{CASE}' (");
    let mut result = None;
    for stream in [
        std::str::from_utf8(stdout).ok()?,
        std::str::from_utf8(stderr).ok()?,
    ] {
        let lines = stream.lines().collect::<Vec<_>>();
        for pair in lines.windows(2).filter(|pair| pair[0].starts_with(&prefix)) {
            let (code, phase) = pair[1]
                .strip_prefix("verify_phase_terminal: ")?
                .split_once(' ')?;
            let code = if code == "null" {
                None
            } else {
                let value = code.parse::<i32>().ok()?;
                if value == 0 || value.to_string() != code {
                    return None;
                }
                Some(value)
            };
            let phase = match phase {
                "declared_contract" => "declared_contract",
                "snapshot_discover" => "snapshot_discover",
                "filter_capture_failed" => "filter_capture_failed",
                "filter_lookup_invalid" => "filter_lookup_invalid",
                "filter_present_system" => "filter_present_system",
                "filter_present_global" => "filter_present_global",
                "filter_present_local" => "filter_present_local",
                "filter_present_multiple" => "filter_present_multiple",
                "filter_present_scope_unknown" => "filter_present_scope_unknown",
                "index_capture_failed" => "index_capture_failed",
                "index_query_failed" => "index_query_failed",
                "index_gitlink" => "index_gitlink",
                "snapshot_capture" => "snapshot_capture",
                "snapshot_root_or_head" => "snapshot_root_or_head",
                "snapshot_digest" => "snapshot_digest",
                "route_preconditions" => "route_preconditions",
                "node_plan" => "node_plan",
                "coherent_recheck" => "coherent_recheck",
                "unknown" => "unknown",
                _ => return None,
            };
            if result.replace((code, phase)).is_some() {
                return None;
            }
        }
    }
    result
}

pub(super) fn phase(line: u32) -> &'static str {
    match line {
        28..=36 | 67 | 62 => "cli_command_nonzero",
        37..=63 => "mcp_transport",
        64..=87 => "fixture_git_or_snapshot",
        88..=198 => "fixture_setup",
        199..=246 => "plan_parity_or_readonly",
        247..=272 => "filter_refusal",
        273..=292 => "stale_contract_refusal",
        293..=355 => "authorization_plan_refusal",
        356..=414 => "authorization_cli_audit",
        415..=453 => "authorization_mcp_audit",
        _ => "source_assertion_unclassified",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red(headers: &str) -> String {
        format!(
            "\nrunning 1 test\ntest {CASE} ... FAILED\n\nfailures:\n\n---- {CASE} stdout ----\n{headers}\n\nfailures:\n    {CASE}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s\n"
        )
    }

    #[test]
    fn typed_verify_terminal_rejects_duplicate_foreign_and_zero_frames() {
        let candidate = Path::new("/candidate");
        let header = format!(
            "thread '{CASE}' (7008) panicked at crates/cockpit-cli/tests/declared_node_plan.rs:67:9:"
        );
        let frame = |line: &str| red(&format!("{header}\n{line}"));
        for (line, expect) in [
            (
                "verify_phase_terminal: 1 route_preconditions",
                Some((Some(1), "route_preconditions")),
            ),
            (
                "verify_phase_terminal: null unknown",
                Some((None, "unknown")),
            ),
            ("verify_phase_terminal: 0 node_plan", None),
            ("verify_phase_terminal: 1 private-raw-phase", None),
            ("verify_phase_terminal: 01 node_plan", None),
        ] {
            assert_eq!(
                verify_phase_terminal(frame(line).as_bytes(), b"", candidate),
                expect
            );
        }
        let good = frame("verify_phase_terminal: 1 coherent_recheck");
        assert_eq!(
            verify_phase_terminal(good.as_bytes(), good.as_bytes(), candidate),
            None
        );
        let foreign = good.replace(":67:", ":68:");
        assert_eq!(
            verify_phase_terminal(foreign.as_bytes(), b"", candidate),
            None
        );
    }

    #[test]
    fn line_requires_exact_single_native_frame() {
        let candidate = Path::new("/candidate");
        let exact = format!(
            "thread '{CASE}' (7008) panicked at crates/cockpit-cli/tests/declared_node_plan.rs:207:9:"
        );
        assert_eq!(
            assertion_line(red(&exact).as_bytes(), b"", candidate),
            Some(207)
        );
        for malformed in [
            red(&format!("{exact}\n{exact}")),
            red(&exact.replace("crates/cockpit-cli", "/foreign")),
            red(&exact.replace(":207:", ":454:")),
            red(&exact).replace("running 1 test", "running 0 tests"),
            red(&exact).replace("0 passed; 1 failed", "1 passed; 0 failed"),
        ] {
            assert_eq!(assertion_line(malformed.as_bytes(), b"", candidate), None);
        }
    }

    #[test]
    fn family_under_line_31_is_exact_and_untrusted_output_is_not_followed() {
        let candidate = Path::new("/candidate");
        let assertion = format!(
            "thread '{CASE}' (7008) panicked at crates/cockpit-cli/tests/declared_node_plan.rs:31:5:"
        );
        for (word, expected) in [
            ("attach", "attach"),
            ("profile", "profile_confirm"),
            ("start", "start"),
            ("preflight", "preflight"),
            ("checkpoint", "checkpoint"),
            ("work-item", "work_item_controls"),
            ("verify", "verify_read_only_plan"),
        ] {
            let output = red(&format!(
                "{assertion}\n{word}: raw stays private\nstart: unrelated"
            ));
            assert_eq!(
                command_family(output.as_bytes(), b"", candidate),
                Some(expected)
            );
        }
        for dubious in [
            red(&format!("{assertion}\nother: unknown")),
            red(&format!(
                "{assertion}\n\npreflight: not the actual next line"
            )),
            red(&format!(
                "{}\npreflight: different line",
                assertion.replace(":31:", ":207:")
            )),
            red(&format!(
                "{assertion}\npreflight: x\n{assertion}\npreflight: x"
            )),
            red(&format!(
                "{}\npreflight: wrong path",
                assertion.replace("crates/cockpit-cli", "/foreign")
            )),
        ] {
            assert_eq!(command_family(dubious.as_bytes(), b"", candidate), None);
        }
    }

    #[test]
    fn roster_and_green_are_not_generic_success() {
        assert!(exact_roster(format!("{CASE}: test\n").as_bytes()));
        assert!(!exact_roster(b"another: test\n"));
        let green = format!(
            "\nrunning 1 test\ntest {CASE} ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n"
        );
        assert!(pass_frame(green.as_bytes()));
        assert!(!pass_frame(
            green.replace("1 passed", "0 passed").as_bytes()
        ));
    }
}
