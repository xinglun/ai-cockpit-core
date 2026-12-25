use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn validate(path: &Path, expected_route_digest: &str) -> Result<(), String> {
    let invalid_receipt = |error: &dyn std::fmt::Display| {
        format!("{}: invalid promotion receipt: {error}", path.display())
    };
    let metadata = fs::symlink_metadata(path).map_err(|error| invalid_receipt(&error))?;
    if !metadata.is_file() {
        return Err(invalid_receipt(
            &"promotion receipt must be a regular non-symlink file",
        ));
    }
    let bytes = fs::read_to_string(path).map_err(|error| invalid_receipt(&error))?;
    let receipt: Value = serde_json::from_str(&bytes).map_err(|error| invalid_receipt(&error))?;
    let error = |reason| format!("{}: {reason}", path.display());
    let receipt = receipt
        .as_object()
        .ok_or_else(|| error("promotion receipt must be an object"))?;
    if receipt.get("schemaVersion").and_then(Value::as_u64) != Some(1)
        || receipt.get("kind").and_then(Value::as_str) != Some("repository_gate_receipt")
    {
        return Err(error("promotion receipt schema is invalid"));
    }
    if receipt.get("gateId").and_then(Value::as_str) != Some("docs_closed_work_item_promotion") {
        return Err(error("promotion receipt gate identity is invalid"));
    }
    if receipt.get("state").and_then(Value::as_str) != Some("passed")
        || receipt.get("exitCode").and_then(Value::as_i64) != Some(0)
    {
        return Err(error("promotion gate did not pass"));
    }
    if receipt.get("command")
        != Some(&json!([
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
            "--check-all"
        ]))
    {
        return Err(error("promotion receipt command is not canonical"));
    }
    let route = receipt
        .get("route")
        .and_then(Value::as_object)
        .ok_or_else(|| error("promotion receipt route identity is missing"))?;
    if !expected_route_digest.is_empty()
        && route.get("receiptDigest").and_then(Value::as_str) != Some(expected_route_digest)
    {
        return Err(error("promotion receipt route identity is stale"));
    }
    Ok(())
}
