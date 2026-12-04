use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AvailabilityReceipt {
    schema_version: u64,
    mode: String,
    evaluation: String,
    coverage_claimed: bool,
    state: String,
    reason: String,
    missing_inputs: Vec<String>,
}

pub(crate) fn parse(payload: &str) -> serde_json::Result<Value> {
    if !payload.trim_ascii_start().starts_with('{') {
        return Err(serde::de::Error::custom(
            "historical availability receipt must be a JSON object",
        ));
    }
    let receipt: AvailabilityReceipt = serde_json::from_str(payload)?;
    serde_json::to_value(receipt)
}

pub(crate) const VERIFY_COMMAND: &str = "__verify-historical-unavailable";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VerificationRequest {
    gate: cockpit_verification::gate_plan::GateDefinition,
    exit_code: i32,
    stdout: String,
    stderr: String,
}

pub(crate) fn verify_from_stdin(arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    use std::{io::Read, path::Path};

    let args = arguments.collect::<Vec<_>>();
    let [flag, repository] = args.as_slice() else {
        return 2;
    };
    if flag != "--repo" {
        return 2;
    }
    let result = (|| -> anyhow::Result<Option<Value>> {
        let root = Path::new(repository).canonicalize()?;
        anyhow::ensure!(root.is_dir(), "expected a repository directory");
        const MAX_REQUEST_BYTES: usize = 256 * 1024;
        let mut bytes = Vec::new();
        std::io::stdin()
            .lock()
            .take((MAX_REQUEST_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() <= MAX_REQUEST_BYTES,
            "historical verification request is too large"
        );
        let request: VerificationRequest = serde_json::from_slice(&bytes)?;
        Ok(
            crate::local_repository_gates::verify_historical_unavailable(
                &root,
                &request.gate,
                request.exit_code,
                &request.stdout,
                &request.stderr,
            ),
        )
    })();
    match result {
        Ok(verified) => {
            println!(
                "{}",
                serde_json::to_string(&verified).expect("serialize verification result")
            );
            0
        }
        Err(error) => {
            eprintln!("historical receipt verification failed: {error:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn optional_historical_receipt_has_one_typed_value_per_field() {
        let receipt = json!({
            "schemaVersion": 1,
            "mode": "optional",
            "evaluation": "cognitive-benefit",
            "coverageClaimed": false,
            "state": "unavailable",
            "reason": "optional_historical_corpus_not_configured",
            "missingInputs": [".ai/evaluation/cognitive-benefit-cases.json"],
        });
        let canonical = receipt.to_string();
        assert_eq!(parse(&canonical).expect("valid historical JSON"), receipt);
        let duplicated_field = canonical.replacen(
            r#""coverageClaimed":false"#,
            r#""coverageClaimed":false,"coverageClaimed":false"#,
            1,
        );
        assert!(
            parse(&duplicated_field).is_err(),
            "duplicate field is ambiguous"
        );
        assert!(parse(&canonical.replacen("false", "0", 1)).is_err());
        assert!(
            parse(&canonical.replacen("\"schemaVersion\":1", "\"schemaVersion\":1.0", 1)).is_err()
        );
        let positional = json!([
            1,
            "optional",
            "cognitive-benefit",
            false,
            "unavailable",
            "optional_historical_corpus_not_configured",
            [".ai/evaluation/cognitive-benefit-cases.json"],
        ]);
        assert!(
            parse(&positional.to_string()).is_err(),
            "receipt must be an object"
        );
    }
}
