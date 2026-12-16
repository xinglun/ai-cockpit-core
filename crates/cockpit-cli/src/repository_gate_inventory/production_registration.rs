mod cargo_test_roots;

use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::{
    GateDefinition, REPOSITORY_PRECHECK_COMMAND, WORKFLOW_CONVERGENCE_COMMAND,
    WORKFLOW_CONVERGENCE_ID, validate_manifest,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const PRECHECKS: &str = "ci_repository_prechecks";
const GOVERNANCE: &str = "docs_governance_integrity";
const PROMOTION: &str = "docs_closed_work_item_promotion";

type Gates<'a> = BTreeMap<&'a str, &'a GateDefinition>;

fn gate<'a>(gates: &Gates<'a>, id: &str) -> Result<&'a GateDefinition> {
    gates
        .get(id)
        .copied()
        .with_context(|| format!("missing registered gate: {id}"))
}

fn waits_for_prechecks(gates: &Gates<'_>, id: &str) -> Result<bool> {
    let mut pending = vec![id];
    let mut visited = BTreeSet::new();
    while let Some(next) = pending.pop() {
        if next == PRECHECKS {
            return Ok(true);
        }
        if visited.insert(next) {
            pending.extend(gate(gates, next)?.depends_on.iter().map(String::as_str));
        }
    }
    Ok(false)
}

fn check_commands(gates: &Gates<'_>) -> Result<()> {
    let commands: &[(&str, &[&str])] = &[
        (PRECHECKS, &REPOSITORY_PRECHECK_COMMAND),
        (
            cockpit_verification::retirement_policy::GATE_ID,
            cockpit_verification::retirement_policy::GATE_COMMAND,
        ),
        (
            "conformance_contract_amendment_processes",
            &[
                "cargo",
                "test",
                "--locked",
                "-p",
                "cockpit-cli",
                "--test",
                "contract_amendment_processes",
            ],
        ),
        (
            super::COORDINATION_PROCESS_GATE_ID,
            &super::COORDINATION_PROCESS_GATE_COMMAND,
        ),
        (
            "release_annotated_tag",
            &[
                "cargo",
                "test",
                "--locked",
                "-p",
                "cockpit-release",
                "--test",
                "annotated_tag_identity",
            ],
        ),
        (
            PROMOTION,
            &[
                "cargo",
                "run",
                "--locked",
                "--offline",
                "--quiet",
                "-p",
                "cockpit-repository",
                "--bin",
                "cockpit-promotion-evidence-input",
                "--",
                ".",
                "--check-all",
            ],
        ),
        (
            "release_policy_regression",
            &[
                "cargo",
                "run",
                "--quiet",
                "--locked",
                "-p",
                "cockpit-cli",
                "--bin",
                "cockpit-release",
                "--",
                "release-gate-source-policy",
                "--repo",
                ".",
            ],
        ),
        (
            "release_workflow_policy",
            &[
                "cargo",
                "run",
                "--quiet",
                "--locked",
                "-p",
                "cockpit-cli",
                "--bin",
                "cockpit-release",
                "--",
                "workflow-source-policy",
                "--workflow",
                ".github/workflows/release.yml",
            ],
        ),
    ];
    for &(id, expected) in commands {
        let registered = gate(gates, id)?;
        ensure!(
            registered.command == expected,
            "registered command drift: {id}"
        );
    }
    let cargo = [
        "cargo",
        "run",
        "--locked",
        "--offline",
        "--quiet",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
        "--",
    ];
    for (id, subcommand) in [
        (
            "evaluation_cognitive_benefit",
            "__historical-cognitive-benefit",
        ),
        (
            "conformance_reference_file_inventory",
            "__reference-inventory",
        ),
    ] {
        ensure!(
            gate(gates, id)?
                .command
                .iter()
                .map(String::as_str)
                .eq(cargo.into_iter().chain([subcommand, "optional"])),
            "historical applicability command drift: {id}"
        );
    }
    let acceptance = &gate(gates, "docs_acceptance")?.command;
    ensure!(
        acceptance.iter().rev().take(2).map(String::as_str).eq([
            "target/repository-gate-receipts/docs_closed_work_item_promotion.json",
            "--promotion-receipt",
        ]),
        "docs_acceptance promotion receipt argument drift"
    );
    Ok(())
}

