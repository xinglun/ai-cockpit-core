use super::{BTreeMap, GateDefinition, Value, json};

pub(super) fn observe_prerequisites(
    gates: &BTreeMap<&str, &GateDefinition>,
    previous: &BTreeMap<String, Value>,
    bound: std::result::Result<(), &str>,
) -> Value {
    json!(
        [
            "ci_hci_human_takeover_outcome",
            "ci_hci_published_predecessor_exit",
            "ci_hci_work_item_retry_summary",
            "ci_hci_workspace_timeout_cli",
            "ci_retired_feature_policy_regression",
            "release_adopter_receipt_schema",
        ]
        .map(|case| {
            let prerequisite = gates.get(case).and_then(|gate| gate.depends_on.first());
            let state = bound.and_then(|()| {
                prerequisite
                    .and_then(|id| previous.get(id))
                    .map(|result| result["state"].clone())
                    .ok_or("prerequisite_result_absent")
            });
            json!({
                "gateId": case,
                "prerequisite": prerequisite,
                "observation": if state.is_ok() { "observed" } else { "not_run" },
                "reason": state.as_ref().err(),
                "prerequisiteState": state.unwrap_or_else(|_| json!("unknown")),
            })
        })
    )
}

use super::{Digest, GateExecution, Prepared, SelectionMode, Sha256};
use crate::workspace_package_runner::{
    self as runner,
    required_tests::{self, Observed},
};
use anyhow::{Context, Result, ensure};
use std::path::Path;

/// Lives for one local execution loop. There is no import from a phase or report.
#[derive(Default)]
pub(super) struct Batch {
    prior: BTreeMap<String, Observed>,
    workspace: Option<Result<(Value, Value)>>,
    passed_before_workspace: std::collections::BTreeSet<String>,
}

fn unique(launched: &[String], id: &str) -> bool {
    launched.iter().filter(|s| s.as_str() == id).count() == 1
}

fn eligible(p: &Prepared) -> Option<&Path> {
    let dev = p.development.as_ref()?;
    let root = dev.path.parent()?;
    if p.is_hosted()
        || p.route.stage != "pre_ci"
        || dev.receipt.final_candidate
        || dev.receipt.mode != SelectionMode::Incremental
        || !dev
            .receipt
            .selected_gate_ids
            .iter()
            .any(|id| id == runner::WORKSPACE_PACKAGE_GATE_ID)
    {
        return None;
    }
    let workspace = p
        .manifest
        .gates
        .iter()
        .find(|g| g.id == runner::WORKSPACE_PACKAGE_GATE_ID)?;
    (workspace.command
        == runner::development_subset_command(p.binary.to_str()?, &p.repository, root))
    .then_some(root)
}

impl Batch {
    pub(super) fn capture(
        &mut self,
        p: &Prepared,
        gate: &GateDefinition,
        previous: &BTreeMap<String, Value>,
        launched: &[String],
        execution: &mut GateExecution,
    ) {
        let Some(root) = eligible(p) else { return };
        if gate.id == runner::WORKSPACE_PACKAGE_GATE_ID {
            self.passed_before_workspace = previous
                .iter()
                .filter(|(_, row)| row["state"] == "passed" && row["exitCode"] == 0)
                .map(|(id, _)| id.clone())
                .collect();
            self.workspace = Some(consume(p, root, execution));
        } else if required_tests::NOT_CARRIED.contains(&gate.id.as_str()) {
            let proven = !gate.depends_on.is_empty()
                && gate.depends_on.iter().all(|id| {
                    unique(launched, id)
                        && previous.get(id).is_some_and(|prior| {
                            prior["state"] == "passed" && prior["exitCode"] == 0
                        })
                });
            self.prior.insert(
                gate.id.clone(),
                Observed {
                    prerequisites: proven,
                    argv: gate.command.clone(),
                    repository: p.repository.clone(),
                    status: execution.exit_code,
                    timed_out: execution.timed_out,
                    complete: !execution.interrupted
                        && !execution.cleanup_uncertain
                        && !execution.timed_out
                        && execution.exit_code.is_some(),
                    stdout: execution.stdout.clone(),
                    stderr: execution.stderr.clone(),
                },
            );
        }
    }

