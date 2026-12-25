use cockpit_protocol::RuntimeContext;
use serde_json::Value;
use std::path::Path;

pub(super) fn plan(
    repo: &Path,
    input: &str,
    work_item: Option<&str>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &RuntimeContext,
) -> Result<Value, String> {
    cockpit_repository::plan_portable_evidence(repo, work_item, Path::new(input), runtime, caller)
        .map_err(|error| error.to_string())
        .and_then(|plan| serde_json::to_value(plan).map_err(|error| error.to_string()))
}
