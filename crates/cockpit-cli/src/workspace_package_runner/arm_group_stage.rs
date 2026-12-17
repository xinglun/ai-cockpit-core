pub(crate) const GROUP: &str = "cockpit-cli/bin/ai-cockpit";
pub(crate) const TARGET: &str = "aarch64-unknown-linux-gnu";
#[cfg(any(target_os = "linux", test))]
pub(crate) const SOURCE: &str = "d9ba2d052878b703d9e98b01b5a163eeeea799b8";
#[cfg(any(target_os = "linux", test))]
pub(crate) const TREE: &str = "4a297adc7de11565daf1601dde1f3912d14d2a64";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Count {
    #[default]
    Zero,
    One,
    Multiple,
}

impl Count {
    fn record(&mut self) {
        *self = match self {
            Self::Zero => Self::One,
            Self::One | Self::Multiple => Self::Multiple,
        };
    }

    #[cfg(any(target_os = "linux", test))]
    fn wire(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Multiple => "multiple",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StdoutShape {
    header_markers: Count,
    footer_markers: Count,
    consistent_failed_shape: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ArmGroupStage {
    compile_error_marker: bool,
    linker_error_marker: bool,
    test_profile_finished_marker: bool,
    expected_running: Count,
    other_running: Count,
    stdout: Option<StdoutShape>,
}

#[cfg(any(target_os = "linux", test))]
impl ArmGroupStage {
    pub(crate) fn line(self) -> String {
        let (headers, footers, stdout_frame) = match self.stdout {
            None => ("unscanned", "unscanned", "unscanned"),
            Some(shape) => (
                shape.header_markers.wire(),
                shape.footer_markers.wire(),
                if shape.consistent_failed_shape {
                    "consistent_failed_stdout_shape"
                } else {
                    "not_established"
                },
            ),
        };
        format!(
            "arm_owned_workspace_group_stage_v2 group={GROUP} target={TARGET} source={SOURCE} tree={TREE} cargo_exit=101 compile_error_marker={} linker_error_marker={} test_profile_finished_marker={} running_expected_markers={} running_other_markers={} stdout_header_markers={headers} stdout_footer_markers={footers} stdout_frame={stdout_frame} formal=false",
            self.compile_error_marker,
            self.linker_error_marker,
            self.test_profile_finished_marker,
            self.expected_running.wire(),
            self.other_running.wire(),
        )
    }
}

pub(super) fn eligible(
    native: &str,
    group: &str,
    package: &str,
    kind: &str,
    name: &str,
    args: &[String],
    threads: usize,
    clean_waited_command_101: bool,
) -> bool {
    native == TARGET
        && group == GROUP
        && package == "cockpit-cli"
        && kind == "bin"
        && name == "ai-cockpit"
        && args == ["--bin", "ai-cockpit"]
        && threads == 1
        && clean_waited_command_101
}

pub(super) fn observe(stdout: &str, stderr: &str) -> Option<ArmGroupStage> {
    const MAX: usize = 4 * 1024 * 1024;
    if stdout.len().checked_add(stderr.len())? > MAX
        || (!stdout.is_empty() && !stdout.ends_with('\n'))
        || (!stderr.is_empty() && !stderr.ends_with('\n'))
        || [stdout, stderr]
            .iter()
            .any(|stream| stream.contains(['\r', '\0', '\u{1b}']))
        || stderr.lines().any(|line| line.len() > 4096)
    {
        return None;
    }
    let mut observation = ArmGroupStage {
        stdout: observe_stdout_shape(stdout),
        ..ArmGroupStage::default()
    };
    for line in stderr.lines().map(str::trim_start) {
        observation.compile_error_marker |=
            line.starts_with("error: could not compile `cockpit-cli` (bin \"ai-cockpit\" test)");
        observation.linker_error_marker |=
            line.starts_with("error: linking with `") && line.ends_with(" failed: exit status: 1");
        observation.test_profile_finished_marker |= line.starts_with("Finished `test` profile ");
        if line.starts_with("Running ") {
            if exact_running_marker(line) {
                observation.expected_running.record();
            } else {
                observation.other_running.record();
            }
        }
    }
    Some(observation)
}

fn observe_stdout_shape(stdout: &str) -> Option<StdoutShape> {
    const MAX_BYTES: usize = 64 * 1024;
    const MAX_LINES: usize = 1024;
    const MAX_LINE_BYTES: usize = 2048;
    if stdout.len() > MAX_BYTES {
        return None;
    }
    let mut shape = StdoutShape::default();
    let mut foreign_running = false;
    let mut tail = None;
    for (index, line) in stdout.lines().enumerate() {
        if index >= MAX_LINES || line.len() > MAX_LINE_BYTES {
            return None;
        }
        if line.starts_with("running ") {
            shape.header_markers.record();
        }
        if line.starts_with("test result: ") {
            shape.footer_markers.record();
        }
        foreign_running |= line.trim_start().starts_with("Running ");
        if !line.trim().is_empty() {
            tail = Some(line);
        }
    }
    shape.consistent_failed_shape = shape.header_markers == Count::One
        && shape.footer_markers == Count::One
        && !foreign_running
        && tail.is_some_and(|footer| footer.split("; ").nth(4) == Some("0 filtered out"))
        && cockpit_verification::cargo_suite_evidence::single_reported_failed_suite(stdout);
    Some(shape)
}

fn exact_running_marker(line: &str) -> bool {
    let Some(path) = line
        .strip_prefix("Running unittests src/main.rs (")
        .and_then(|item| item.strip_suffix(')'))
    else {
        return false;
    };
    let Some((_, relative)) = path.rsplit_once("/aarch64-unknown-linux-gnu/debug/") else {
        return false;
    };
    let segments = relative.split('/').collect::<Vec<_>>();
    let hash = |part: &str| {
        part.len() == 16
            && part
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    };
    match segments.as_slice() {
        ["build", "cockpit-cli", id, "out", name] => {
            hash(id) && *name == format!("ai_cockpit-{id}")
        }
        ["deps", name] => name.strip_prefix("ai_cockpit-").is_some_and(hash),
        _ => false,
    }
}

#[cfg(test)]
#[path = "arm_group_stage_tests.rs"]
mod tests;
