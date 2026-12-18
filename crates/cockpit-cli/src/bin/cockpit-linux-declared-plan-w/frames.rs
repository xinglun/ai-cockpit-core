use std::path::Path;

pub(super) const CASE: &str = "hosted_pr_and_push_governance_read_archive_timing_per_work_item";

pub(super) fn exact_roster(out: &[u8]) -> bool {
    std::str::from_utf8(out)
        .is_ok_and(|out| out.lines().collect::<Vec<_>>() == [format!("{CASE}: test")])
}

pub(super) fn authenticated_filtered_count(out: &[u8]) -> Option<usize> {
    let out = std::str::from_utf8(out).ok()?.strip_suffix('\n')?;
    let mut names = std::collections::BTreeSet::new();
    for line in out.lines() {
        let name = line.strip_suffix(": test")?;
        if name.is_empty()
            || name.len() > 512
            || names.len() >= 4096
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':'))
            || !names.insert(name)
        {
            return None;
        }
    }
    names.contains(CASE).then(|| names.len() - 1)
}

fn frame(out: &str, is_success: bool, filtered: usize) -> bool {
    let expected = if is_success { "ok" } else { "FAILED" };
    let totals = if is_success {
        format!(
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; {filtered} filtered out; finished in "
        )
    } else {
        format!(
            "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; {filtered} filtered out; finished in "
        )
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
            .and_then(|line| line.strip_prefix(&totals))
            .and_then(|tail| tail.strip_suffix('s'))
            .is_some_and(|time| {
                !time.is_empty()
                    && time
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b'.')
            })
}

pub(super) fn pass_frame(out: &[u8], filtered: usize) -> bool {
    std::str::from_utf8(out).is_ok_and(|out| frame(out, true, filtered))
}

pub(super) fn assertion_line(
    out: &[u8],
    err: &[u8],
    candidate: &Path,
    filtered: usize,
) -> Option<u32> {
    let (out, err) = (
        std::str::from_utf8(out).ok()?,
        std::str::from_utf8(err).ok()?,
    );
    if !frame(out, false, filtered) {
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
    let canonical = candidate.join("crates/cockpit-cli/tests/native_local_gate_dispatch.rs");
    if column == 0
        || !(1..=3200).contains(&line)
        || !(matches!(
            source,
            "tests/native_local_gate_dispatch.rs"
                | "crates/cockpit-cli/tests/native_local_gate_dispatch.rs"
        ) || Path::new(source).as_os_str() == canonical.as_os_str())
    {
        return None;
    }
    Some(line)
}

pub(super) fn archive_observation(
    out: &[u8],
    err: &[u8],
    candidate: &Path,
    filtered: usize,
) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    if !(2990..=3120).contains(&assertion_line(out, err, candidate, filtered)?) {
        return None;
    }
    const PHASES: &[&str] = &[
        "plan_child",
        "hosted_child",
        "governance_report_read",
        "governance_report_decode",
        "governance_state",
        "inventory_shape",
        "inventory_count",
        "inventory_member",
        "inventory_state",
        "findings_shape",
        "findings_count",
        "finding_member",
        "gate_report_read",
        "gate_report_decode",
        "gate_launch",
        "gate_state",
    ];
    const LABELS: &[&str] = &[
        "active-only",
        "active-problem",
        "attached-empty",
        "introduce",
        "second-archive",
        "review",
        "direct-review",
        "close",
        "mixed",
        "mixed-bound-active",
        "mixed-provisional-active",
        "mixed-bound-active-invalid-registration",
        "reconcile-registry",
        "closed-verification-missing",
        "verification-not-recorded",
        "mixed-unconfirmed-history",
    ];
    let prefix = format!("thread '{CASE}' (");
    let mut found = None;
    for stream in [
        std::str::from_utf8(out).ok()?,
        std::str::from_utf8(err).ok()?,
    ] {
        let mut lines = stream.lines();
        while let Some(line) = lines.next() {
            if !line.starts_with(&prefix) {
                continue;
            }
            let mut assertion = lines.next()?;
            for prefix in ["assertion `left == right` failed: ", "assertion failed: "] {
                assertion = assertion.strip_prefix(prefix).unwrap_or(assertion);
            }
            let (phase, scenario) = assertion
                .strip_prefix("archive_timing phase=")?
                .split_once(" scenario=")?;
            let scenario = scenario.split_whitespace().next()?;
            let phase = *PHASES.iter().find(|item| **item == phase)?;
            let (label, event_target) = scenario.rsplit_once('-')?;
            let (label, event) = label.rsplit_once('-')?;
            let label = *LABELS.iter().find(|candidate| **candidate == label)?;
            let event = match event {
                "pull_request" => "pull_request",
                "push" => "push",
                _ => return None,
            };
            let target = match event_target {
                "main" => "main",
                "develop" => "develop",
                _ => return None,
            };
            if found.replace((phase, label, event, target)).is_some() {
                return None;
            }
        }
    }
    found
}

