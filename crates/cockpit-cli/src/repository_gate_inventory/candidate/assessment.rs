use super::registration::PlannedGate;
use cockpit_verification::gate_plan::GateDefinition;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Passed,
    Failed,
    Skipped,
}

pub(in crate::repository_gate_inventory) struct BatchReport {
    pub(in crate::repository_gate_inventory) gates: Vec<Value>,
    pub(in crate::repository_gate_inventory) not_run: Vec<Value>,
    pub(in crate::repository_gate_inventory) launched: Vec<String>,
}

pub(super) struct BatchAssessment<'a> {
    outcomes: BTreeMap<&'a str, Outcome>,
    report: BatchReport,
}

impl<'a> BatchAssessment<'a> {
    pub(super) fn new() -> Self {
        Self {
            outcomes: BTreeMap::new(),
            report: BatchReport {
                gates: Vec::new(),
                not_run: Vec::new(),
                launched: Vec::new(),
            },
        }
    }

    pub(super) fn needs_execution(&mut self, planned: &'a PlannedGate) -> bool {
        let PlannedGate { gate, deferral } = planned;
        if let Some(reason) = deferral {
            self.report
                .not_run
                .push(json!({"id": gate.id, "reason": reason}));
            return false;
        }
        let blocked = gate
            .depends_on
            .iter()
            .filter(|id| {
                matches!(
                    self.outcomes.get(id.as_str()),
                    Some(Outcome::Failed | Outcome::Skipped)
                )
            })
            .collect::<Vec<_>>();
        if blocked.is_empty() {
            return true;
        }
        self.outcomes.insert(&gate.id, Outcome::Skipped);
        self.report
            .gates
            .push(json!({"id": gate.id, "result": "skipped", "because": blocked}));
        false
    }

    pub(super) fn record_execution(
        &mut self,
        gate: &'a GateDefinition,
        passed: bool,
        tail: Vec<String>,
        spawned: bool,
        diagnostic: Option<(&str, Value)>,
    ) {
        if spawned {
            self.report.launched.push(gate.id.clone());
        }
        let outcome = if passed {
            self.report
                .gates
                .push(json!({"id": gate.id, "result": "passed"}));
            Outcome::Passed
        } else {
            let mut failure = json!({"id": gate.id, "result": "failed", "tail": tail});
            if let Some((code, diagnostic)) = diagnostic {
                failure["failureCode"] = json!(code);
                failure["diagnostic"] = diagnostic;
            }
            self.report.gates.push(failure);
            Outcome::Failed
        };
        self.outcomes.insert(&gate.id, outcome);
    }

    pub(super) fn into_report(self) -> BatchReport {
        self.report
    }
}
