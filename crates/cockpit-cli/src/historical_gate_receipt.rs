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

#[cfg(any(target_os = "linux", test))]
pub(crate) fn revalidate_live_unavailable(
    repository: &std::path::Path,
    gate: &cockpit_verification::gate_plan::GateDefinition,
    observed: &Value,
) -> bool {
    let evidence = &observed["historicalEvaluation"];
    if observed["state"] != "not_applicable"
        || observed["exitCode"] != 3
        || observed["coverageClaimed"] != false
        || !evidence.is_object()
    {
        return false;
    }
    crate::local_repository_gates::verify_historical_unavailable(
        repository,
        gate,
        3,
        &evidence.to_string(),
        "",
    )
    .is_some_and(|verified| {
        [
            "state",
            "notApplicableReason",
            "coverageClaimed",
            "historicalEvaluation",
        ]
        .into_iter()
        .all(|field| {
            verified
                .get(field)
                .is_some_and(|value| observed.get(field) == Some(value))
        })
    })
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
    fn live_historical_terminal_keeps_unavailable_without_claiming_coverage() {
        use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};

        let root = tempfile::tempdir().unwrap();
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "conformance_reference_file_inventory")
            .unwrap();
        let missing = [
            "tests/conformance/reference-source.lock",
            "tests/conformance/v1-reference.lock",
        ];
        let canonical = json!({
            "schemaVersion":1,"mode":"optional","evaluation":"reference-inventory",
            "coverageClaimed":false,"state":"unavailable",
            "reason":"optional_historical_corpus_not_configured","missingInputs":missing,
        });
        let mut observed = crate::local_repository_gates::verify_historical_unavailable(
            root.path(),
            gate,
            3,
            &canonical.to_string(),
            "",
        )
        .expect("exact optional receipt");
        observed["exitCode"] = json!(3);
        assert!(revalidate_live_unavailable(root.path(), gate, &observed));
        let mut forged = observed.clone();
        forged["historicalEvaluation"]["missingInputs"] = json!(["unregistered fixture"]);
        assert!(!revalidate_live_unavailable(root.path(), gate, &forged));
        let mut other = gate.clone();
        other.command.push("unexpected".into());
        assert!(!revalidate_live_unavailable(root.path(), &other, &observed));
        let available = root.path().join(missing[0]);
        std::fs::create_dir_all(available.parent().unwrap()).unwrap();
        std::fs::write(available, b"new fixture").unwrap();
        assert!(!revalidate_live_unavailable(root.path(), gate, &observed));
    }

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
