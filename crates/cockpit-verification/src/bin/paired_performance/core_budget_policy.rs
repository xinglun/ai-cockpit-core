use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

const MAX_POLICY_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    scope: String,
    budgets: Vec<Budget>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Budget {
    scenario: String,
    operation: String,
    p50_noise_ms: f64,
    p95_noise_ms: f64,
    p50_target_ms: Option<f64>,
}

pub(super) struct EffectiveBudgets {
    digest: String,
    budgets: BTreeMap<(String, String), Budget>,
}

pub(super) fn valid_binding(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

impl EffectiveBudgets {
    pub(super) fn read(path: &Path, expected_digest: &str) -> Result<Self, String> {
        Self::parse(&policy_bytes(path)?, expected_digest)
    }

    pub(super) fn proposal(
        &self,
        path: &Path,
        reason: &str,
        evidence: &Value,
    ) -> Result<Value, String> {
        let bytes = policy_bytes(path)?;
        let proposed_digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        let proposed = Self::parse(&bytes, &proposed_digest)?;
        let mut keys = self
            .budgets
            .keys()
            .chain(proposed.budgets.keys())
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys.dedup();
        let values = |entry: Option<&Budget>| {
            entry.map_or(Value::Null, |budget| {
                json!({
                    "p50NoiseMs":budget.p50_noise_ms,
                    "p95NoiseMs":budget.p95_noise_ms,
                    "p50TargetMs":budget.p50_target_ms
                })
            })
        };
        let changes: Vec<_> = keys
            .into_iter()
            .filter_map(|key| {
                let before = values(self.budgets.get(key));
                let after = values(proposed.budgets.get(key));
                (before != after).then(|| {
                    json!({
                        "scenario":key.0,"operation":key.1,"before":before,"proposed":after
                    })
                })
            })
            .collect();
        let disposition = if changes.is_empty() {
            "no_threshold_change"
        } else {
            "awaiting_human_approval"
        };
        let proposal = json!({
            "state":disposition,
            "effectivePolicyDigest":self.digest,
            "proposedPolicyDigest":proposed_digest,
            "reason":reason,
            "changes":changes,
            "evidenceIdentity":evidence,
            "effectiveBudgetChanged":false,
            "requiresHumanApproval":!changes.is_empty(),
        });
        let digest = format!(
            "sha256:{:x}",
            Sha256::digest(serde_json::to_vec(&proposal).map_err(|error| error.to_string())?)
        );
        Ok(json!({"proposal":proposal,"proposalDigest":digest}))
    }

    fn parse(bytes: &[u8], expected_digest: &str) -> Result<Self, String> {
        let digest = format!("sha256:{:x}", Sha256::digest(bytes));
        if digest != expected_digest {
            return Err(
                "effective Core performance budget does not match the trusted digest".into(),
            );
        }
        let policy: Policy = serde_json::from_slice(bytes)
            .map_err(|error| format!("invalid Core performance policy: {error}"))?;
        if policy.schema_version != 1 || policy.scope != "ai_cockpit_core" {
            return Err("performance budget is not a supported Core-only policy".into());
        }
        let mut budgets = BTreeMap::new();
        for budget in policy.budgets {
            if budget.scenario.trim().is_empty()
                || budget.operation.trim().is_empty()
                || !valid_limit(budget.p50_noise_ms)
                || !valid_limit(budget.p95_noise_ms)
                || budget
                    .p50_target_ms
                    .is_some_and(|target| !valid_limit(target) || target == 0.0)
            {
                return Err(
                    "Core performance policy contains an invalid operation or value".into(),
                );
            }
            let key = (budget.scenario.clone(), budget.operation.clone());
            if budgets.insert(key, budget).is_some() {
                return Err(
                    "Core performance policy has a duplicate scenario and operation".into(),
                );
            }
        }
        if budgets.is_empty() {
            return Err("Core performance policy has no governed operations".into());
        }
        Ok(Self { digest, budgets })
    }

    pub(super) fn annotate(&self, comparisons: &mut Vec<Value>) -> (&'static str, Value) {
        let mut missing = self
            .budgets
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let mut unknown = false;
        let mut regression = false;
        let mut missed_target = false;
        for row in comparisons.iter_mut() {
            let key = (
                row["scenario"].as_str().unwrap_or_default().to_owned(),
                row["operation"].as_str().unwrap_or_default().to_owned(),
            );
            let Some(budget) = self.budgets.get(&key) else {
                row["decision"] = json!("unknown");
                row["reason"] = json!("operation_has_no_approved_core_budget");
                unknown = true;
                continue;
            };
            let before_after = (
                row["deltaMs"]["p50Ms"].as_f64(),
                row["deltaMs"]["p95Ms"].as_f64(),
                row["p50P95Ms"]["candidate"]["p50Ms"].as_f64(),
            );
            let (Some(p50), Some(p95), Some(current_p50)) = before_after else {
                row["decision"] = json!("unknown");
                row["reason"] = json!("comparable_percentile_evidence_missing");
                unknown = true;
                continue;
            };
            missing.remove(&key);
            row["effectiveBudget"] = json!({
                "p50NoiseMs": budget.p50_noise_ms,
                "p95NoiseMs": budget.p95_noise_ms,
                "p50TargetMs": budget.p50_target_ms,
            });
            if p50 > budget.p50_noise_ms || p95 > budget.p95_noise_ms {
                row["decision"] = json!("investigate");
                row["reason"] = json!("comparable_latency_exceeds_reviewed_noise");
                regression = true;
            } else {
                row["decision"] = json!("within_noise");
                row["reason"] = json!("comparable_latency_within_reviewed_noise");
            }
            if let Some(target) = budget.p50_target_ms {
                let met = current_p50 < target;
                row["advisoryTarget"] = json!({
                    "state": if met { "met" } else { "not_met" },
                    "p50Ms": current_p50,
                    "targetMs": target,
                });
                missed_target |= !met;
            }
        }
        let absent: Vec<_> = missing
            .into_iter()
            .map(|(scenario, operation)| json!({"scenario":scenario,"operation":operation}))
            .collect();
        let state = if unknown || !absent.is_empty() {
            "needs_evidence"
        } else if regression {
            "needs_investigation"
        } else if missed_target {
            "target_warning"
        } else {
            "compared"
        };
        (
            state,
            json!({"digest": self.digest, "missingOperations": absent}),
        )
    }
}

fn policy_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_POLICY_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("Core performance budget is unreadable: {error}"))?;
    if bytes.len() as u64 > MAX_POLICY_BYTES {
        return Err("Core performance budget exceeds the policy size limit".into());
    }
    Ok(bytes)
}

