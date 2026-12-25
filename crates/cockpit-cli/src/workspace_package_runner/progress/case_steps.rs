use serde::{Deserialize, Serialize};

const CROSS_WI: &str =
    "cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime";
const COMMITTED_SCOPE: &str = "committed_scope_is_enforced_by_preflight_verification_and_pr_gate";
const HISTORY_PARITY: &str = "historical_and_route_parity::historical_applicability_shared_malformed_config_and_partial_corrupt_history_fail_in_both_local_runners";
const PRECHECK: &str = "source_precheck_runs_workflow_convergence_without_python";

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct CaseStepObservation {
    case: String,
    pending: Option<String>,
    last_completed: Option<(String, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inner_cargo_failure: Option<InnerCargoFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    committed_scope_status: Option<CommittedScopeStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InnerCargoFailure {
    termination: CargoTermination,
    value: u8,
    stage: CargoStage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CargoTermination {
    Exit,
    Signal,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CargoStage {
    Compile,
    Resolve,
    Run,
    Unknown,
}

impl InnerCargoFailure {
    fn valid(&self) -> bool {
        self.value != 0
            && (self.termination == CargoTermination::Exit || self.value <= 127)
            && self.detail.as_deref().is_none_or(|detail| {
                if detail.starts_with("example-") {
                    return self.stage == CargoStage::Run
                        && cockpit_cli::cross_wi_acceptance::valid_example_diagnostic(detail);
                }
                if let Some(code) = detail.strip_prefix("os-") {
                    return !code.starts_with('0')
                        && code.bytes().all(|b| b.is_ascii_digit())
                        && code
                            .parse::<u16>()
                            .is_ok_and(|code| (1..=4095).contains(&code));
                }
                detail
                    .strip_prefix("rustc-")
                    .is_some_and(|code| code.len() == 4 && code.bytes().all(|b| b.is_ascii_digit()))
            })
    }
}

fn inner_cargo_failure(stderr: &str) -> Option<InnerCargoFailure> {
    let mut records = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("COCKPIT_CROSS_WI_CARGO_FAILURE:"));
    let mut fields = records.next()?.split(':');
    let termination = match fields.next()? {
        "exit" => CargoTermination::Exit,
        "signal" => CargoTermination::Signal,
        _ => return None,
    };
    let value = fields.next()?.parse().ok()?;
    let stage = match fields.next()? {
        "compile" => CargoStage::Compile,
        "resolve" => CargoStage::Resolve,
        "run" => CargoStage::Run,
        "unknown" => CargoStage::Unknown,
        _ => return None,
    };
    let failure = InnerCargoFailure {
        termination,
        value,
        stage,
        detail: fields.next().map(str::to_owned),
    };
    (fields.next().is_none() && records.next().is_none() && failure.valid()).then_some(failure)
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CommittedScopeStatus {
    branch: String,
    operation: String,
    termination: String,
    value: u8,
    outcome: String,
}

impl CommittedScopeStatus {
    fn valid(&self) -> bool {
        let expected_success = match self.branch.as_str() {
            "cli_owned" | "mcp_owned" => true,
            "cli_foreign" | "mcp_foreign" => false,
            _ => return false,
        };
        let mismatch = match self.termination.as_str() {
            "exit" => (self.value == 0) != expected_success,
            "signal" => (1..=127).contains(&self.value) && expected_success,
            "unknown" => self.value == 0 && expected_success,
            _ => false,
        };
        mismatch
            && matches!(self.operation.as_str(), "verify_plan" | "verify_fresh")
            && matches!(
                self.outcome.as_str(),
                "preconditions"
                    | "execution"
                    | "cleanup_unknown"
                    | "planned"
                    | "not_passed"
                    | "passed"
                    | "unclassified"
            )
    }
}

fn committed_scope_status(stderr: &str, stack: &[&str]) -> Option<CommittedScopeStatus> {
    let [branch, operation, "verify_status"] = stack else {
        return None;
    };
    let mut records = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("COCKPIT_COMMITTED_SCOPE_STATUS:"));
    let mut fields = records.next()?.split(':');
    if fields.next()? != *branch || fields.next()? != *operation {
        return None;
    }
    let status = CommittedScopeStatus {
        branch: (*branch).to_owned(),
        operation: (*operation).to_owned(),
        termination: fields.next()?.to_owned(),
        value: fields.next()?.parse().ok()?,
        outcome: fields.next()?.to_owned(),
    };
    (fields.next().is_none() && records.next().is_none() && status.valid()).then_some(status)
}

fn valid_phase(case: &str, phase: &str) -> bool {
    match case {
        "cross_wi" => matches!(
            phase,
            "registration"
                | "checkout"
                | "pin_cli"
                | "hash_cli"
                | "bind_invocation"
                | "cargo_probe"
                | "cargo_status"
                | "decode_receipt"
                | "verify_receipt"
        ),
        "committed_scope" => matches!(
            phase,
            "cli_owned"
                | "mcp_owned"
                | "cli_foreign"
                | "mcp_foreign"
                | "fixture"
                | "preflight"
                | "verify_plan"
                | "verify_fresh"
                | "invoke_verify"
                | "decode"
                | "verify_status"
                | "pr_gate"
        ),
        "history_parity" => phase.split_once('/').is_some_and(|(scenario, field)| {
            matches!(
                scenario,
                "malformed-config" | "partial-archive" | "symlink-parent"
            ) && matches!(
                field,
                "gateCount"
                    | "id"
                    | "state"
                    | "exitCode"
                    | "timedOut"
                    | "failureCode"
                    | "blockedBy"
                    | "notApplicableReason"
                    | "diagnosticDigest"
                    | "diagnosticTruncated"
            )
        }),
        "source_precheck" => matches!(
            phase,
            "isolate_path"
                | "precheck_child"
                | "precheck_status"
                | "contract"
                | "precheck-order"
                | "warning-and-artifact-policy"
                | "ci-scheduling-and-planning"
                | "windows-aggregate-route"
                | "development-check"
                | "windows-aggregate-results"
                | "validation-fanout"
                | "mac-suite-configuration"
                | "parallel-guidance"
                | "revision-diagnostics"
                | "ordinary-no-history-route"
                | "quality-source-declarations"
                | "workflow_static_check"
                | "workflow_static_policy"
                | "workflow_dynamic_convergence"
                | "gate_plan"
                | "quality_route_checks"
                | "current_repository_route_binds_inventory_and_rejects_retired_tiers"
                | "gate_plan::tests::dependency_closure_escalates_a_route_before_execution"
                | "gate_plan::tests::historical_routes_preserve_risk_precedence_profiles_and_stage_floors"
        ),
        _ => false,
    }
}

impl CaseStepObservation {
    fn in_inner_cargo_status(&self) -> bool {
        self.case == "cross_wi"
            && self.pending.as_deref() == Some("cargo_status")
            && self
                .last_completed
                .as_ref()
                .is_some_and(|(phase, _)| phase == "cargo_probe")
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn valid(&self, failed_case: Option<&str>) -> bool {
        (self.case == "cross_wi" && failed_case == Some(CROSS_WI)
            || self.case == "source_precheck" && failed_case.is_none_or(|name| name == PRECHECK)
            || self.case == "committed_scope" && failed_case == Some(COMMITTED_SCOPE)
            || self.case == "history_parity" && failed_case == Some(HISTORY_PARITY))
            && (self.pending.is_some() || self.last_completed.is_some())
            && self
                .pending
                .as_deref()
                .is_none_or(|phase| valid_phase(&self.case, phase))
            && self
                .last_completed
                .as_ref()
                .is_none_or(|(phase, duration)| {
                    u64::from(*duration) <= super::DIAGNOSTIC_TIMING_LIMIT_MS
                        && valid_phase(&self.case, phase)
                })
            && self
                .inner_cargo_failure
                .as_ref()
                .is_none_or(|failure| self.in_inner_cargo_status() && failure.valid())
            && self.committed_scope_status.as_ref().is_none_or(|status| {
                self.case == "committed_scope"
                    && self.pending.as_deref() == Some("verify_status")
                    && status.valid()
            })
    }
}

pub(super) fn observe(
    stdout: &str,
    stderr: &str,
    failed_case: Option<&str>,
) -> Option<CaseStepObservation> {
    let case = match failed_case {
        Some(CROSS_WI) => "cross_wi",
        Some(COMMITTED_SCOPE) => "committed_scope",
        Some(PRECHECK) => "source_precheck",
        Some(HISTORY_PARITY) => "history_parity",
        None if super::libtest::pending_case(stdout) == Some(PRECHECK) => "source_precheck",
        _ => return None,
    };
    let mut stack = Vec::new();
    let mut last = None;
    for (index, row) in stderr
        .lines()
        .filter_map(|line| line.strip_prefix("COCKPIT_CASE_STEP:"))
        .enumerate()
    {
        if index >= 128 {
            return None;
        }
        let (record_case, row) = row.split_once(':')?;
        let (row, duration) = row.rsplit_once(':')?;
        let (phase, edge) = row.rsplit_once(':')?;
        if record_case != case
            || !valid_phase(case, phase)
            || duration.is_empty()
            || duration.len() > 6
            || !duration.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let duration = duration
            .parse::<u32>()
            .ok()
            .filter(|duration| u64::from(*duration) <= super::DIAGNOSTIC_TIMING_LIMIT_MS)?;
        match edge {
            "in" if duration == 0 && stack.len() < 4 && !stack.contains(&phase) => {
                stack.push(phase)
            }
            "out" if stack.pop() == Some(phase) => last = Some((phase.to_owned(), duration)),
            _ => return None,
        }
    }
    let pending = stack.last().map(|phase| (*phase).to_owned());
    let mut observation = CaseStepObservation {
        case: case.to_owned(),
        pending,
        last_completed: last,
        inner_cargo_failure: None,
        committed_scope_status: if case == "committed_scope" {
            committed_scope_status(stderr, &stack)
        } else {
            None
        },
    };
    if observation.in_inner_cargo_status() {
        observation.inner_cargo_failure = inner_cargo_failure(stderr);
    }
    (observation.pending.is_some() || observation.last_completed.is_some()).then_some(observation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_parity_exports_only_bound_fixture_and_projected_field() {
        let marker = "COCKPIT_CASE_STEP:history_parity:partial-archive/diagnosticDigest:in:0";
        let observation = observe("", marker, Some(HISTORY_PARITY)).unwrap();
        assert!(observation.valid(Some(HISTORY_PARITY)));
        assert_eq!(
            observation.pending.as_deref(),
            Some("partial-archive/diagnosticDigest")
        );
        assert!(observe("", marker, Some(CROSS_WI)).is_none());
        assert!(
            observe(
                "",
                &marker.replace("diagnosticDigest", "raw-description"),
                Some(HISTORY_PARITY)
            )
            .is_none()
        );
        assert!(
            observe(
                "",
                &marker.replace("partial-archive", "user-input"),
                Some(HISTORY_PARITY)
            )
            .is_none()
        );
    }

    #[test]
    fn cross_wi_child_failure_keeps_only_bounded_status_and_stage() {
        let stderr = "COCKPIT_CASE_STEP:cross_wi:cargo_probe:in:0\nCOCKPIT_CASE_STEP:cross_wi:cargo_probe:out:161220\nCOCKPIT_CASE_STEP:cross_wi:cargo_status:in:0\nCOCKPIT_CROSS_WI_CARGO_FAILURE:exit:101:run\nprivate stderr";
        let diagnostic = |stderr: &str| {
            serde_json::to_value(observe("", stderr, Some(CROSS_WI)).unwrap()).unwrap()
        };
        let actual = diagnostic(stderr);
        assert_eq!(
            actual["innerCargoFailure"],
            serde_json::json!({"termination":"exit","value":101,"stage":"run"})
        );
        assert!(!actual.to_string().contains("private stderr"));
        let errno = diagnostic(&stderr.replace("exit:101:run", "exit:101:run:os-11"));
        assert_eq!(errno["innerCargoFailure"]["detail"], "os-11");
        let compile = diagnostic(&stderr.replace("exit:101:run", "exit:101:compile:rustc-0308"));
        assert_eq!(compile["innerCargoFailure"]["detail"], "rustc-0308");
        let precise = diagnostic(&stderr.replace(
            "exit:101:run",
            "exit:101:run:example-reuse/first-composition-command+command_timed_out",
        ));
        assert_eq!(
            precise["innerCargoFailure"]["detail"],
            "example-reuse/first-composition-command+command_timed_out"
        );
        for bad in [
            "exit:101:run:example-reuse/first-composition-command+private-text",
            "exit:101:run:example-reuse/recovery-mcp+command_timed_out",
            "exit:101:run:os-4096",
            "exit:101:run:rustc-secret",
            "exit:101:run:os-0",
            "exit:101:run:os-0011",
            "exit:101:run:os-11:extra",
        ] {
            assert!(
                diagnostic(&stderr.replace("exit:101:run", bad))["innerCargoFailure"].is_null()
            );
        }
        for bad in ["exit:0:run", "signal:128:run", "exit:101:private stderr"] {
            assert!(
                diagnostic(&stderr.replace("exit:101:run", bad))["innerCargoFailure"].is_null()
            );
        }
        assert!(
            diagnostic(&stderr.replace(
                "private stderr",
                "COCKPIT_CROSS_WI_CARGO_FAILURE:signal:9:run"
            ))["innerCargoFailure"]
                .is_null()
        );
        assert!(
            diagnostic(&stderr.replace("cargo_status:in:0", "verify_receipt:in:0"))["innerCargoFailure"].is_null()
        );
    }

    #[test]
    fn committed_scope_trace_rejects_an_unbound_or_unbounded_result() {
        const RECORD: &str =
            "COCKPIT_COMMITTED_SCOPE_STATUS:mcp_owned:verify_fresh:exit:1:preconditions";
        let prefix = "COCKPIT_CASE_STEP:committed_scope:mcp_owned:in:0\nCOCKPIT_CASE_STEP:committed_scope:verify_fresh:in:0\nCOCKPIT_CASE_STEP:committed_scope:decode:in:0\nCOCKPIT_CASE_STEP:committed_scope:decode:out:2\nCOCKPIT_CASE_STEP:committed_scope:verify_status:in:0";
        let trace = |record: &str| {
            observe("", &format!("{prefix}\n{record}"), Some(COMMITTED_SCOPE)).unwrap()
        };
        let matched = trace(RECORD);
        assert!(matched.valid(Some(COMMITTED_SCOPE)));
        assert_eq!(matched.committed_scope_status.unwrap().value, 1);
        for invalid in [
            RECORD.replace("mcp_owned", "cli_owned"),
            RECORD.replace("verify_fresh", "verify_plan"),
            RECORD.replace("exit:1", "exit:0"),
            RECORD.replace("preconditions", "private raw detail"),
            format!("{RECORD}\n{RECORD}"),
        ] {
            assert!(trace(&invalid).committed_scope_status.is_none());
        }
    }

    #[test]
    fn interrupted_trace_reports_open_nested_step_without_exposing_other_stderr() {
        let stdout = format!("running 1 test\ntest {PRECHECK} ... ");
        let stderr = "COCKPIT_CASE_STEP:source_precheck:precheck_child:in:0\nCOCKPIT_CASE_STEP:source_precheck:contract:in:0\nCOCKPIT_CASE_STEP:source_precheck:contract:out:4\nCOCKPIT_CASE_STEP:source_precheck:workflow_dynamic_convergence:in:0\nprivate stderr";
        let parsed = observe(&stdout, stderr, None).unwrap();
        assert!(parsed.valid(None));
        assert_eq!(
            parsed.pending.as_deref(),
            Some("workflow_dynamic_convergence")
        );
        assert_eq!(parsed.last_completed, Some(("contract".into(), 4)));
        let boundary = stderr.replace("contract:out:4", "contract:out:900000");
        let mut at_limit = observe(&stdout, &boundary, None).unwrap();
        assert_eq!(at_limit.last_completed, Some(("contract".into(), 900_000)));
        assert!(at_limit.valid(None));
        at_limit.last_completed = Some(("contract".into(), 900_001));
        assert!(!at_limit.valid(None));
        for invalid in [
            stderr.replace("workflow_dynamic_convergence", "private stderr"),
            stderr.replace("contract:out:4", "gate_plan:out:4"),
            stderr.replace("contract:out:4", "contract:out:900001"),
        ] {
            assert!(observe(&stdout, &invalid, None).is_none());
        }
        assert!(observe("running 1 test\ntest other ... ", stderr, None).is_none());
    }
}
