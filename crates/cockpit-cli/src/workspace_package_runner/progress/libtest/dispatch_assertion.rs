use serde::{Deserialize, Serialize};

pub(crate) const CASE: &str =
    "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic";
pub(crate) const GROUP: &str = "cockpit-cli/test/verification_dispatch_contract";
const SOURCE: &str = include_str!("../../../../tests/verification_dispatch_contract.rs");

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DispatchFixturePhase {
    FixtureSetup,
    FixtureGit,
    DispatcherInvocation,
    PositiveDispatch,
    PositiveReceipt,
    ForeignIdentityRefusal,
    UnwitnessedBranchRefusal,
    WrongGateRefusal,
    RegistrationDriftRefusal,
    ZeroSelectionReceipt,
    OversizeRefusal,
}

fn phase_at(line: usize) -> Option<DispatchFixturePhase> {
    use DispatchFixturePhase::*;
    const ANCHORS: &[(&str, DispatchFixturePhase)] = &[
        (
            "fn real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic() {",
            FixtureSetup,
        ),
        (
            "    let invoke_case = |case_dir: &str, candidate_sha: &str, requested_id: &str, exact: &str| {",
            DispatcherInvocation,
        ),
        (
            "    let (good, good_dir, marker) = invoke(\"good\", &first_candidate, \"registered_selector\");",
            PositiveDispatch,
        ),
        (
            "    let diagnostic = good_dir.join(\"verification-ci-diagnostic.json\");",
            PositiveReceipt,
        ),
        (
            "    let (wrong, wrong_dir, marker) = invoke(\"foreign-sha\", &\"a\".repeat(40), \"registered_selector\");",
            ForeignIdentityRefusal,
        ),
        (
            "    git(&candidate, &[\"update-ref\", \"-d\", branch]);",
            UnwitnessedBranchRefusal,
        ),
        (
            "    let (wrong_id, wrong_id_dir, marker) = invoke_case(",
            WrongGateRefusal,
        ),
        ("    for (name, linked_id) in [", RegistrationDriftRefusal),
        ("    let zero_head = commit(", ZeroSelectionReceipt),
        (
            "    let oversize = commit(&candidate, \"manifest beyond dedicated capture cap\");",
            OversizeRefusal,
        ),
    ];
    let mut prior = 0;
    let mut phase = None;
    for (anchor, kind) in ANCHORS {
        let marker = exact_source_line(anchor)?;
        if prior >= marker {
            return None;
        }
        if line >= marker {
            phase = Some(*kind);
        }
        prior = marker;
    }
    let start = exact_source_line(ANCHORS[0].0)?;
    let end = SOURCE.lines().skip(start).position(|row| row == "}")? + start + 1;
    if line >= start && line <= end {
        return phase;
    }
    let helper = exact_source_line("fn git(root: &Path, args: &[&str]) -> String {")?;
    let helper_end = SOURCE.lines().skip(helper).position(|row| row == "}")? + helper + 1;
    (line >= helper && line <= helper_end).then_some(FixtureGit)
}

fn exact_source_line(text: &str) -> Option<usize> {
    let mut indexes = SOURCE
        .lines()
        .enumerate()
        .filter_map(|(i, row)| (row == text).then_some(i + 1));
    let index = indexes.next()?;
    indexes.next().is_none().then_some(index)
}

fn panic_site(row: &str) -> Option<DispatchFixturePhase> {
    let row = row.strip_prefix("thread '")?;
    let (name, tail) = row.split_once("' ")?;
    if name != CASE {
        return None;
    }
    let tail = match tail.strip_prefix('(') {
        Some(tail) => {
            let (thread, loc) = tail.split_once(") ")?;
            super::decimal_count(thread)?;
            loc
        }
        None => tail,
    };
    let location = tail.strip_prefix("panicked at ")?.strip_suffix(':')?;
    let location = location
        .strip_prefix("crates/cockpit-cli/tests/verification_dispatch_contract.rs:")
        .or_else(|| location.strip_prefix("tests/verification_dispatch_contract.rs:"))?;
    let (line, column) = location.split_once(':')?;
    let column = super::decimal_count(column)?;
    if !(1..=1024).contains(&column) {
        return None;
    }
    phase_at(super::decimal_count(line)?)
}

