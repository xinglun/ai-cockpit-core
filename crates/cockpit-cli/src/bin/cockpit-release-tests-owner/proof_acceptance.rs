use super::{Request, source::SourceSnapshot};
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use serde_json::{Value, json};

pub(super) fn decode_proofs(
    bytes: &[u8],
    expected_schedule: &Value,
    request: &Request,
    snapshot: &SourceSnapshot,
) -> Result<Value> {
    let proof: Value = serde_json::from_slice(bytes)?;
    ensure!(
        proof["schemaVersion"] == 1
            && proof["kind"] == "release_tests_proof_diagnostic_component"
            && proof["identityClass"] == "local_observed_child"
            && proof["providerVerified"] == false
            && proof["complete"] == false
            && proof["formalAcceptance"] == false
            && proof["candidateBase"] == request.base
            && proof["candidateHead"] == request.head
            && proof["candidateTree"] == request.tree
            && proof["manifestDigest"] == Digest::sha256_bytes(&snapshot.manifest).as_str()
            && proof["lockDigest"] == Digest::sha256_bytes(&snapshot.lock).as_str(),
        "owned proof row set is incomplete or mismatches the same candidate scope"
    );
    let count = require_exact_proof_rows(&proof, expected_schedule)?;
    Ok(
        json!({"state":"local_owned_component_observed", "rows":count,
        "ownedOutputDigest":Digest::sha256_bytes(bytes).as_str()}),
    )
}

fn require_exact_proof_rows(proof: &Value, expected_schedule: &Value) -> Result<usize> {
    let rows = proof["rows"]
        .as_array()
        .context("no registered proof rows")?;
    let expected = expected_schedule["rows"]
        .as_array()
        .context("missing authoritative registered proof order")?;
    ensure!(
        !expected.is_empty() && expected.len() == rows.len(),
        "proof coverage differs from its registered full schedule"
    );
    let mut seen = std::collections::BTreeSet::new();
    for (row, expected) in rows.iter().zip(expected) {
        let id = expected["id"]
            .as_str()
            .context("registered proof id missing")?;
        ensure!(
            !id.is_empty()
                && seen.insert(id)
                && row["id"].as_str() == Some(id)
                && row["state"] == "observed",
            "proof producer did not observe the exact unique registered obligation"
        );
        let phases = row["phases"]
            .as_array()
            .context("actual proof phases unavailable")?;
        let planned = expected["phases"]
            .as_array()
            .context("registered proof phases unavailable")?;
        let mut phase_ids = std::collections::BTreeSet::new();
        ensure!(
            !planned.is_empty() && planned.len() == phases.len(),
            "proof phase count differs"
        );
        for (phase, planned) in phases.iter().zip(planned) {
            let name = planned
                .as_str()
                .context("registered proof phase has no identity")?;
            ensure!(
                !name.is_empty()
                    && phase_ids.insert(name)
                    && phase["phase"].as_str() == Some(name)
                    && phase["verdictDigest"].as_str().is_some_and(|digest| {
                        digest.strip_prefix("sha256:").is_some_and(|hex| {
                            hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
                        })
                    }),
                "missing, reordered or duplicate expected proof phase"
            );
        }
    }
    Ok(rows.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_missing_repeated_unordered_and_failed_proof_rows_without_starting_a_process() {
        let digest = format!("sha256:{}", "a".repeat(64));
        let witness = |name: &str| json!({"phase":name, "verdictDigest":digest});
        let expected = json!({"rows":[
            {"id":"one","phases":["positive","negative","negative_foreign_actor"]},
            {"id":"two","phases":["positive","negative"]},
        ]});
        let good = json!({"rows":[
            {"id":"one","state":"observed","phases":[witness("positive"),witness("negative"),witness("negative_foreign_actor")]},
            {"id":"two","state":"observed","phases":[witness("positive"),witness("negative")]},
        ]});
        assert_eq!(require_exact_proof_rows(&good, &expected).unwrap(), 2);
        let mut missing = good.clone();
        missing["rows"][0]["phases"].as_array_mut().unwrap().pop();
        let mut repeated = good.clone();
        repeated["rows"][0]["phases"][2] = witness("negative");
        let mut unordered = good.clone();
        unordered["rows"][0]["phases"]
            .as_array_mut()
            .unwrap()
            .swap(0, 1);
        let mut failed = good;
        failed["rows"][1]["state"] = json!("not_run");
        for invalid in [missing, repeated, unordered, failed] {
            assert!(require_exact_proof_rows(&invalid, &expected).is_err());
        }
    }
}
