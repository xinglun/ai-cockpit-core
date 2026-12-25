use super::{Capture, compare, round_ms, text};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const REQUIRED_INDEPENDENT_BATCHES: usize = 3;

fn measured_window(capture: &Capture) -> Result<(u64, u64), String> {
    if capture.document["source"] != "explicit-external-binary" {
        return Err("automatic calibration needs an actual Runtime capture".into());
    }
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    for sample in capture.document["samples"].as_array().into_iter().flatten() {
        let summarized = super::warm(sample, "calibration")?;
        let measured = sample["measurementRecords"]
            .as_array()
            .ok_or("calibration capture is missing per-sample process evidence")?
            .iter()
            .filter(|record| record["valid"] == true && record["kind"] == "warm");
        let mut actual = Vec::new();
        let mut previous_end = None;
        for record in measured {
            if record["runtime"]["digest"] != capture.document["runtimeDigest"]
                || record["runtime"]["binaryDigest"] != capture.document["binaryDigest"]
            {
                return Err("calibration sample is not bound to its reference Runtime".into());
            }
            let phase = &record["phase"];
            let interval = phase["startNs"].as_u64().zip(phase["endNs"].as_u64());
            let Some((start, end)) = interval.filter(|(start, end)| start < end) else {
                return Err("calibration capture has an invalid measurement interval".into());
            };
            if previous_end.is_some_and(|previous| previous > start) {
                return Err("calibration warm samples overlap or are out of order".into());
            }
            previous_end = Some(end);
            starts.push(start);
            ends.push(end);
            let elapsed = record["elapsedMs"]
                .as_f64()
                .filter(|number| number.is_finite() && *number >= 0.0)
                .ok_or("calibration sample has invalid measured duration")?;
            actual.push(round_ms(elapsed));
        }
        if actual != summarized {
            return Err("calibration warm summary does not match its process observations".into());
        }
    }
    starts
        .iter()
        .min()
        .zip(ends.iter().max())
        .map(|(start, end)| (*start, *end))
        .ok_or_else(|| "calibration capture does not contain measured process intervals".into())
}

pub(super) fn suggest(baseline: &[Capture], repeats: &[Capture]) -> Result<Value, String> {
    if repeats.is_empty() {
        return Ok(json!({"state":"not_requested","effectiveBudgetChanged":false}));
    }
    if repeats.iter().any(|repeat| {
        !baseline
            .iter()
            .any(|initial| initial.scenario == repeat.scenario)
    }) {
        return Err("calibration contains a scenario not measured by the reference Runtime".into());
    }
    let mut scenarios = Vec::new();
    for initial in baseline {
        let further: Vec<_> = repeats
            .iter()
            .filter(|repeat| repeat.scenario == initial.scenario)
            .collect();
        let mut windows = vec![measured_window(initial)?];
        let mut ranges = BTreeMap::<String, [[f64; 2]; 2]>::new();
        for repeat in &further {
            for field in ["runtimeDigest", "binaryDigest"] {
                let expected = text(&initial.document[field]);
                if expected.is_none() || expected != text(&repeat.document[field]) {
                    return Err(format!(
                        "calibration must use the same reference binary: {field}"
                    ));
                }
            }
            windows.push(measured_window(repeat)?);
            let rows = compare(
                std::slice::from_ref(initial),
                std::slice::from_ref(*repeat),
                None,
                true,
            )?
            .comparisons;
            for row in rows {
                let operation = row["operation"]
                    .as_str()
                    .ok_or("calibration comparison omitted the operation")?;
                let percentiles = &row["p50P95Ms"];
                let read = |side: &str, metric: &str| {
                    percentiles[side][metric]
                        .as_f64()
                        .ok_or("calibration comparison omitted a percentile")
                };
                let baseline = [read("off", "p50Ms")?, read("off", "p95Ms")?];
                let measured = [read("on", "p50Ms")?, read("on", "p95Ms")?];
                let range = ranges
                    .entry(operation.to_owned())
                    .or_insert([[baseline[0]; 2], [baseline[1]; 2]]);
                for i in 0..2 {
                    range[i][0] = range[i][0].min(measured[i]);
                    range[i][1] = range[i][1].max(measured[i]);
                }
            }
        }
        windows.sort_unstable();
        if windows.windows(2).any(|window| window[0].1 > window[1].0) {
            return Err("calibration captures are duplicated or overlap in time".into());
        }
        if windows.len() < REQUIRED_INDEPENDENT_BATCHES {
            scenarios.push(json!({
                "scenario":initial.scenario,"state":"insufficient_independent_batches",
                "actualBatches":windows.len(),"requiredBatches":REQUIRED_INDEPENDENT_BATCHES
            }));
            continue;
        }
        let suggestions: Vec<_> = ranges
            .into_iter()
            .map(|(operation, [p50, p95])| {
                json!({
                    "operation":operation,
                    "observedP50SpreadMs":round_ms(p50[1] - p50[0]),
                    "observedP95SpreadMs":round_ms(p95[1] - p95[0])
                })
            })
            .collect();
        scenarios.push(json!({
            "scenario":initial.scenario,"state":"suggested","independentBatches":windows.len(),
            "suggestions":suggestions
        }));
    }
    let state = if scenarios.iter().all(|entry| entry["state"] == "suggested") {
        "suggested"
    } else {
        "needs_more_evidence"
    };
    Ok(json!({
        "state":state,
        "basis":"repeat measurements of the same reference binary in comparable nonoverlapping runs",
        "requiresHumanApproval":true,
        "effectiveBudgetChanged":false,
        "scenarios":scenarios
    }))
}
