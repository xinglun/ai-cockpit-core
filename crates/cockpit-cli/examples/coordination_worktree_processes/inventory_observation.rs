use super::checked;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Registration {
    work_item_id: String,
    worktree_path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    event_id: String,
    work_item_id: String,
    generation: u64,
}

#[derive(Deserialize)]
struct Inventory {
    registrations: Vec<Registration>,
    events: Vec<Event>,
    recoveries: Vec<Value>,
}

pub(super) enum Stage<'a> {
    Registered,
    Recovered {
        event_id: &'a str,
        receipt: &'a Value,
    },
}

pub(super) fn observe(
    binary: &Path,
    fixture: &Path,
    registered_id: &str,
    stage: Stage<'_>,
) -> Result<Value> {
    let output = checked(
        Command::new(binary)
            .args(["work-item", "coordination", "inspect", "--repo"])
            .arg(fixture.join("root")),
    )?;
    let inventory: Inventory = serde_json::from_slice(&output.stdout)?;
    let expected = [("WI-A", "wi-a"), ("WI-B", "wi-b"), ("WI-C", "wi-c")];
    ensure!(
        inventory.registrations.len() == expected.len(),
        "unexpected registration count"
    );
    for (id, worktree) in expected {
        let path = fixture.join(worktree);
        ensure!(
            inventory
                .registrations
                .iter()
                .any(|row| row.work_item_id == id && row.worktree_path == path),
            "missing registration for {id} at {}",
            path.display()
        );
    }
    let has_event = |id: &str, wi: &str, generation| {
        inventory
            .events
            .iter()
            .any(|e| e.event_id == id && e.work_item_id == wi && e.generation == generation)
    };
    ensure!(
        has_event(registered_id, "WI-C", 1),
        "registered event is missing from coordination inspect"
    );
    let report = match stage {
        Stage::Registered => {
            ensure!(
                inventory.events.len() == 1,
                "initial event was not recorded exactly once"
            );
            json!(inventory.registrations.len())
        }
        Stage::Recovered { event_id, receipt } => {
            ensure!(
                inventory.events.len() == cockpit_cli::cross_wi_acceptance::EVENT_COUNT
                    && event_id != registered_id
                    && has_event(event_id, "WI-A", 1),
                "final inventory does not contain the two observed events"
            );
            let result = receipt
                .get("result")
                .context("missing observed recovery result")?;
            ensure!(
                result["eventId"].as_str() == Some(event_id)
                    && inventory.recoveries.contains(result),
                "final inventory does not contain the observed recovery receipt"
            );
            json!({
                "registrations": inventory.registrations.len(),
                "deduplicatedEvents": inventory.events.len(),
                "recoveryRecorded": true
            })
        }
    };
    Ok(report)
}
