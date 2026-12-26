use super::assessment::{BatchAssessment, BatchReport};
use super::registration::PlannedGate;
use crate::gate_root_diagnostic::GateRootDiagnostic;
use anyhow::{Result, anyhow};
use cockpit_verification::gate_plan::{
    GateDefinition, REPOSITORY_PRECHECKS_REGRESSION_ID, WORKFLOW_CONVERGENCE_ID,
};

const PRECHECK_BARRIER: &str = "ci_repository_prechecks";
pub(super) type GateResult = (bool, Vec<String>, bool, Option<Box<GateRootDiagnostic>>);

fn overlap_indices(gates: &[PlannedGate]) -> Vec<usize> {
    let Some(first) = gates.first() else {
        return Vec::new();
    };
    if first.gate.id != PRECHECK_BARRIER
        || first.deferral.is_some()
        || !first.gate.depends_on.is_empty()
    {
        return Vec::new();
    }
    let eligible = |id: &str| {
        gates.iter().position(|planned| {
            planned.gate.id == id
                && planned.deferral.is_none()
                && planned.gate.depends_on == [PRECHECK_BARRIER]
        })
    };
    let Some(regression) = eligible(REPOSITORY_PRECHECKS_REGRESSION_ID) else {
        return Vec::new();
    };
    let convergence = eligible(WORKFLOW_CONVERGENCE_ID);
    if convergence.is_some_and(|index| index <= regression) {
        return Vec::new();
    }
    let mut indices = vec![regression];
    if let Some(index) = convergence {
        indices.push(index);
    }
    let end = indices.last().copied().unwrap_or(regression);
    let has_sibling = gates[1..regression]
        .iter()
        .any(|planned| planned.deferral.is_none());
    let has_conflict = gates
        .iter()
        .enumerate()
        .take(end)
        .skip(1)
        .any(|(index, planned)| {
            planned.deferral.is_none()
                && !indices.contains(&index)
                && (planned.gate.id == WORKFLOW_CONVERGENCE_ID
                    || indices.iter().any(|&target| {
                        index < target && planned.gate.depends_on.contains(&gates[target].gate.id)
                    }))
        });
    if !has_sibling || has_conflict {
        return Vec::new();
    }
    indices
}

