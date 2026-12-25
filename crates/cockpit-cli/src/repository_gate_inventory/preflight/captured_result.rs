use super::*;
use cockpit_verification::TaskOutputCaptureRecord;

pub(crate) fn run_shared_cargo_test_check_with_executable(
    id: &str,
    repo: &Path,
    executable: &OsStr,
    args: Vec<OsString>,
    timeout: u64,
) -> Result<(i32, String)> {
    run_check_with_evidence(id, repo, executable, args, timeout, true, true)
}

pub(super) fn finish(
    id: &str,
    directory: &Path,
    capture_record: Option<&TaskOutputCaptureRecord>,
    code: i32,
    contract: Option<Vec<String>>,
    shared_warning_policy: bool,
) -> Result<(i32, String)> {
    let capture_record = capture_record
        .filter(|value| value.complete)
        .context("candidate check output capture is incomplete")?;
    let (stdout, stderr) = task_output_capture_paths(directory, id);
    let captured_tests = if let Some(contract) = contract {
        let content = crate::native_gate_execution::read_capture(
            &stdout,
            &capture_record.stdout,
            capture_record.max_bytes,
        )?;
        if code == 0
            && let Err(reason) = require_captured_cargo_tests(id, &contract, &content)
        {
            return Ok((1, reason.to_string()));
        }
        (code != 0 || shared_warning_policy).then_some(content)
    } else {
        None
    };
    let failed_stdout = captured_tests
        .as_deref()
        .filter(|_| code != 0)
        .and_then(|content| std::str::from_utf8(content).ok())
        .map(crate::no_warnings::strip_ansi_csi);
    let failed_tests = failed_stdout
        .as_deref()
        .map_or_else(Vec::new, failed_libtest_names);
    let bytes = crate::native_gate_execution::read_capture(
        &stderr,
        &capture_record.stderr,
        capture_record.max_bytes,
    )?;
    if code == 0 && shared_warning_policy {
        require_clean(captured_tests.as_deref(), &bytes)?;
    }
    Ok((code, failure_summary(&bytes, &failed_tests)))
}

fn require_clean(stdout: Option<&[u8]>, stderr: &[u8]) -> Result<()> {
    use crate::local_repository_gates::impact_handoff_rule::shared_behavior_capture_allows_success;
    use crate::no_warnings::warning_diagnostics;

    let stdout = stdout
        .map(std::str::from_utf8)
        .transpose()
        .context("shared candidate behavior stdout capture is not UTF-8")?;
    let stderr = std::str::from_utf8(stderr)
        .context("shared candidate behavior stderr capture is not UTF-8")?;
    let stdout_warnings = stdout.map(|text| warning_diagnostics(text).len());
    let stderr_warnings = warning_diagnostics(stderr).len();
    let stdout_clean = stdout_warnings == Some(0);
    let stderr_clean = stderr_warnings == 0;
    ensure!(
        shared_behavior_capture_allows_success!(stdout_warnings, stderr_warnings),
        "quality gate rejected warning diagnostics or incomplete capture (stdout complete={}, stdout clean={stdout_clean}, stderr clean={stderr_clean})",
        stdout.is_some(),
    );
    Ok(())
}
