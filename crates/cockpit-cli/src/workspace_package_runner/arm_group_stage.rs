pub(crate) const GROUP: &str = "cockpit-cli/bin/ai-cockpit";
pub(crate) const TARGET: &str = "aarch64-unknown-linux-gnu";
#[cfg(any(target_os = "linux", test))]
pub(crate) const SOURCE: &str = "d9ba2d052878b703d9e98b01b5a163eeeea799b8";
#[cfg(any(target_os = "linux", test))]
pub(crate) const TREE: &str = "4a297adc7de11565daf1601dde1f3912d14d2a64";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaunchMarker {
    Absent,
    OneExpected,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    NoCompleteBoundedFrame,
    OneStockFailedFrame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArmGroupStage {
    compile_error_marker: bool,
    linker_error_marker: bool,
    test_profile_finished_marker: bool,
    running: LaunchMarker,
    frame: Frame,
}

#[cfg(any(target_os = "linux", test))]
impl ArmGroupStage {
    pub(crate) fn line(self) -> String {
        let running = match self.running {
            LaunchMarker::Absent => "absent",
            LaunchMarker::OneExpected => "one_expected",
            LaunchMarker::Ambiguous => "ambiguous",
        };
        let frame = match self.frame {
            Frame::NoCompleteBoundedFrame => "unavailable",
            Frame::OneStockFailedFrame => "one_stock_failed_frame",
        };
        format!(
            "arm_owned_workspace_group_stage group={GROUP} target={TARGET} source={SOURCE} tree={TREE} cargo_exit=101 compile_error_marker={} linker_error_marker={} test_profile_finished_marker={} cargo_running_marker={running} stdout_frame={frame} formal=false",
            self.compile_error_marker, self.linker_error_marker, self.test_profile_finished_marker,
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
        compile_error_marker: false,
        linker_error_marker: false,
        test_profile_finished_marker: false,
        running: LaunchMarker::Absent,
        frame: Frame::NoCompleteBoundedFrame,
    };
    for line in stderr.lines().map(str::trim_start) {
        observation.compile_error_marker |=
            line.starts_with("error: could not compile `cockpit-cli` (bin \"ai-cockpit\" test)");
        observation.linker_error_marker |=
            line.starts_with("error: linking with `") && line.ends_with(" failed: exit status: 1");
        observation.test_profile_finished_marker |= line.starts_with("Finished `test` profile ");
        if line.starts_with("Running ") {
            observation.running =
                if observation.running == LaunchMarker::Absent && exact_running_marker(line) {
                    LaunchMarker::OneExpected
                } else {
                    LaunchMarker::Ambiguous
                };
        }
    }
    if observation.running == LaunchMarker::OneExpected
        && !observation.compile_error_marker
        && !observation.linker_error_marker
        && stdout
            .lines()
            .filter(|line| line.starts_with("running "))
            .count()
            == 1
        && stdout
            .lines()
            .filter(|line| line.starts_with("test result: "))
            .count()
            == 1
        && !stdout
            .lines()
            .any(|line| line.trim_start().starts_with("Running "))
        && stdout
            .lines()
            .rfind(|line| !line.trim().is_empty())
            .is_some_and(|footer| footer.split("; ").nth(4) == Some("0 filtered out"))
        && cockpit_verification::cargo_suite_evidence::single_reported_failed_suite(stdout)
    {
        observation.frame = Frame::OneStockFailedFrame;
    }
    Some(observation)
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