pub(super) fn execute(
    gates: &[PlannedGate],
    overlap_enabled: bool,
    run: impl Fn(&GateDefinition) -> Result<GateResult> + Sync,
) -> Result<BatchReport> {
    let mut assessment = BatchAssessment::new();
    let indices = if overlap_enabled {
        overlap_indices(gates)
    } else {
        Vec::new()
    };
    std::thread::scope(|scope| {
        let mut results = None;
        for (index, planned) in gates.iter().enumerate() {
            if assessment.needs_execution(planned) {
                let (passed, tail, spawned, diagnostic) = match &results {
                    Some(receiver) if indices.contains(&index) => {
                        let receiver: &std::sync::mpsc::Receiver<_> = receiver;
                        receiver
                            .recv()
                            .map_err(|_| anyhow!("candidate regression worker ended"))??
                    }
                    _ => run(&planned.gate)?,
                };
                let diagnostic = if let Some(diagnostic) = diagnostic {
                    Some((diagnostic.code, serde_json::to_value(diagnostic)?))
                } else {
                    None
                };
                assessment.record_execution(&planned.gate, passed, tail, spawned, diagnostic);
                if index == 0 && passed && !indices.is_empty() {
                    let (sender, receiver) = std::sync::mpsc::channel();
                    let run = &run;
                    let indices = &indices;
                    if std::thread::Builder::new()
                        .name("candidate-workflow-regressions".into())
                        .spawn_scoped(scope, move || {
                            for &target in indices {
                                let outcome = run(&gates[target].gate);
                                let fatal = outcome.is_err();
                                if sender.send(outcome).is_err() || fatal {
                                    break;
                                }
                            }
                        })
                        .is_ok()
                    {
                        results = Some(receiver);
                    }
                }
            }
        }
        Ok(assessment.into_report())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    fn planned(id: &str, dependencies: &[&str]) -> PlannedGate {
        PlannedGate {
            gate: GateDefinition {
                category: "ci".into(),
                command: vec!["fixture".into()],
                covers: None,
                depends_on: dependencies.iter().map(|id| (*id).into()).collect(),
                id: id.into(),
                minimum_profile: "light".into(),
                impact_inputs: None,
                impact_always: false,
                native_evidence: Vec::new(),
                candidate_preflight: None,
                responsibility: None,
            },
            deferral: None,
        }
    }

    fn fixture() -> Vec<PlannedGate> {
        vec![
            planned(PRECHECK_BARRIER, &[]),
            planned("sibling", &[PRECHECK_BARRIER]),
            planned(REPOSITORY_PRECHECKS_REGRESSION_ID, &[PRECHECK_BARRIER]),
            planned("consumer", &[REPOSITORY_PRECHECKS_REGRESSION_ID]),
        ]
    }

    #[test]
    fn candidate_batch_preserves_the_trusted_zero_test_diagnostic_and_blocks_dependents() {
        let gates = [planned("gate_a", &[]), planned("gate_b", &["gate_a"])];
        let report = execute(&gates, false, |gate| {
            assert_eq!(gate.id, "gate_a");
            let command = ["cargo", "test", "--", "--exact", "missing"]
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let issue = crate::cargo_test_evidence::require_execution(
                &gate.id,
                &command,
                "test result: ok. 0 passed; 0 failed;",
            )
            .unwrap_err();
            Ok((false, Vec::new(), true, Some(issue)))
        })
        .unwrap();
        assert_eq!(report.gates[0]["result"], "failed");
        assert_eq!(
            report.gates[0]["failureCode"],
            "gate_test_execution_unconfirmed"
        );
        assert_eq!(
            report.gates[0]["diagnostic"]["rootCause"]["state"],
            "not_located"
        );
        assert_eq!(
            report.gates[0]["diagnostic"]["evidenceCommand"][3],
            "--list"
        );
        assert_eq!(report.gates[1]["result"], "skipped");
        assert_eq!(report.gates[1]["because"], json!(["gate_a"]));
        assert_eq!(report.launched, ["gate_a"]);
    }

    #[test]
    fn independent_regression_overlaps_after_barrier_but_report_keeps_route_order() {
        let ready = AtomicBool::new(false);
        let arrived = (Mutex::new(0), Condvar::new());
        let report = execute(&fixture(), true, |gate| {
            match gate.id.as_str() {
                PRECHECK_BARRIER => ready.store(true, Ordering::Release),
                "sibling" | REPOSITORY_PRECHECKS_REGRESSION_ID => {
                    assert!(ready.load(Ordering::Acquire));
                    let (signals, changed) = &arrived;
                    let mut count = signals.lock().unwrap();
                    *count += 1;
                    changed.notify_all();
                    let (_guard, timed) = changed
                        .wait_timeout_while(count, Duration::from_secs(3), |count| *count < 2)
                        .unwrap();
                    assert!(
                        !timed.timed_out(),
                        "candidate gates did not run concurrently"
                    );
                    if gate.id == REPOSITORY_PRECHECKS_REGRESSION_ID {
                        return Ok((false, vec!["fixture timeout".into()], true, None));
                    }
                }
                _ => panic!("failed regression must block its consumer"),
            }
            Ok((true, Vec::new(), true, None))
        })
        .unwrap();
        assert_eq!(
            report.launched,
            [
                PRECHECK_BARRIER,
                "sibling",
                REPOSITORY_PRECHECKS_REGRESSION_ID
            ]
        );
        assert_eq!(
            report.gates[2],
            json!({"id": REPOSITORY_PRECHECKS_REGRESSION_ID, "result":"failed", "tail":["fixture timeout"]})
        );
        assert_eq!(
            report.gates[3],
            json!({"id":"consumer", "result":"skipped", "because":[REPOSITORY_PRECHECKS_REGRESSION_ID]})
        );
    }

    #[test]
    fn workflow_regressions_share_one_lane_and_preserve_distinct_results() {
        let mut gates = fixture();
        gates.insert(3, planned(WORKFLOW_CONVERGENCE_ID, &[PRECHECK_BARRIER]));
        assert_eq!(overlap_indices(&gates), [2, 3]);
        let regression_done = AtomicBool::new(false);
        let convergence_done = AtomicBool::new(false);
        let report = execute(&gates, true, |gate| {
            match gate.id.as_str() {
                REPOSITORY_PRECHECKS_REGRESSION_ID => {
                    regression_done.store(true, Ordering::Release)
                }
                WORKFLOW_CONVERGENCE_ID => {
                    assert!(regression_done.load(Ordering::Acquire));
                    convergence_done.store(true, Ordering::Release);
                }
                "consumer" => assert!(convergence_done.load(Ordering::Acquire)),
                _ => {}
            }
            Ok((true, Vec::new(), true, None))
        })
        .unwrap();
        assert_eq!(
            report.launched,
            [
                PRECHECK_BARRIER,
                "sibling",
                REPOSITORY_PRECHECKS_REGRESSION_ID,
                WORKFLOW_CONVERGENCE_ID,
                "consumer"
            ]
        );
        assert!(report.gates.iter().all(|row| row["result"] == "passed"));
    }

    #[test]
    fn failed_barrier_does_not_start_background_or_relax_deferrals() {
        let mut gates = fixture();
        gates.push(planned("deferred", &[PRECHECK_BARRIER]));
        gates[4].deferral = Some("fixture remains hosted");
        let report = execute(&gates, true, |gate| {
            assert_eq!(gate.id, PRECHECK_BARRIER);
            Ok((false, vec!["precheck unavailable".into()], true, None))
        })
        .unwrap();
        assert_eq!(report.launched, [PRECHECK_BARRIER]);
        assert_eq!(
            report.not_run,
            [json!({"id":"deferred", "reason":"fixture remains hosted"})]
        );
        assert!(
            report.gates[1..]
                .iter()
                .all(|row| row["result"] == "skipped")
        );
    }

    #[test]
    fn nested_convergence_or_extra_requirements_keep_the_original_serial_route() {
        let mut gates = fixture();
        gates[1].gate.id = WORKFLOW_CONVERGENCE_ID.into();
        assert!(overlap_indices(&gates).is_empty());
        gates[1].gate.id = "sibling".into();
        gates[2].gate.depends_on.push("sibling".into());
        assert!(overlap_indices(&gates).is_empty());
        let invoked = Mutex::new(Vec::new());
        let report = execute(&gates, true, |gate| {
            invoked.lock().unwrap().push(gate.id.clone());
            Ok((true, Vec::new(), true, None))
        })
        .unwrap();
        assert_eq!(*invoked.lock().unwrap(), report.launched);
        assert_eq!(
            report.launched,
            [
                PRECHECK_BARRIER,
                "sibling",
                REPOSITORY_PRECHECKS_REGRESSION_ID,
                "consumer"
            ]
        );
    }
}
