#[path = "coordination_egress_rule.rs"]
mod rule;

use crate::{CoordinationStore, collaboration_projection};
use rule::preserve_coordination_result;
use serde::Serialize;
use serde_json::{Value, json};

pub fn coordination_mutation_response<T: Serialize>(
    store: &CoordinationStore,
    result: T,
) -> Result<Value, serde_json::Error> {
    let result = serde_json::to_value(result)?;
    let projection = collaboration_projection(store)
        .map_err(|error| error.to_string())
        .and_then(|projection| serde_json::to_value(projection).map_err(|error| error.to_string()));
    let (result, projection, diagnostic) = preserve_coordination_result!(result, projection);
    let mut response = json!({"result":result,"projection":projection});
    if let Some(diagnostic) = diagnostic {
        response["projectionStatus"] = json!({
            "state": "unavailable",
            "diagnostic": diagnostic,
            "nextAction": "inspect_coordination",
            "resendMutation": false
        });
    }
    Ok(response)
}
