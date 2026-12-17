use std::fmt::Display;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CapturedTerminal {
    TimedOut,
    Exited(i32),
}

pub(super) fn captured_terminal(timed_out: bool, exit: Option<i32>) -> CapturedTerminal {
    if timed_out {
        CapturedTerminal::TimedOut
    } else {
        CapturedTerminal::Exited(exit.unwrap_or(1))
    }
}

pub(super) fn review_zero_exit_streams<SelectorError: Display, ReportError>(
    stdout: &str,
    stderr: &mut String,
    cleanup_uncertain: bool,
    selector: impl FnOnce(&str) -> Result<(), SelectorError>,
    record_selector_issue: impl FnOnce(&SelectorError) -> Result<(), ReportError>,
    warnings_present: impl FnOnce(&str) -> bool,
) -> Result<i32, ReportError> {
    let mut exit_code = 0;
    if let Err(reason) = selector(stdout) {
        record_selector_issue(&reason)?;
        exit_code = 1;
        stderr.push_str(&format!("\ngate_test_execution_unconfirmed: {reason}\n"));
    }
    if warnings_present(&format!("{stdout}\n{stderr}")) || cleanup_uncertain {
        exit_code = 1;
        stderr.push_str("\nquality gate rejected warning diagnostics or incomplete capture\n");
    }
    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const EXPLANATION: &str = "quality gate rejected warning diagnostics or incomplete capture";
    const SELECTOR_ISSUE: &str = "missing one registered case";
    const SELECTED: &str = "fixture says named case completed";
    type TestReview = (Result<i32, &'static str>, String, Vec<String>);

    #[test]
    fn capture_exit_classification_matches_timeout_before_any_process_code() {
        for (timed_out, code, expected) in [
            (true, Some(0), CapturedTerminal::TimedOut),
            (true, Some(124), CapturedTerminal::TimedOut),
            (true, None, CapturedTerminal::TimedOut),
            (false, Some(0), CapturedTerminal::Exited(0)),
            (false, Some(17), CapturedTerminal::Exited(17)),
            (false, None, CapturedTerminal::Exited(1)),
        ] {
            assert_eq!(captured_terminal(timed_out, code), expected);
        }
    }

    fn legacy_zero(
        stdout: &str,
        stderr: &mut String,
        cleanup_uncertain: bool,
        selector: impl FnOnce(&str) -> Result<(), &'static str>,
        record: impl FnOnce(&&'static str) -> Result<(), &'static str>,
        warning: impl FnOnce(&str) -> bool,
    ) -> Result<i32, &'static str> {
        let mut exit_code = 0;
        if let Err(reason) = selector(stdout) {
            record(&reason)?;
            exit_code = 1;
            stderr.push_str(&format!("\ngate_test_execution_unconfirmed: {reason}\n"));
        }
        let warnings = warning(&format!("{stdout}\n{stderr}"));
        if warnings || cleanup_uncertain {
            exit_code = 1;
            stderr.push_str("\nquality gate rejected warning diagnostics or incomplete capture\n");
        }
        Ok(exit_code)
    }

    fn observed(
        legacy: bool,
        stdout: &str,
        original_stderr: &str,
        cleanup_uncertain: bool,
        report_fails: bool,
    ) -> TestReview {
        let events = RefCell::new(Vec::new());
        let selector = |text: &str| {
            events.borrow_mut().push(format!("selector:{text}"));
            if text.contains(SELECTED) {
                Ok(())
            } else {
                Err(SELECTOR_ISSUE)
            }
        };
        let record = |reason: &&str| {
            events.borrow_mut().push(format!("record:{reason}"));
            if report_fails {
                Err("fixture report error")
            } else {
                Ok(())
            }
        };
        let warning = |combined: &str| {
            events
                .borrow_mut()
                .push(format!("warning_input:{combined}"));
            combined.contains("warning: fixture")
        };
        let mut stderr = original_stderr.to_owned();
        let result = if legacy {
            legacy_zero(
                stdout,
                &mut stderr,
                cleanup_uncertain,
                selector,
                record,
                warning,
            )
        } else {
            review_zero_exit_streams(
                stdout,
                &mut stderr,
                cleanup_uncertain,
                selector,
                record,
                warning,
            )
        };
        (result, stderr, events.into_inner())
    }

    #[test]
    fn selector_warnings_and_uncertain_capture_keep_old_order_and_details() {
        for (stdout, stderr, uncertain, status) in [
            (SELECTED, "", false, 0),
            ("running 0 tests", "", false, 1),
            ("different case passed", "", false, 1),
            (SELECTED, "warning: fixture", false, 1),
            (
                "warning: fixture\nfixture says named case completed",
                "",
                false,
                1,
            ),
            ("", "warning: fixture", false, 1),
            (SELECTED, "", true, 1),
        ] {
            let moved = observed(false, stdout, stderr, uncertain, false);
            assert_eq!(moved, observed(true, stdout, stderr, uncertain, false));
            assert_eq!(moved.0, Ok(status));
        }
        let (_, terminal_stderr, events) = observed(false, "", "warning: fixture", false, false);
        assert!(terminal_stderr.contains(EXPLANATION));
        assert_eq!(events[1], format!("record:{SELECTOR_ISSUE}"));
        assert!(events[2].contains(&format!(
            "\ngate_test_execution_unconfirmed: {SELECTOR_ISSUE}\n"
        )));
        assert!(!events[2].contains(EXPLANATION));
    }

    #[test]
    fn report_failure_stops_before_appending_diagnostic_or_scanning_warnings() {
        let moved = observed(false, "", "warning: fixture", false, true);
        assert_eq!(moved, observed(true, "", "warning: fixture", false, true));
        assert_eq!(moved.0, Err("fixture report error"));
        assert_eq!(moved.1, "warning: fixture");
        assert_eq!(moved.2.len(), 2);
    }
}
