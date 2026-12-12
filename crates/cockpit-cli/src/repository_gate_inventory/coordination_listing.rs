use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

use super::{Options, write_inventory};

pub(crate) use cockpit_cli::cross_wi_acceptance::GATE_ID;
pub(crate) const COMMAND: [&str; 11] = [
    "cargo",
    "run",
    "--locked",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--example",
    "coordination_worktree_processes",
    "--",
    "--binary",
    "target/release/ai-cockpit",
];
const MISSING: &str = "mandatory coordination gate missing from actual route";
const COMMAND_DRIFT: &str = "coordination gate command or Runtime path drifted";

fn check_reports(manifest: &Path, source: &Value, output: &Path) -> Result<usize> {
    let report = output.join("full.json");
    let status = write_inventory(Options {
        manifest: manifest.into(),
        report: report.clone(),
        candidate_receipt: None,
        candidate_head: None,
        candidate_repository: None,
    })?;
    ensure!(status == 0, "full inventory listing failed");
    let report: Value = serde_json::from_slice(&fs::read(report)?)?;
    ensure!(report["state"] == "listed", "expected a listed report");
    let selected: Vec<_> = report["gates"]
        .as_array()
        .context("listed report gates must be an array")?
        .iter()
        .filter(|gate| gate["id"] == GATE_ID)
        .collect();
    ensure!(selected.len() == 1, "{MISSING}");
    ensure!(selected[0]["command"] == json!(COMMAND), "{COMMAND_DRIFT}");
    ensure!(
        selected[0]["dependsOn"] == json!(["docs_governance_integrity"]),
        "coordination gate prerequisite drifted"
    );
    let (index, gate) = source["gates"]
        .as_array()
        .context("manifest gates must be an array")?
        .iter()
        .enumerate()
        .find(|(_, gate)| gate["id"] == GATE_ID)
        .context(MISSING)?;
    ensure!(
        gate["category"] == "conformance",
        "coordination gate category drifted"
    );
    Ok(index)
}

pub(super) fn check(manifest: &Path, source: &Value) -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let index = check_reports(manifest, source, scratch.path())?;
    let candidate = scratch.path().join("manifest.json");
    for (name, replacement, diagnostic) in [
        ("removed", None, MISSING),
        (
            "category",
            Some(("category", json!("docs"))),
            "coordination gate category drifted",
        ),
        (
            "command",
            Some(("command/7", json!("wrong_coordination"))),
            COMMAND_DRIFT,
        ),
        (
            "binary-option",
            Some(("command/9", json!("--wrong-option"))),
            COMMAND_DRIFT,
        ),
        (
            "binary-path",
            Some(("command/10", json!("wrong/runtime"))),
            COMMAND_DRIFT,
        ),
    ] {
        let mut mutated = source.clone();
        if let Some((field, value)) = replacement {
            let path = format!("/gates/{index}/{field}");
            *mutated
                .pointer_mut(&path)
                .context("missing coordination mutation target")? = value;
        } else {
            mutated["gates"]
                .as_array_mut()
                .context("manifest gates must be an array")?
                .remove(index);
        }
        fs::write(&candidate, serde_json::to_vec(&mutated)?)?;
        let result = check_reports(&candidate, &mutated, scratch.path());
        let Err(error) = result else {
            anyhow::bail!("{name} mandatory coordination gate mutation was accepted");
        };
        ensure!(error.to_string() == diagnostic, "{name}: {error:#}");
    }
    Ok(())
}
