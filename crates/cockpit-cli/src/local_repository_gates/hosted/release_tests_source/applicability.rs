use super::*;
use cockpit_verification::{
    documentation_reader::source_only_terminal_records_unavailable,
    gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND,
};

pub(super) const PROMOTION: &str = "docs_closed_work_item_promotion";

pub(super) fn documentation_acceptance(gate: &GateDefinition) -> bool {
    gate.id == "docs_acceptance" && gate.command == DOCUMENTATION_ACCEPTANCE_COMMAND
}

pub(super) fn accepts_unattached_dependency(gate: &GateDefinition, dependency: &str) -> bool {
    documentation_acceptance(gate) && dependency == PROMOTION
}

pub(super) fn promotion_unavailable(repo: &Path, gate: &GateDefinition) -> Option<Value> {
    (gate.id == PROMOTION
        && gate.command == crate::repository_gate_inventory::PROMOTION_CHECK_ALL_COMMAND
        && source_only_terminal_records_unavailable(repo))
    .then(|| {
        json!({
            "id":gate.id,
            "state":"not_applicable",
            "notApplicableReason":"unattached_source_no_terminal_records",
            "coverageClaimed":false,
        })
    })
}

pub(super) fn historical_unavailable(
    repo: &Path,
    gate: &GateDefinition,
    terminal: &super::super::GateExecution,
) -> Result<Value> {
    ensure!(
        !terminal.timed_out && !terminal.cleanup_uncertain && !terminal.interrupted,
        "optional source evaluator did not finish under complete custody"
    );
    let exit = terminal
        .exit_code
        .context("optional evaluator has no exit status")?;
    let mut row = crate::local_repository_gates::verify_historical_unavailable(
        repo,
        gate,
        exit,
        &terminal.stdout,
        &terminal.stderr,
    )
    .context("optional historical evaluator did not return its authentic unavailable terminal")?;
    row["id"] = json!(gate.id);
    row["exitCode"] = json!(exit);
    Ok(row)
}
#[test]
fn only_exact_unattached_promotion_can_unblock_exact_docs_acceptance() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let manifest = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let gate = |id| manifest.gates.iter().find(|gate| gate.id == id).unwrap();
    let promotion = gate(PROMOTION);
    let mut foreign = promotion.clone();
    foreign.command.push("--promote".into());
    assert!(promotion_unavailable(root, &foreign).is_none());
    assert!(promotion_unavailable(root, promotion).is_some());
    let docs = gate("docs_acceptance");
    assert!(accepts_unattached_dependency(docs, PROMOTION));
    let mut other = docs.clone();
    other.command.push("--skip".into());
    assert!(!accepts_unattached_dependency(&other, PROMOTION));
    assert!(!accepts_unattached_dependency(
        docs,
        "evaluation_cognitive_benefit"
    ));
    fs::create_dir(root.join(".ai")).unwrap();
    fs::write(root.join(".ai/project.json"), b"{}").unwrap();
    assert!(promotion_unavailable(root, promotion).is_none());
}