    pub(super) fn reconcile(
        &mut self,
        p: &Prepared,
        previous: &BTreeMap<String, Value>,
        launched: &[String],
        result: &mut Value,
    ) {
        let Some(bound) = self.workspace.take() else {
            return;
        };
        let checked = bound.and_then(|(plan, canonical)| {
            ensure!(
                unique(launched, runner::WORKSPACE_PACKAGE_GATE_ID),
                "duplicate workspace launch"
            );
            let impact = &p.development.as_ref().context("missing dispatch")?.receipt;
            required_tests::reconcile(
                (
                    &p.repository,
                    &bounded(&p.repository.join(required_tests::TABLE_PATH))?,
                ),
                &p.manifest.gates,
                impact,
                (&plan, &canonical),
                &self.prior,
                |id| {
                    self.passed_before_workspace.contains(id)
                        && unique(launched, id)
                        && previous
                            .get(id)
                            .is_some_and(|row| row["state"] == "passed" && row["exitCode"] == 0)
                },
                result["state"] == "passed",
            )
        });
        result["owedChecks"] = checked
            .unwrap_or_else(|reason| json!({"state":"unproven","reason":reason.to_string()}));
    }
}

fn consume(p: &Prepared, root: &Path, execution: &mut GateExecution) -> Result<(Value, Value)> {
    let impact = &p.development.as_ref().context("missing dispatch")?.receipt;
    ensure!(
        impact.route_receipt_digest == p.route.receipt_digest
            && impact.manifest_digest == format!("sha256:{:x}", Sha256::digest(&p.manifest_bytes)),
        "unbound impact"
    );
    let plan: Value =
        serde_json::from_slice(&bounded(&root.join(runner::DEVELOPMENT_PACKAGE_PLAN))?)?;
    ensure!(
        plan["impactReceiptDigest"] == impact.receipt_digest,
        "stale package selection"
    );
    let bytes = bounded(
        &root
            .join(runner::DEVELOPMENT_PACKAGE_REPORT)
            .with_extension("canonical.json"),
    )?;
    let binding = required_tests::binding(&bytes, &plan, impact)?;
    ensure!(
        execution.stdout == binding,
        "no matching supervised writer output"
    );
    execution.stdout.clear();
    let canonical: Value = serde_json::from_slice(&bytes)?;
    Ok((plan, canonical))
}