fn check_dependencies(gates: &Gates<'_>) -> Result<()> {
    let dependencies: &[(&str, &[&str])] = &[
        ("conformance_cross_wi_coordination_processes", &[GOVERNANCE]),
        ("release_annotated_tag", &[PRECHECKS]),
        (
            "workspace_package_tests",
            &["workspace_clippy", "workspace_format"],
        ),
        ("docs_acceptance", &[PROMOTION]),
        (
            "performance_regression",
            &[GOVERNANCE, "performance_p0_regression"],
        ),
    ];
    for &(id, expected) in dependencies {
        ensure!(
            gate(gates, id)?.depends_on == expected,
            "registered dependencies drift: {id}"
        );
    }
    let clippy = &gate(gates, "workspace_clippy")?.depends_on;
    ensure!(
        clippy.iter().any(|dependency| dependency == GOVERNANCE),
        "workspace_clippy must depend on {GOVERNANCE}"
    );
    ensure!(
        &gate(gates, "workspace_format")?.depends_on == clippy,
        "workspace_format dependencies must match workspace_clippy"
    );
    ensure!(
        gate(gates, "release_adopter")?
            .depends_on
            .iter()
            .any(|dependency| dependency == "release_version_consistency"),
        "release_adopter must depend on release_version_consistency"
    );
    Ok(())
}

fn check_precheck_convergence_partition(gates: &Gates<'_>) -> Result<()> {
    let precheck = gate(gates, PRECHECKS)?;
    let convergence = gate(gates, WORKFLOW_CONVERGENCE_ID)?;
    ensure!(
        convergence.command == WORKFLOW_CONVERGENCE_COMMAND,
        "registered convergence must run the complete shared source facts"
    );
    ensure!(
        convergence.depends_on == [PRECHECKS],
        "registered convergence must wait for the independent prechecks"
    );
    ensure!(
        precheck
            .impact_inputs
            .as_deref()
            .is_some_and(|inputs| inputs == ["**"])
            && convergence.impact_inputs == precheck.impact_inputs
            && convergence.minimum_profile == precheck.minimum_profile,
        "registered prechecks and convergence must have identical full-source coverage"
    );
    Ok(())
}

pub(super) fn check(repo: &std::path::Path, source: &Value) -> Result<()> {
    let manifest = super::parse_manifest(&serde_json::to_vec(source)?)?;
    validate_manifest(&manifest)?;
    let gates: Gates<'_> = manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect();
    for id in gates.keys() {
        ensure!(
            waits_for_prechecks(&gates, id)?,
            "all gates must wait for the cheap barrier: {id}"
        );
    }
    if manifest.schema_version == 2 {
        for (id, profile) in [
            (PRECHECKS, "light"),
            ("conformance_cross_wi_coordination_processes", "standard"),
            ("release_annotated_tag", "strict"),
        ] {
            ensure!(
                gate(&gates, id)?.minimum_profile == profile,
                "registered minimum profile drift: {id}"
            );
        }
    }
    ensure!(
        gate(&gates, "release_annotated_tag")?
            .impact_inputs
            .as_deref()
            .is_some_and(|inputs| inputs == ["**"]),
        "release_annotated_tag impact inputs drift"
    );
    check_dependencies(&gates)?;
    check_commands(&gates)?;
    check_precheck_convergence_partition(&gates)?;
    cargo_test_roots::check(repo, &manifest.gates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_prechecks_split_keeps_complete_convergence_coverage() {
        let manifest = super::super::parse_manifest(include_bytes!(
            "../../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        let check = |gates: &[GateDefinition]| {
            check_precheck_convergence_partition(
                &gates.iter().map(|gate| (gate.id.as_str(), gate)).collect(),
            )
        };
        assert!(check(&manifest.gates).is_ok());
        let index = manifest
            .gates
            .iter()
            .position(|gate| gate.id == WORKFLOW_CONVERGENCE_ID)
            .unwrap();
        for mutation in [
            |gate: &mut GateDefinition| {
                gate.command.pop();
            },
            |gate: &mut GateDefinition| gate.depends_on.clear(),
            |gate: &mut GateDefinition| gate.impact_inputs = Some(vec!["docs/**".into()]),
            |gate: &mut GateDefinition| gate.minimum_profile = "strict".into(),
        ] {
            let mut changed = manifest.gates.clone();
            mutation(&mut changed[index]);
            assert!(check(&changed).is_err());
        }
        let mut omitted = manifest.gates;
        omitted.remove(index);
        assert!(check(&omitted).is_err());
    }
}
