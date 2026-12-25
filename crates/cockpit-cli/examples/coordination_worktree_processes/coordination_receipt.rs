use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::io;
use std::path::Path;

const RECORD_FIELDS: [&str; 14] = [
    "nodeId",
    "program",
    "args",
    "identityDigest",
    "spawned",
    "reused",
    "passed",
    "exitCode",
    "terminationSignal",
    "stdout",
    "stderr",
    "outputDigest",
    "timedOut",
    "predecessorAttemptId",
];

struct ExecutionRecord<'a>(&'a Map<String, Value>);

impl Serialize for ExecutionRecord<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self
            .0
            .keys()
            .any(|key| !RECORD_FIELDS.contains(&key.as_str()))
        {
            return Err(serde::ser::Error::custom("unknown execution record field"));
        }
        let mut record = serializer.serialize_map(Some(self.0.len()))?;
        for field in RECORD_FIELDS {
            if let Some(value) = self.0.get(field) {
                record.serialize_entry(field, value)?;
            }
        }
        record.end()
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn binary_digest(binary: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut std::fs::File::open(binary)?, &mut hash)?;
    Ok(format!("sha256:{:x}", hash.finalize()))
}

pub(super) enum ExpectedExecution {
    Spawned(u64),
    Reused,
}

fn known_observation<'a>(value: &Value, allowed: &[&'a str]) -> &'a str {
    allowed
        .iter()
        .copied()
        .find(|candidate| value.as_str() == Some(candidate))
        .unwrap_or("unrecognized")
}

fn failure_class(result: &Value) -> &'static str {
    let Some(value) = result.get("failure") else {
        return "missing";
    };
    if value.is_null() {
        return "none";
    }
    let Some(code) = value.as_str().and_then(|summary| summary.split(':').next()) else {
        return "unrecognized";
    };
    cockpit_cli::cross_wi_acceptance::composition_failure_class(code).unwrap_or("unrecognized")
}

pub(super) fn diagnostic_failure_class(
    raw: &[u8],
    stderr: &[u8],
    child_success: bool,
) -> &'static str {
    if let Ok(envelope) = serde_json::from_slice::<Value>(raw) {
        let cause = failure_class(&envelope["result"]);
        if !matches!(cause, "missing" | "none" | "unrecognized") {
            return cause;
        }
        if child_success {
            return "receipt_invalid";
        }
        if String::from_utf8_lossy(stderr)
            .contains("composition refused before verifier execution;")
        {
            return "composition_refused_before_verifier";
        }
        return "child_refused_unclassified";
    }
    if child_success {
        "receipt_invalid"
    } else {
        "child_refused_without_receipt"
    }
}

fn verify_completion(result: &Value) -> io::Result<()> {
    if result["schemaVersion"] != 3
        || result["passed"] != true
        || result.get("failure") != Some(&Value::Null)
        || result["executionOutcome"] != "passed"
        || result["executionEvidenceComplete"] != true
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "missing successful composition evidence: schema={} passed={} failure={} outcome={} evidence_complete={} cleanup={} spawned={}",
                result["schemaVersion"].as_u64().unwrap_or_default(),
                result["passed"].as_bool().unwrap_or(false),
                failure_class(result),
                known_observation(
                    &result["executionOutcome"],
                    &["passed", "failed", "unknown"]
                ),
                result["executionEvidenceComplete"]
                    .as_bool()
                    .unwrap_or(false),
                known_observation(
                    &result["cleanupDisposition"],
                    &["cleaned", "retained", "deferred", "failed", "unknown"]
                ),
                result["processesSpawned"].as_u64().unwrap_or_default(),
            ),
        ));
    }
    let cleanup = &result["cleanup"];
    if result["cleanupDisposition"] != "cleaned"
        || cleanup["attempted"] != true
        || cleanup["removed"] != true
        || cleanup.get("error") != Some(&Value::Null)
    {
        return Err(invalid("composition cleanup was not confirmed"));
    }
    Ok(())
}

fn verify_execution(
    result: &Value,
    records: &[Value],
    expected: ExpectedExecution,
) -> io::Result<()> {
    let (spawned, reused) = match expected {
        ExpectedExecution::Spawned(count) => (count, false),
        ExpectedExecution::Reused => (0, true),
    };
    let expected_records = if reused { 1 } else { spawned };
    if records.len() as u64 != expected_records
        || result["processesSpawned"].as_u64() != Some(spawned)
        || records.iter().any(|record| {
            record["passed"] != true
                || record["reused"].as_bool() != Some(reused)
                || record["spawned"].as_bool() != Some(!reused)
        })
    {
        return Err(invalid(
            "composition did not execute or reuse the expected nodes",
        ));
    }
    Ok(())
}