pub(in crate::workspace_package_runner::progress) fn completed_dispatch_assertion(
    stdout: &str,
) -> Option<DispatchFixturePhase> {
    let mut rows = stdout.trim_matches('\n').lines();
    let (declared, label) = rows.next()?.strip_prefix("running ")?.split_once(' ')?;
    let declared = super::decimal_count(declared)?;
    if !(1..=16).contains(&declared) || label != if declared == 1 { "test" } else { "tests" } {
        return None;
    }
    let mut passed = 0;
    let mut ignored = 0;
    let mut failed = false;
    let mut names = std::collections::BTreeSet::new();
    for _ in 0..declared {
        let (case, verdict) = rows.next()?.strip_prefix("test ")?.split_once(" ... ")?;
        if !super::valid_case_name(case) || !names.insert(case) {
            return None;
        }
        match (case == CASE, verdict) {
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
        || rows.next()? != format!("---- {CASE} stdout ----")
    {
        return None;
    }
    let mut observed = None;
    let panic_thread = format!("thread '{CASE}' ");
    loop {
        let row = rows.next()?;
        if row == "failures:" {
            break;
        }
        if row.starts_with("---- ")
            || row.starts_with("running ")
            || row.starts_with("test result: ")
        {
            return None;
        }
        if row.starts_with(&panic_thread) {
            if observed.is_some() {
                return None;
            }
            observed = Some(panic_site(row)?);
        }
    }
    if rows.next()? != format!("    {CASE}") || !rows.next()?.is_empty() {
        return None;
    }
    let duration = super::parse_failure_footer(rows.next()?, passed, ignored)?;
    if rows.any(|row| !row.is_empty()) || !super::valid_reported_duration(duration) {
        return None;
    }
    observed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(line: usize) -> String {
        format!(
            "running 1 test\ntest {CASE} ... FAILED\n\nfailures:\n\n---- {CASE} stdout ----\n\nthread '{CASE}' (1533) panicked at crates/cockpit-cli/tests/verification_dispatch_contract.rs:{line}:5:\nopaque body\n\nfailures:\n    {CASE}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n"
        )
    }

    #[test]
    fn completed_fixture_requires_unique_owned_source_panic_and_named_failure() {
        for (needle, kind) in [
            (
                "fn real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic() {",
                DispatchFixturePhase::FixtureSetup,
            ),
            (
                "    let diagnostic = good_dir.join(\"verification-ci-diagnostic.json\");",
                DispatchFixturePhase::PositiveReceipt,
            ),
            (
                "    let zero_head = commit(",
                DispatchFixturePhase::ZeroSelectionReceipt,
            ),
            (
                "    let oversize = commit(&candidate, \"manifest beyond dedicated capture cap\");",
                DispatchFixturePhase::OversizeRefusal,
            ),
        ] {
            let line = exact_source_line(needle).expect("closed source location");
            let valid = frame(line);
            assert_eq!(completed_dispatch_assertion(&valid), Some(kind));
            for invalid in [
                valid.replace("crates/cockpit-cli/tests/verification_dispatch_contract.rs", "tests/diagnostic.rs"),
                valid.replace("opaque body", &format!("running 1 test\ntest {CASE} ... FAILED")),
                valid.replace("opaque body", &format!("thread '{CASE}' (5) panicked at tests/verification_dispatch_contract.rs:{line}:5:")),
                valid.replace("running 1 test", "running 2 tests").replace("\n\nfailures:", &format!("\ntest {CASE} ... FAILED\n\nfailures:")),
                valid.replace("    real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic\n", "    a_different_case\n"),
            ] {
                assert_eq!(completed_dispatch_assertion(&invalid), None);
            }
        }
    }
}