pub(super) fn hosted_status_mismatch(
    out: &[u8],
    err: &[u8],
    candidate: &Path,
    filtered: usize,
) -> Option<(&'static str, i32)> {
    let (phase, label, event, target) = archive_observation(out, err, candidate, filtered)?;
    if phase != "hosted_child" {
        return None;
    }
    let scenario = format!(
        "assertion `left == right` failed: archive_timing phase=hosted_child scenario={label}-{event}-{target}"
    );
    let header = format!("thread '{CASE}' (");
    let decode = |text: &str| {
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if !line.starts_with(&header) {
                continue;
            }
            let body = lines.next()?;
            if body != scenario && body.split_once(" report_fact=").map(|(head, _)| head) != Some(scenario.as_str()) {
                return None;
            }
            let observed = match lines.next()?.trim_start() {
                "left: Some(0)" => "exit_0",
                "left: Some(1)" => "exit_1",
                "left: Some(2)" => "exit_2",
                "left: Some(101)" => "exit_101",
                "left: None" => "no_exit_code",
                _ => return None,
            };
            let expected = match lines.next()?.trim_start() {
                "right: Some(0)" => 0,
                "right: Some(1)" => 1,
                _ => return None,
            };
            if matches!((observed, expected), ("exit_0", 0) | ("exit_1", 1)) {
                return None;
            }
            return Some((observed, expected));
        }
        None
    };
    decode(std::str::from_utf8(out).ok()?).or_else(|| decode(std::str::from_utf8(err).ok()?))
}

