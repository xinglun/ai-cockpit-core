use serde_json::Value;
use std::{fs, path::Path};

pub(crate) fn validate(
    receipt: &Path,
    phases: &Path,
    tag: &str,
    kind: &str,
) -> Result<(), &'static str> {
    if !receipt.is_file() {
        return Err("receipt file is missing");
    }
    if tag.is_empty() {
        return Err("tag is missing");
    }
    if !matches!(kind, "install" | "upgrade") {
        return Err("kind must be install or upgrade");
    }
    let record = read(receipt).ok_or("receipt state or close decision is invalid")?;
    let version_matches = record["schemaVersion"].as_f64() == Some(1.0);
    if record["adopterAcceptance"] == "not_applicable" {
        if kind != "upgrade" {
            return Err("only an upgrade receipt may be not applicable");
        }
        return if version_matches
            && record["releasePublished"] == true
            && record["fromTag"].is_null()
            && record["toTag"] == tag
            && record["reason"]
                .as_str()
                .is_some_and(|reason| !reason.is_empty())
        {
            Ok(())
        } else {
            Err("not-applicable receipt is not bound to the requested Release")
        };
    }
    if !version_matches
        || record["adopterAcceptance"] != "passed"
        || record["cleanupState"] != "passed"
        || record["closeDecision"]["validated"] != true
    {
        return Err("receipt state or close decision is invalid");
    }
    match kind {
        "upgrade"
            if record["toTag"] != tag
                || !record["fromTag"].as_str().is_some_and(|from| from != tag) =>
        {
            return Err("upgrade receipt is not bound to the requested Release tag");
        }
        "install" if record["tag"] != tag => {
            return Err("install receipt is not bound to the requested Release tag");
        }
        _ => {}
    }
    if !phases.is_file() {
        return Err("phase receipt file is missing");
    }
    let invalid = "phase receipt does not contain exactly one succeeded close phase";
    let phases = read(phases).ok_or(invalid)?;
    let mut results: Box<dyn Iterator<Item = &Value>> = match &phases["results"] {
        Value::Array(items) => Box::new(items.iter()),
        Value::Object(items) => Box::new(items.values()),
        _ => return Err(invalid),
    };
    let mut closes = results
        .by_ref()
        .filter(|item| item["phase"] == "close" && item["status"] == "succeeded");
    if phases["schemaVersion"].as_f64() == Some(1.0)
        && closes.next().is_some()
        && closes.next().is_none()
    {
        Ok(())
    } else {
        Err(invalid)
    }
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}
