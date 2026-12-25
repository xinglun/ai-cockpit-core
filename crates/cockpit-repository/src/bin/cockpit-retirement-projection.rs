use cockpit_repository::pending_parity::row_links_valid;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SelectedReceipt {
    work_item_id: String,
    receipt_path: PathBuf,
    receipt_digest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SelectedOrdinarySuccessor {
    work_item_id: String,
    repository_id: String,
    recovery_path: PathBuf,
    recovery: Value,
    #[serde(default)]
    direct_cleanup_binding: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GovernanceInventoryRequest {
    current_release: String,
    #[serde(default)]
    pending_parity_rows_json: BTreeMap<String, String>,
    #[serde(default)]
    include_pending_parity: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RepositoryBatch {
    #[serde(default)]
    retirement_receipts: Vec<SelectedReceipt>,
    #[serde(default)]
    ordinary_successors: Vec<SelectedOrdinarySuccessor>,
    #[serde(default)]
    documentation_projection_candidates:
        Option<Vec<cockpit_repository::DocumentationProjectionCandidate>>,
    #[serde(default)]
    governance_inventory: Option<GovernanceInventoryRequest>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BatchInput {
    RetirementReceipts(Vec<SelectedReceipt>),
    Repository(RepositoryBatch),
}

fn pending_parity_row_validity(rows: BTreeMap<String, String>) -> BTreeMap<String, bool> {
    rows.into_iter()
        .filter_map(|(id, encoded)| {
            let value: Value = serde_json::from_str(&encoded).ok()?;
            let valid = row_links_valid(&id, &value);
            Some((id, valid))
        })
        .collect()
}

fn usage() -> ExitCode {
    eprintln!("usage: cockpit-retirement-projection --repo REPOSITORY");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(option), Some(root), None) = (args.next(), args.next(), args.next()) else {
        return usage();
    };
    if option != "--repo" {
        return usage();
    }
    let requests: BatchInput = match serde_json::from_reader(io::stdin().lock()) {
        Ok(requests) => requests,
        Err(error) => {
            eprintln!("selected retirement paths are invalid JSON: {error}");
            return ExitCode::from(2);
        }
    };
    let result = match requests {
        BatchInput::RetirementReceipts(requests) => {
            let mut results = BTreeMap::new();
            for request in requests {
                let valid = cockpit_repository::retirement_receipt_projection(
                    Path::new(&root),
                    &request.work_item_id,
                    &request.receipt_path,
                    &request.receipt_digest,
                )
                .unwrap_or(false);
                results.insert(request.work_item_id, valid);
            }
            json!(results)
        }
        BatchInput::Repository(requests) => {
            let documentation_projection_candidates = requests.documentation_projection_candidates;
            let governance_inventory = requests.governance_inventory;
            let mut retirements = BTreeMap::new();
            for request in requests.retirement_receipts {
                let valid = cockpit_repository::retirement_receipt_projection(
                    Path::new(&root),
                    &request.work_item_id,
                    &request.receipt_path,
                    &request.receipt_digest,
                )
                .unwrap_or(false);
                retirements.insert(request.work_item_id, valid);
            }
            let mut ordinary_successors = BTreeMap::new();
            for request in requests.ordinary_successors {
                let result = if request.direct_cleanup_binding {
                    cockpit_repository::ordinary_successor_state::read_direct_lineage_with_successor(
                        Path::new(&root),
                        &request.work_item_id,
                        &request.repository_id,
                        &request.recovery_path,
                    )
                } else {
                    cockpit_repository::ordinary_successor_state::
                        read_unbound_resource_lineage_with_successor(
                            Path::new(&root),
                            &request.work_item_id,
                            &request.repository_id,
                            &request.recovery_path,
                            &request.recovery,
                        )
                };
                let state = result
                    .ok()
                    .flatten()
                    .map(|(state, successor)| {
                        let state = match state {
                            cockpit_repository::ordinary_successor_state::OrdinarySuccessorState::Pending => "pending",
                            cockpit_repository::ordinary_successor_state::OrdinarySuccessorState::Closed => "closed",
                            cockpit_repository::ordinary_successor_state::OrdinarySuccessorState::Retired => "retired",
                        };
                        json!([state, successor])
                    })
                    .unwrap_or(Value::Null);
                ordinary_successors.insert(request.work_item_id, state);
            }
            let mut output = json!({
                "retirementReceipts": retirements,
                "ordinarySuccessors": ordinary_successors
            });
            if let Some(candidates) = documentation_projection_candidates {
                output["documentationProjection"] = json!(
                    cockpit_repository::select_governance_documentation_projection(
                        Path::new(&root),
                        &candidates,
                    )
                );
            }
            if let Some(request) = governance_inventory {
                let inventory = if request.include_pending_parity {
                    cockpit_repository::governance_integrity_inventory_with_pending_parity(
                        Path::new(&root),
                        &request.current_release,
                    )
                } else {
                    cockpit_repository::governance_integrity_inventory(
                        Path::new(&root),
                        &request.current_release,
                    )
                };
                match inventory {
                    Ok(mut inventory) => {
                        inventory["pendingParityRowValidity"] = json!(pending_parity_row_validity(
                            request.pending_parity_rows_json
                        ));
                        output["governanceInventory"] = inventory;
                    }
                    Err(error) => {
                        eprintln!("{error}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            output
        }
    };
    match serde_json::to_string(&result) {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