pub(super) fn hosted_report_fact(out: &[u8], err: &[u8], candidate: &Path, filtered: usize) -> Option<&'static str> {
    if assertion_line(out, err, candidate, filtered)? != 3038
        || archive_observation(out, err, candidate, filtered)? != ("hosted_child", "active-only", "pull_request", "main")
        || hosted_status_mismatch(out, err, candidate, filtered)? != ("exit_1", 0) {
        return None;
    }
    let prefix = format!("thread '{CASE}' (");
    let allowed = ["missing_ordinary_clock", "missing_repository", "report_missing", "report_unreadable", "report_unknown", "preflight_gate_runner", "preflight_source_budget", "preflight_rust_only", "preflight_rust_only_unavailable", "preflight_unknown", "execution_failed", "docs_phase_deadline", "docs_cleanup_unconfirmed", "docs_gate_interrupted", "docs_impact_stale", "docs_gate_timeout", "docs_launch_failed", "docs_quality_failed", "docs_test_unconfirmed", "docs_finalize_invalid", "docs_evidence_missing", "docs_lifecycle_stale", "docs_lifecycle_invalid", "execution_interrupted", "execution_impact_stale", "execution_merge_stale", "execution_deadline", "execution_multiple_known_roots", "execution_root_unknown", "gov_gate_zero_postcheck", "gov_gate_missing", "gov_gate_exit_unknown", "gov_report_unreadable", "gov_report_passed_gate_nonzero", "gov_report_metadata_error", "gov_report_archive_unavailable", "gov_report_policy_invalid", "gov_report_unknown_problem", "gov_report_missing_terminal", "gov_report_multiple", "gov_report_other_finding", "gov_no_report_route_binding", "gov_no_report_contract_binding", "gov_no_report_verification_binding", "gov_no_report_inventory_read", "gov_no_report_publication", "gov_no_report_other", "gate_result_failed"];
    for stream in [out, err] {
        let mut lines = std::str::from_utf8(stream).ok()?.lines();
        while let Some(line) = lines.next() {
            if line.starts_with(&prefix) {
                let fact = lines.next()?.strip_prefix("assertion `left == right` failed: archive_timing phase=hosted_child scenario=active-only-pull_request-main report_fact=")?;
                return allowed.into_iter().find(|item| *item == fact);
            }
        }
    }
    None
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
    fn exact_archive_assertion_exports_only_admitted_metadata() {
        let candidate = Path::new("/candidate");
        let frame = |body: &str| {
            red(&format!(
                "thread '{CASE}' (7008) panicked at crates/cockpit-cli/tests/native_local_gate_dispatch.rs:3040:9:\n{body}"
            ))
        };
        let valid = frame(
            "assertion `left == right` failed: archive_timing phase=hosted_child scenario=mixed-bound-active-push-main",
        );
        assert_eq!(
            archive_observation(valid.as_bytes(), b"", candidate, 0),
            Some(("hosted_child", "mixed-bound-active", "push", "main"))
        );
        assert_eq!(
            archive_observation(valid.as_bytes(), valid.as_bytes(), candidate, 0),
            None
        );
        assert_eq!(
            archive_observation(
                frame("archive_timing phase=opaque scenario=active-only-push-main").as_bytes(),
                b"",
                candidate,
                0
            ),
            None
        );
    }

    #[test]
    fn hosted_status_decodes_only_the_bound_assert_equals_frame() {
        let candidate = Path::new("/candidate");
        let fixture = |left: &str, right: &str| {
            red(&format!("thread '{CASE}' (7) panicked at crates/cockpit-cli/tests/native_local_gate_dispatch.rs:3038:13:\nassertion `left == right` failed: archive_timing phase=hosted_child scenario=active-only-pull_request-main\n  left: {left}\n right: {right}"))
        };
        for (raw, expected) in [("Some(2)", Some(("exit_2", 0))), ("None", Some(("no_exit_code", 0))), ("Some(0)", None), ("Some(77)", None)] {
            let out = fixture(raw, "Some(0)");
            assert_eq!(hosted_status_mismatch(out.as_bytes(), b"", candidate, 0), expected);
            assert_eq!(hosted_status_mismatch(out.as_bytes(), out.as_bytes(), candidate, 0), None);
        }
        let foreign = fixture("Some(2)", "Some(77)");
        assert_eq!(hosted_status_mismatch(foreign.as_bytes(), b"", candidate, 0), None);
    }

    #[test]
    fn line_requires_exact_single_native_frame() {
        let candidate = Path::new("/candidate");
        let exact = format!(
            "thread '{CASE}' (7008) panicked at crates/cockpit-cli/tests/native_local_gate_dispatch.rs:207:9:"
        );
        assert_eq!(
            assertion_line(red(&exact).as_bytes(), b"", candidate, 0),
            Some(207)
        );
        for malformed in [
            red(&format!("{exact}\n{exact}")),
            red(&exact.replace("crates/cockpit-cli", "/foreign")),
            red(&exact.replace(":207:", ":3201:")),
            red(&exact).replace("running 1 test", "running 0 tests"),
            red(&exact).replace("0 passed; 1 failed", "1 passed; 0 failed"),
        ] {
            assert_eq!(
                assertion_line(malformed.as_bytes(), b"", candidate, 0),
                None
            );
        }
    }

    #[test]
    fn roster_and_green_are_not_generic_success() {
        let full = format!("nested::other: test\n{CASE}: test\n{CASE}_suffix: test\n");
        assert_eq!(authenticated_filtered_count(full.as_bytes()), Some(2));
        assert_eq!(
            authenticated_filtered_count(format!("{full}{CASE}: test\n").as_bytes()),
            None
        );
        assert_eq!(authenticated_filtered_count(b"nested::other: test\n"), None);
        assert_eq!(authenticated_filtered_count(b"nested::other: test"), None);
        assert!(exact_roster(format!("{CASE}: test\n").as_bytes()));
        assert!(!exact_roster(b"another: test\n"));
        let green = format!(
            "\nrunning 1 test\ntest {CASE} ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n"
        );
        assert!(pass_frame(green.as_bytes(), 0));
        assert!(!pass_frame(green.as_bytes(), 2));
        assert!(pass_frame(
            green.replace("0 filtered out", "2 filtered out").as_bytes(),
            2
        ));
        assert!(!pass_frame(
            green.replace("1 passed", "0 passed").as_bytes(),
            0
        ));
    }
}
