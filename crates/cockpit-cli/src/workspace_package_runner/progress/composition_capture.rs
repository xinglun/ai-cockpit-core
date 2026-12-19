use super::{CaptureMarkerShape, marker_shape};

fn heading_shape(stdout: &str) -> CaptureMarkerShape {
    marker_shape(stdout.split_inclusive('\n').filter_map(|line| {
        let suffix = line.strip_prefix("running ")?;
        let valid = suffix.strip_suffix('\n').is_some_and(|body| {
            body.split_once(' ').is_some_and(|(count, label)| {
                !count.is_empty()
                    && count.len() <= 5
                    && count.bytes().all(|b| b.is_ascii_digit())
                    && count.parse::<u16>().is_ok_and(|n| {
                        n.to_string() == count && label == if n == 1 { "test" } else { "tests" }
                    })
            })
        });
        Some(if valid {
            CaptureMarkerShape::OneValid
        } else {
            CaptureMarkerShape::OneInvalid
        })
    }))
}

fn runner_shape(stderr: &str) -> CaptureMarkerShape {
    marker_shape(stderr.split_inclusive('\n').filter_map(|line| {
        let alias = line.strip_prefix("serializing process-observer test target: ")?;
        let valid = alias
            .strip_suffix('\n')
            .and_then(|alias| alias.strip_prefix("composition-"))
            .is_some_and(|hash| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
        Some(if valid {
            CaptureMarkerShape::OneValid
        } else {
            CaptureMarkerShape::OneInvalid
        })
    }))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CompositionCaptureBoundary {
    runner: CaptureMarkerShape,
    heading: CaptureMarkerShape,
    cargo_running: CaptureMarkerShape,
    libtest_footer: CaptureMarkerShape,
}

impl CompositionCaptureBoundary {
    pub(in crate::workspace_package_runner) fn valid(self) -> bool {
        use CaptureMarkerShape::*;
        matches!(self.cargo_running, Absent | OneUnverified | Multiple)
            && self.libtest_footer != OneUnverified
            && self.heading != OneUnverified
            && self.runner != OneUnverified
    }
}

pub(in crate::workspace_package_runner) fn matches_terminal(
    group: &str,
    reason: Option<super::super::GroupFailureReason>,
    timed_out: bool,
    exit_code: Option<i32>,
    signal: Option<i32>,
) -> bool {
    group == "cockpit-verification/test/composition"
        && reason == Some(super::super::GroupFailureReason::CommandFailed)
        && !timed_out
        && exit_code == Some(101)
        && signal.is_none()
}

pub(super) fn inspect(stdout: &str, stderr: &str) -> CompositionCaptureBoundary {
    let markers = super::bin_capture_markers(stdout, stderr);
    CompositionCaptureBoundary {
        runner: runner_shape(stderr),
        heading: heading_shape(stdout),
        cargo_running: markers.running,
        libtest_footer: markers.libtest_footer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_and_valid_harness_header_are_distinct() {
        assert_eq!(
            heading_shape("unrelated output\n"),
            CaptureMarkerShape::Absent
        );
        assert_eq!(
            heading_shape("running 53 tests\n"),
            CaptureMarkerShape::OneValid
        );
        assert_eq!(
            heading_shape("running 1 test\n"),
            CaptureMarkerShape::OneValid
        );
    }
    #[test]
    fn malformed_foreign_and_nested_rows_cannot_confirm_one_harness() {
        assert_eq!(
            heading_shape("running 053 tests\n"),
            CaptureMarkerShape::OneInvalid
        );
        assert_eq!(
            heading_shape("running 1 tests\n"),
            CaptureMarkerShape::OneInvalid
        );
        assert_eq!(
            heading_shape("running 1 test"),
            CaptureMarkerShape::OneInvalid
        );
        assert_eq!(
            heading_shape("running 53 tests\nrunning 1 test\n"),
            CaptureMarkerShape::Multiple
        );
        assert_eq!(runner_shape("garbage\n"), CaptureMarkerShape::Absent);
        assert_eq!(
            runner_shape(
                "serializing process-observer test target: composition-0123456789abcdef\n"
            ),
            CaptureMarkerShape::OneValid
        );
        assert_eq!(
            runner_shape("serializing process-observer test target: foreign-0123456789abcdef\n"),
            CaptureMarkerShape::OneInvalid
        );
    }

    #[test]
    fn absence_of_a_footer_does_not_erase_earlier_harness_evidence() {
        use CaptureMarkerShape as Marker;
        let output = inspect("running 53 tests\n", "    Running test-binary\n");
        assert_eq!(output.heading, CaptureMarkerShape::OneValid);
        assert_eq!(output.cargo_running, Marker::OneUnverified);
        assert_eq!(output.libtest_footer, Marker::Absent);
        assert!(output.valid());
    }
}
