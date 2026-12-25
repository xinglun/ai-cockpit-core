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
    }
    first
}

pub(super) fn panic_position(stdout: &str, case: &str) -> Option<(u32, u16)> {
    let header = format!("---- {case} stdout ----");
    let prefix = format!("thread '{case}'");
    let mut lines = stdout.lines();
    lines.find(|line| *line == header)?;
    let mut positions = lines
        .take_while(|line| !line.starts_with("---- ") && *line != "failures:")
        .filter_map(|line| {
            let (thread, position) = line.strip_prefix(&prefix)?.split_once(" panicked at ")?;
            if !thread.is_empty()
                && !thread
                    .strip_prefix(" (")
                    .and_then(|pid| pid.strip_suffix(')'))
                    .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            let (position, column) = position.strip_suffix(':')?.rsplit_once(':')?;
            let (path, line) = position.rsplit_once(':')?;
            if !path.ends_with(".rs") {
                return None;
            }
            let line = line.parse::<u32>().ok()?;
            let column = column.parse::<u16>().ok()?;
            valid_panic_position((line, column)).then_some((line, column))
        });
    let first = positions.next()?;
    positions.next().is_none().then_some(first)
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ActivationIoFailure {
    phase: String,
    sequence: u8,
    operation: String,
    errno: u16,
}

impl ActivationIoFailure {
    pub(super) fn valid(&self, case: &str) -> bool {
        let Some(case) = case.strip_prefix("adapter_and_governance_boundaries::") else {
            return false;
        };
        let allowed = match self.phase.as_str() {
            "checkpoint"
                if matches!(
                    case,
                    "native_activation_keeps_post_checkpoint_amendment_reviewable"
                        | "current_contract_review_cannot_hide_a_missing_activation_commit"
                        | "legacy_activation_requires_an_exact_present_baseline_decision_and_fresh_review"
                        | "legacy_activation_mcp_record_requires_a_separate_current_contract_review"
                        | "a_preexisting_c_receipt_cannot_preapprove_present_baseline_recovery"
                        | "recorded_activation_recovery_diagnoses_unavailable_material_before_fresh_review"
                        | "invalid_legacy_recovery_plans_preserve_all_metadata_bytes"
                        | "recovery_request_binds_native_environment_and_raw_review_bytes"
                        | "stale_or_substituted_recovery_decisions_never_publish_or_finish_metadata"
                ) =>
            {
                &[
                    "attach",
                    "new",
                    "amend",
                    "start",
                    "controls",
                    "preflight",
                    "checkpoint",
                    "amend",
                    "status",
                    "amendments",
                ][..]
            }
            "missing_commit"
                if case == "current_contract_review_cannot_hide_a_missing_activation_commit" =>
            {
                &["preflight", "controls", "status", "preflight"][..]
            }
            _ => return false,
        };
        self.sequence
            .checked_sub(1)
            .and_then(|index| allowed.get(usize::from(index)))
            == Some(&self.operation.as_str())
            && self.errno <= 4095
    }
}

pub(super) fn activation_io_failure(stdout: &str, case: &str) -> Option<ActivationIoFailure> {
    let header = format!("---- {case} stdout ----");
    let mut lines = stdout.lines();
    lines.find(|line| *line == header)?;
    let mut records = lines
        .take_while(|line| !line.starts_with("---- ") && *line != "failures:")
        .filter_map(|line| line.strip_prefix("COCKPIT_ACTIVATION_IO:"));
    let mut fields = records.next()?.split(':');
    let phase = fields.next()?.to_owned();
    let sequence = fields.next()?.parse().ok()?;
    let operation = fields.next()?.to_owned();
    let errno = fields.next()?.parse().ok()?;
    let failure = ActivationIoFailure {
        phase,
        sequence,
        operation,
        errno,
    };
    (fields.next().is_none() && records.next().is_none() && failure.valid(case)).then_some(failure)
}

pub(super) fn valid_panic_position((line, column): (u32, u16)) -> bool {
    (1..=100_000).contains(&line) && (1..=1000).contains(&column)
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
            | "workspace_pass_probe"
            | "workspace_dirty_probe"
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
    fn reports_only_numeric_panic_position_from_the_exact_failed_case() {
        let case = "module::fixture";
        let row = "thread 'module::fixture' (321) panicked at /private/generated/main.rs:74:9:";
        let capture = format!("---- {case} stdout ----\n{row}\nfailures:\n");
        assert_eq!(super::panic_position(&capture, case), Some((74, 9)));
        assert_eq!(super::panic_position(&capture, "other"), None);
        assert_eq!(
            super::panic_position(&capture.replace(":74:9:", ":0:9:"), case),
            None
        );
        assert_eq!(
            super::panic_position(&capture.replace(" (321)", ""), case),
            Some((74, 9))
        );
        assert_eq!(
            super::panic_position(&capture.replace(row, &format!("{row}\n{row}")), case),
            None
        );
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
        for stage in ["workspace_pass_probe", "workspace_dirty_probe"] {
            assert_eq!(
                super::fork_join_stage(&sample.replace("timeout_workspace_probe", stage), case),
                Some((stage, 123))
            );
        }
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