fn valid_limit(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> EffectiveBudgets {
        let bytes = br#"{"schemaVersion":1,"scope":"ai_cockpit_core","budgets":[
          {"scenario":"small-clean","operation":"status","p50NoiseMs":10,"p95NoiseMs":20,"p50TargetMs":50},
          {"scenario":"small-clean","operation":"observe","p50NoiseMs":4,"p95NoiseMs":12}
        ]}"#;
        EffectiveBudgets::parse(bytes, &format!("sha256:{:x}", Sha256::digest(bytes))).unwrap()
    }

    fn sample(operation: &str, p50_delta: f64, p95_delta: f64) -> Value {
        json!({"scenario":"small-clean","operation":operation,"deltaMs":{"p50Ms":p50_delta,"p95Ms":p95_delta},"p50P95Ms":{"candidate":{"p50Ms":105}}})
    }

    #[test]
    fn matches_effective_policy_digest_without_authorizing_local_edits() {
        let bytes = b"changed policy bytes";
        assert!(matches!(
            EffectiveBudgets::parse(bytes, &format!("sha256:{}", "0".repeat(64))),
            Err(error) if error.contains("trusted digest")
        ));
    }

    #[test]
    fn target_warning_regression_and_incomplete_coverage_are_distinct() {
        let approved = policy();
        let mut rows = vec![sample("status", 0.0, 0.0), sample("observe", 0.0, 0.0)];
        assert_eq!(approved.annotate(&mut rows).0, "target_warning");
        rows[1] = sample("observe", 5.0, 0.0);
        assert_eq!(approved.annotate(&mut rows).0, "needs_investigation");
        assert_eq!(rows[1]["decision"], "investigate");
        rows.pop();
        let (state, report) = approved.annotate(&mut rows);
        assert_eq!(state, "needs_evidence");
        assert_eq!(report["missingOperations"][0]["operation"], "observe");
    }
}