fn verify_supervisor(result: &Value, runtime_digest: &str) -> io::Result<()> {
    let receipt = &result["supervisorReceipt"];
    let binding = &result["binding"];
    let verifier = &binding["verifier"];
    if binding["schemaVersion"] != 1
        || receipt["schemaVersion"] != 1
        || receipt["generation"] != 1
        || receipt["runNonce"].as_str().is_none_or(str::is_empty)
        || receipt["runtimeVersion"] != env!("CARGO_PKG_VERSION")
        || receipt["runtimeDigest"] != runtime_digest
        || verifier["runtimeVersion"] != receipt["runtimeVersion"]
        || verifier["runtimeDigest"] != receipt["runtimeDigest"]
    {
        return Err(invalid(
            "composition receipt does not identify the expected candidate and generation",
        ));
    }
    for (observed, required) in [
        (&receipt["attemptId"], &result["attemptId"]),
        (&receipt["repositoryId"], &binding["repositoryId"]),
        (&receipt["targetSha"], &binding["targetSha"]),
        (
            &receipt["commandPlanDigest"],
            &result["identity"]["commandDigest"],
        ),
    ] {
        if required.as_str().is_none_or(str::is_empty) || observed != required {
            return Err(invalid(
                "composition receipt does not match its attempt and binding",
            ));
        }
    }
    if result["ownerPid"].as_u64().is_none()
        || receipt["supervisor"]["processId"] != result["ownerPid"]
    {
        return Err(invalid(
            "composition receipt supervisor does not match the owner",
        ));
    }
    #[cfg(target_os = "linux")]
    if receipt["backend"] != "linux_subreaper"
        || receipt["descendantsReapedToEchild"] != true
        || receipt["linuxBootId"].as_str().is_none_or(str::is_empty)
    {
        return Err(invalid(
            "Linux composition receipt lacks supervisor cleanup evidence",
        ));
    }
    Ok(())
}

pub(super) fn verify(
    raw: &[u8],
    runtime_digest: &str,
    expected: ExpectedExecution,
) -> io::Result<String> {
    let envelope: Value =
        serde_json::from_slice(raw).map_err(|_| invalid("invalid composition envelope"))?;
    let result = &envelope["result"];
    let records = result["executionRecords"]
        .as_array()
        .ok_or_else(|| invalid("composition execution records array is missing"))?;
    verify_completion(result)?;
    verify_supervisor(result, runtime_digest)?;
    verify_execution(result, records, expected)?;
    let claimed = result["supervisorReceipt"]["executionRecordsDigest"]
        .as_str()
        .ok_or_else(|| invalid("execution receipt digest is missing"))?;
    let records: Vec<_> = records
        .iter()
        .map(|value| {
            value
                .as_object()
                .map(ExecutionRecord)
                .ok_or_else(|| invalid("execution record must be an object"))
        })
        .collect::<io::Result<_>>()?;
    let encoded =
        serde_json::to_vec(&records).map_err(|_| invalid("invalid execution record fields"))?;
    let observed = format!("sha256:{:x}", Sha256::digest(encoded));
    if observed != claimed {
        return Err(invalid("composition execution records digest mismatch"));
    }
    result["identity"]["environmentDigest"]
        .as_str()
        .filter(|digest| !digest.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid("composition has no observed environment digest"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn completion_error_identifies_the_terminal_failure_without_command_output() {
        let failed = json!({
            "schemaVersion": 3, "passed": false,
            "failure": "verifier_process_state_unknown:detail-not-for-log",
            "executionOutcome": "unknown", "executionEvidenceComplete": false,
            "cleanupDisposition": "retained", "processesSpawned": 1,
            "executionRecords": [{"stdout": "secret-fixture-output"}]
        });
        let error = verify_completion(&failed).unwrap_err().to_string();
        assert!(error.contains("verifier_process_state_unknown"), "{error}");
        assert!(error.contains("evidence_complete=false"), "{error}");
        assert!(error.contains("cleanup=retained"), "{error}");
        assert!(!error.contains("detail-not-for-log"), "{error}");
        assert!(!error.contains("secret-fixture-output"), "{error}");
        let envelope = json!({"result": failed});
        let encoded = serde_json::to_vec(&envelope).unwrap();
        assert_eq!(
            diagnostic_failure_class(&encoded, b"untrusted stderr", true),
            "verifier_process_state_unknown"
        );
        let timeout =
            serde_json::to_vec(&json!({"result":{"failure":"command_timed_out:untrusted detail"}}))
                .unwrap();
        assert_eq!(
            diagnostic_failure_class(&timeout, b"", false),
            "command_timed_out"
        );
        assert_eq!(
            diagnostic_failure_class(b"not json", b"private text", false),
            "child_refused_without_receipt"
        );
        assert_eq!(
            diagnostic_failure_class(b"not json", b"private text", true),
            "receipt_invalid"
        );
        assert_eq!(
            diagnostic_failure_class(
                b"{}",
                b"composition refused before verifier execution;",
                false
            ),
            "composition_refused_before_verifier"
        );
    }
}
