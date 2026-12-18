use super::*;
use crate::cargo_test_evidence::{CargoFailureDiagnostic, report_failed_cargo};
use cockpit_verification::{TaskOutputCaptureRecord, VerificationExecutionRecord};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CandidateCheckPhase {
    SupervisorUnavailable,
    ExecutionRecordUnbound,
    SupervisorTimedOut,
    CleanupUnconfirmed,
    ChildNotSpawned,
    ChildTerminalUnproved,
    ChildNonzero,
    CaptureFenceRejected,
    SuiteMatchRejected,
    WarningPolicyRejected,
}

impl std::fmt::Display for CandidateCheckPhase {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CandidateCheckFailure {
    gate_id: String,
    phase: CandidateCheckPhase,
    child_exit_code: Option<i32>,
    child_signal: Option<i32>,
    elapsed_ms: Option<u128>,
    timeout_seconds: u64,
    capture_reported_complete: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic: Option<CargoFailureDiagnostic>,
}

impl CandidateCheckFailure {
    pub(super) fn new(
        id: &str,
        phase: CandidateCheckPhase,
        timeout_seconds: u64,
        record: Option<&VerificationExecutionRecord>,
    ) -> Self {
        Self {
            gate_id: id.to_owned(),
            diagnostic: None,
            phase,
            child_exit_code: record.and_then(|record| record.exit_code),
            child_signal: record.and_then(|record| record.termination_signal),
            elapsed_ms: record.map(|record| record.elapsed_ms),
            timeout_seconds,
            capture_reported_complete: record
                .and_then(|record| record.task_output_capture.as_ref())
                .map(|capture| {
                    capture.complete && capture.stdout.complete && capture.stderr.complete
                }),
        }
    }
}

impl std::fmt::Display for CandidateCheckFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "required candidate check {} did not pass: {}",
            self.gate_id, self.phase
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CandidateCheckKind {
    Command,
    SharedBehavior,
    LocalRegression,
}

pub(crate) struct CheckObservation {
    result: (i32, String),
    failure: Option<CandidateCheckFailure>,
}

impl CheckObservation {
    pub(super) fn specialized() -> Self {
        Self {
            result: (0, String::new()),
            failure: None,
        }
    }

    pub(super) fn into_legacy(self) -> (i32, String) {
        self.result
    }

    pub(crate) fn require_pass(self) -> Result<()> {
        let (code, diagnostic) = self.result;
        if code == 0 {
            return Ok(());
        }
        let error = anyhow::anyhow!("{diagnostic}");
        Err(match self.failure {
            Some(failure) => error.context(failure),
            None => error,
        })
    }
}

pub(crate) fn observe_candidate_check(
    id: &str,
    repo: &Path,
    executable: &OsStr,
    args: Vec<OsString>,
    timeout: u64,
    kind: CandidateCheckKind,
) -> Result<CheckObservation> {
    run_check_with_evidence(
        id,
        repo,
        executable,
        args,
        timeout,
        !matches!(kind, CandidateCheckKind::Command),
        matches!(kind, CandidateCheckKind::SharedBehavior),
    )
}

pub(super) fn observe_result(
    id: &str,
    directory: &Path,
    records: &[VerificationExecutionRecord],
    expected_command_digest: &str,
    timeout: u64,
    contract: Option<Vec<String>>,
    shared_warning_policy: bool,
) -> Result<CheckObservation> {
    use CandidateCheckPhase as Phase;
    let [record] = records else {
        return Err(
            anyhow::anyhow!("candidate check {id} did not return one execution record").context(
                CandidateCheckFailure::new(id, Phase::ExecutionRecordUnbound, timeout, None),
            ),
        );
    };
    if record.node_id != id {
        return Err(
            anyhow::anyhow!("candidate check record does not match {id}").context(
                CandidateCheckFailure::new(id, Phase::ExecutionRecordUnbound, timeout, None),
            ),
        );
    }
    let failure = |phase| CandidateCheckFailure::new(id, phase, timeout, Some(record));
    ensure!(
        !record.timed_out,
        anyhow::anyhow!("candidate check {id} timed out after {timeout}s")
            .context(failure(Phase::SupervisorTimedOut))
    );
    ensure!(
        record.cleanup_uncertainty.is_none(),
        anyhow::anyhow!("candidate check {id} process cleanup is uncertain")
            .context(failure(Phase::CleanupUnconfirmed))
    );
    ensure!(
        record.spawned,
        anyhow::anyhow!("could not start candidate check {id}")
            .context(failure(Phase::ChildNotSpawned))
    );
    let (code, summary, diagnostic) = finish(
        id,
        directory,
        record.task_output_capture.as_ref(),
        record.exit_code.unwrap_or(1),
        contract,
        shared_warning_policy,
    )
    .map_err(|error| {
        let phase = error
            .downcast_ref::<Phase>()
            .copied()
            .unwrap_or(Phase::CaptureFenceRejected);
        error.context(failure(phase))
    })?;
    let failure = (code != 0).then(|| {
        let mut failure = failure(match (record.exit_code, record.termination_signal) {
            (Some(0), None) => Phase::SuiteMatchRejected,
            (Some(_), None) | (None, Some(_)) => Phase::ChildNonzero,
            _ => Phase::ChildTerminalUnproved,
        });
        if record.command_digest == expected_command_digest
            && record.exit_code == Some(101)
            && record.termination_signal.is_none()
        {
            failure.diagnostic = diagnostic;
        }
        failure
    });
    Ok(CheckObservation {
        result: (code, summary),
        failure,
    })
}

pub(super) fn finish(
    id: &str,
    directory: &Path,
    capture_record: Option<&TaskOutputCaptureRecord>,
    code: i32,
    contract: Option<Vec<String>>,
    shared_warning_policy: bool,
) -> Result<(i32, String, Option<CargoFailureDiagnostic>)> {
    let capture_record = capture_record
        .filter(|value| value.complete)
        .context("candidate check output capture is incomplete")?;
    let (stdout, stderr) = task_output_capture_paths(directory, id);
    let captured_tests = if let Some(contract) = contract.as_ref() {
        let content = crate::native_gate_execution::read_capture(
            &stdout,
            &capture_record.stdout,
            capture_record.max_bytes,
        )?;
        if code == 0
            && let Err(reason) = require_captured_cargo_tests(id, contract, &content)
        {
            return Ok((1, reason.to_string(), None));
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
        require_clean(captured_tests.as_deref(), &bytes)
            .context(CandidateCheckPhase::WarningPolicyRejected)?;
    }
    let diagnostic = if code == 101 {
        contract
            .as_deref()
            .zip(failed_stdout.as_deref())
            .zip(std::str::from_utf8(&bytes).ok())
            .and_then(|((command, stdout), stderr)| report_failed_cargo(command, stdout, stderr))
    } else {
        None
    };
    Ok((code, failure_summary(&bytes, &failed_tests), diagnostic))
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
    let stdout_clean = stdout.is_some_and(|text| warning_diagnostics(text).is_empty());
    let stderr_clean = warning_diagnostics(stderr).is_empty();
    ensure!(
        shared_behavior_capture_allows_success!(stdout.is_some(), stdout_clean, stderr_clean),
        "quality gate rejected warning diagnostics or incomplete capture (stdout complete={}, stdout clean={stdout_clean}, stderr clean={stderr_clean})",
        stdout.is_some(),
    );
    Ok(())
}
