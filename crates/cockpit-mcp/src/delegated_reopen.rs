use std::path::Path;

use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller};
use cockpit_repository::{DelegatedReopenObservationPort, DelegatedReopenTargetIntent};
use serde_json::{Value, json};

use super::{digest_schema, object_schema, string_property, validate_id};

pub(super) const TOOL: &str = "work_item_reopen";
pub(super) const DESCRIPTION: &str = "Prepare or resume the exact authorized archived Work Item after a verified hosted CI failure. Uses a trusted host observer only; never falls back to GitHub.";
const MAX_TARGET_BYTES: usize = 8 * 1024;
const MAX_DECISION_BYTES: usize = 128 * 1024;

pub(super) fn schema() -> Value {
    let target = object_schema(
        json!({
            "provider": string_property("Configured provider type."),
            "repository": string_property("Exact approved provider project path."),
            "baseBranch": string_property("Exact approved development base."),
        }),
        &["provider", "repository", "baseBranch"],
    );
    let intent = object_schema(
        json!({
            "schemaVersion": {"const":1},
            "kind": {"const":"delegated_reopen_target"},
            "workItemId": string_property("Same canonical Work Item as the request."),
            "repositoryId": string_property("Logical identity of this checkout."),
            "archiveHead": {"type":"string","pattern":"^[0-9a-f]{40}$"},
            "delegatedActor": string_property("Actor of the independently approved delegation."),
            "target": target,
            "providerOrigin": string_property("Origin in the approved target identity, never a connection setting."),
            "providerRepositoryId": string_property("Stable provider project identity."),
            "ciSelector": string_property("Exact approved CI selector."),
            "releaseTag": string_property("Exact tag in the standing delegation."),
            "delegationDigest": digest_schema(),
        }),
        &[
            "schemaVersion",
            "kind",
            "workItemId",
            "repositoryId",
            "archiveHead",
            "delegatedActor",
            "target",
            "providerOrigin",
            "providerRepositoryId",
            "ciSelector",
            "releaseTag",
            "delegationDigest",
        ],
    );
    let mut schema = object_schema(
        json!({
            "action": {"type":"string","enum":["prepare","resume"]},
            "workItemId": string_property("Canonical archived Work Item."),
            "targetIntent": intent,
            "decisionBytes": {
                "type":"string","minLength":1,"maxLength":MAX_DECISION_BYTES,
                "description":"Exact original canonical JSON text returned by prepare. Required for resume only; 128 KiB UTF-8 byte limit."
            },
        }),
        &["action", "workItemId", "targetIntent", "taskCaller"],
    );
    schema["oneOf"] = json!([
        {"properties":{"action":{"const":"prepare"}},"not":{"required":["decisionBytes"]}},
        {"properties":{"action":{"const":"resume"}},"required":["decisionBytes"]},
    ]);
    schema
}

enum Action<'a> {
    Prepare,
    Resume(&'a str),
}

pub(super) struct Request<'a> {
    work_item_id: &'a str,
    action: Action<'a>,
    target: DelegatedReopenTargetIntent,
    caller: TaskAuthorizationCaller,
}

pub(super) fn parse(
    arguments: &Value,
    caller: Option<TaskAuthorizationCaller>,
) -> Result<Request<'_>, String> {
    let work_item_id = arguments["workItemId"]
        .as_str()
        .ok_or("workItemId is required")?;
    validate_id(work_item_id)?;

    let decision = arguments.get("decisionBytes");
    let action = match (arguments["action"].as_str(), decision) {
        (Some("prepare"), None) => Action::Prepare,
        (Some("prepare"), Some(_)) => return Err("prepare cannot include decisionBytes".into()),
        (Some("resume"), Some(value)) => {
            let text = value
                .as_str()
                .filter(|text| !text.is_empty() && text.len() <= MAX_DECISION_BYTES)
                .ok_or("resume decisionBytes must be non-empty UTF-8 text up to 128 KiB")?;
            Action::Resume(text)
        }
        (Some("resume"), None) => return Err("resume requires decisionBytes".into()),
        _ => return Err("action must be prepare or resume".into()),
    };
    let raw = arguments
        .get("targetIntent")
        .ok_or("targetIntent is required")?;
    if serde_json::to_vec(raw)
        .map_err(|error| error.to_string())?
        .len()
        > MAX_TARGET_BYTES
    {
        return Err("targetIntent exceeds 8 KiB".into());
    }
    let target: DelegatedReopenTargetIntent = serde_json::from_value(raw.clone())
        .map_err(|error| format!("invalid targetIntent: {error}"))?;
    if target.work_item_id != work_item_id {
        return Err("targetIntent Work Item does not match workItemId".into());
    }
    let caller = caller.ok_or("taskCaller is required")?;
    Ok(Request {
        work_item_id,
        action,
        target,
        caller,
    })
}

pub(super) fn dispatch(
    repo: &Path,
    runtime: &RuntimeContext,
    request: Request<'_>,
    observer: Option<&dyn DelegatedReopenObservationPort>,
) -> Result<Value, String> {
    let Request {
        work_item_id,
        action,
        target,
        caller,
    } = request;
    match action {
        Action::Prepare => {
            let plan = cockpit_repository::prepare_delegated_archived_reopen_with_observer(
                repo,
                work_item_id,
                &target,
                runtime,
                &caller,
                observer,
            )
            .map_err(|error| error.to_string())?;
            let decision = std::str::from_utf8(plan.decision_bytes())
                .map_err(|error| format!("delegated reopen decision is not UTF-8: {error}"))?;
            Ok(
                json!({"state":"prepared", "decisionBytes":decision, "approvalPlan":plan.approval_plan()}),
            )
        }
        Action::Resume(decision) => {
            cockpit_repository::resume_delegated_archived_reopen_with_observer(
                repo,
                work_item_id,
                &target,
                decision.as_bytes(),
                runtime,
                &caller,
                observer,
            )
            .map_err(|error| error.to_string())
        }
    }
}