fn bounded(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let metadata = std::fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= super::MAX_TASK_OUTPUT_CAPTURE_BYTES,
        "invalid package evidence size or kind"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(metadata.len() + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "package evidence length changed"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::incremental_impact::DevelopmentImpactReceipt;

    fn impact() -> DevelopmentImpactReceipt {
        serde_json::from_value(json!({
            "schemaVersion":2,"kind":"development_impact_selection",
            "routeReceiptDigest":"route","manifestDigest":"manifest",
            "baseRevision":"base","headRevision":"revision",
            "changedPaths":[{"kind":"modified","path":"src/input.rs"}],
            "finalCandidate":false,"mode":"incremental","selectedGateIds":[],
            "executionOrder":[],"reason":"ordinary test","receiptDigest":"impact"
        }))
        .unwrap()
    }

    #[test]
    fn supervised_binding_changes_with_canonical_plan_and_impact() {
        let plan = json!({"mode":"incremental"});
        let mut receipt = impact();
        let digest = required_tests::binding(b"report", &plan, &receipt).unwrap();
        assert_ne!(
            digest,
            required_tests::binding(b"other!", &plan, &receipt).unwrap()
        );
        assert_ne!(
            digest,
            required_tests::binding(b"report", &Value::Null, &receipt).unwrap()
        );
        receipt.receipt_digest.push('1');
        assert_ne!(
            digest,
            required_tests::binding(b"report", &plan, &receipt).unwrap()
        );
        assert!(!unique(&["gate".into(), "gate".into()], "gate"));
        assert!(unique(&["first".into(), "gate".into()], "gate"));
    }

    #[test]
    fn original_order_selected_and_prior_runs_remain_distinct() {
        let gates=required_tests::NOT_CARRIED.iter().rev().map(|id|serde_json::from_value::<GateDefinition>(json!({
            "category":"ci","command":["example"],"id":id,"dependsOn":["required"],"impactInputs":["**"]
        })).unwrap()).collect::<Vec<_>>();
        let rows = gates
            .iter()
            .enumerate()
            .map(|(n, g)| {
                json!({
                    "gate":g.id,"target":format!("pkg/test/t{n}"),"name":format!("case{n}"),
                    "platforms":[{"context":"formal","target":"sample"}]
                })
            })
            .collect::<Vec<_>>();
        let table = serde_json::to_vec(&json!({"rows":rows})).unwrap();
        let mut report = json!({"state":"passed","planned":["other"],"executed":["other"],
        "requiredTests":{"host":"sample","recordComplete":true,"context":"unattributed",
            "tree":"tree","revision":"revision","sourceUnchanged":true,
            "tableSha256":format!("{:x}",Sha256::digest(&table)),
            "passed":[],"executions":{},"notStartedGroups":rows.iter().map(|r|r["target"].clone()).collect::<Vec<_>>()
        }});
        let mut plan = json!({"mode":"incremental","allPackages":["other","pkg"],"selectedPackages":["other"]});
        let mut prior = BTreeMap::new();
        let root = Path::new("repo");
        let check = |plan: &Value,
                     report: &Value,
                     prior: &BTreeMap<String, Observed>,
                     prereq: bool,
                     ok: bool,
                     receipt: &DevelopmentImpactReceipt| {
            required_tests::reconcile(
                (root, &table),
                &gates,
                receipt,
                (plan, report),
                prior,
                |_| prereq,
                ok,
            )
        };
        let dispatch = impact();
        let missing = check(&plan, &report, &prior, true, true, &dispatch).unwrap();
        assert_eq!(missing["checks"].as_array().unwrap().len(), 6);
        for (n, gate) in gates.iter().enumerate() {
            assert_eq!(missing["checks"][n]["gateId"], gate.id);
            assert_eq!(missing["checks"][n]["state"], "not_run");
            prior.insert(
                gate.id.clone(),
                Observed {
                    prerequisites: true,
                    argv: gate.command.clone(),
                    repository: root.to_owned(),
                    status: Some(0),
                    timed_out: false,
                    complete: true,
                    stdout: format!("test case{n} ... ok\n"),
                    stderr: String::new(),
                },
            );
        }
        let states = |observations: Value, expected: &str| {
            let values = observations["checks"].as_array().unwrap();
            assert_eq!(values.len(), 6);
            assert!(values.iter().all(|v| v["state"] == expected), "{values:?}");
        };
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "covered",
        );
        states(
            check(&plan, &report, &prior, false, true, &dispatch).unwrap(),
            "failed",
        );
        for run in prior.values_mut() {
            run.prerequisites = false;
        }
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "failed",
        );
        for run in prior.values_mut() {
            run.prerequisites = true;
            run.status = Some(1);
        }
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "failed",
        );
        for run in prior.values_mut() {
            run.status = Some(0);
            run.timed_out = true;
            run.complete = false;
        }
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "failed",
        );
        for run in prior.values_mut() {
            run.timed_out = false;
            run.complete = true;
            run.stdout.push_str(&run.stdout.clone());
        }
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "failed",
        );
        let mut unaffected = impact();
        unaffected.changed_paths.clear();
        assert_eq!(
            check(&plan, &report, &prior, true, true, &unaffected).unwrap()["checks"],
            json!([])
        );
        report["requiredTests"]["notStartedGroups"] = json!([]);
        states(
            check(&plan, &report, &BTreeMap::new(), true, true, &dispatch).unwrap(),
            "failed",
        );
        plan["selectedPackages"] = json!(["pkg"]);
        report["planned"] = json!(["pkg"]);
        report["executed"] = json!(["pkg"]);
        for row in &rows {
            report["requiredTests"]["executions"][row["target"].as_str().unwrap()] =
                json!({"exitCode":0,"spawned":true});
            let mut hit = row.clone();
            hit["carried"] = json!(false);
            report["requiredTests"]["passed"]
                .as_array_mut()
                .unwrap()
                .push(hit);
        }
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "covered",
        );
        states(
            check(&plan, &report, &prior, false, true, &dispatch).unwrap(),
            "failed",
        );
        states(
            check(&plan, &report, &prior, true, false, &dispatch).unwrap(),
            "failed",
        );
        report["requiredTests"]["passed"] = json!([]);
        states(
            check(&plan, &report, &prior, true, true, &dispatch).unwrap(),
            "failed",
        );
        report["requiredTests"]["recordComplete"] = json!(false);
        assert!(check(&plan, &report, &prior, true, true, &dispatch).is_err());
    }
}
