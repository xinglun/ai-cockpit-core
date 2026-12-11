use serde_json::{Value, json};

const METRICS: [&str; 4] = [
    "cpuUserMicros",
    "cpuSystemMicros",
    "inputBlockOperations",
    "outputBlockOperations",
];

pub(super) fn summarize(capture: &Value, sample: &Value, elapsed: &[f64]) -> Option<Value> {
    if capture["source"] != "explicit-external-binary" || elapsed.is_empty() {
        return None;
    }
    let operation = sample["operationId"].as_str()?;
    let mut series: [Vec<u64>; 4] = std::array::from_fn(|_| Vec::with_capacity(elapsed.len()));
    let mut measured = 0;
    let mut previous_end = None;
    for record in sample["measurementRecords"].as_array()? {
        if record["kind"] != "warm" || record["valid"] != true {
            continue;
        }
        let started = record["phase"]["startNs"].as_u64()?;
        let ended = record["phase"]["endNs"].as_u64()?;
        let actual_elapsed = super::round_ms(record["elapsedMs"].as_f64()?);
        if started >= ended
            || previous_end.is_some_and(|end| end > started)
            || (elapsed.get(measured).copied() != Some(actual_elapsed))
            || record["operationId"] != operation
            || record["runtime"]["digest"] != capture["runtimeDigest"]
            || record["runtime"]["binaryDigest"] != capture["binaryDigest"]
            || record["repository"]["repositoryId"] != capture["repositoryId"]
        {
            return None;
        }
        let resource = &record["childResourceUsage"];
        if resource["available"] != true || resource["scope"] != "serial_reaped_children" {
            return None;
        }
        for (name, values) in METRICS.into_iter().zip(&mut series) {
            values.push(resource[name].as_u64()?);
        }
        previous_end = Some(ended);
        measured += 1;
    }
    if measured != elapsed.len() {
        return None;
    }
    let quantiles = METRICS
        .into_iter()
        .zip(series)
        .map(|(name, mut values)| {
            values.sort_unstable();
            let rank = |pct: usize| values[(values.len() * pct).div_ceil(100) - 1];
            (name.into(), json!({"p50":rank(50),"p95":rank(95)}))
        })
        .collect();
    Some(Value::Object(quantiles))
}

pub(super) fn compare(before: Option<Value>, after: Option<Value>) -> Value {
    match (before, after) {
        (Some(before), Some(after)) => json!({
            "state": "measured",
            "scope": "serial_reaped_children",
            "baseline": before,
            "candidate": after,
            "decision": "no_approved_resource_budget"
        }),
        (before, after) => json!({
            "state": "needs_evidence",
            "baselineAvailable": before.is_some(),
            "candidateAvailable": after.is_some(),
            "reason": "missing_or_unbound_per_sample_resource_evidence"
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::summarize;

    #[test]
    fn rejects_partial_or_unbound_resource_records_but_keeps_block_zero() {
        let runtime = serde_json::json!({
            "source": "explicit-external-binary", "runtimeDigest": "runtime",
            "binaryDigest": "binary", "repositoryId": "repository"
        });
        let mut sample = serde_json::json!({
            "operationId": "cli.status",
            "measurementRecords": [{
                "kind": "warm", "valid": true, "operationId": "cli.status",
                "elapsedMs": 2.0, "runtime": {"digest": "runtime", "binaryDigest": "binary"},
                "repository": {"repositoryId": "repository"},
                "phase": {"startNs": 1, "endNs": 2},
                "childResourceUsage": {"available": true, "scope": "serial_reaped_children",
                    "cpuUserMicros": 1100, "cpuSystemMicros": 120,
                    "inputBlockOperations": 0, "outputBlockOperations": 1}
            }]
        });
        let summary = summarize(&runtime, &sample, &[2.0]).expect("complete resource record");
        assert_eq!(summary["cpuUserMicros"]["p50"], 1100);
        assert_eq!(summary["inputBlockOperations"]["p95"], 0);
        assert!(summarize(&runtime, &sample, &[2.0, 3.0]).is_none());
        sample["measurementRecords"][0]["runtime"]["binaryDigest"] = "stale".into();
        assert!(summarize(&runtime, &sample, &[2.0]).is_none());
    }
}
