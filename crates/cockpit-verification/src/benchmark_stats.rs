pub fn nearest_rank(ordered: &[f64], percentile: usize) -> f64 {
    let rank = (percentile as u128 * ordered.len() as u128).div_ceil(100) as usize;
    ordered[rank - 1]
}

use serde_json::{Value, json};

const MINIMUM_WARM: usize = 100;
const PERCENTILES: [(&str, usize, usize); 3] = [("p50", 50, 5), ("p95", 95, 20), ("p99", 99, 100)];

fn measurements(values: &[f64]) -> Result<Vec<f64>, &'static str> {
    values
        .iter()
        .map(|&value| {
            if !value.is_finite() || value < 0.0 {
                return Err("benchmark samples must be finite and non-negative");
            }
            if value.fract() == 0.0 {
                return Ok(value);
            }
            format!("{value:.3}")
                .parse()
                .map_err(|_| "invalid decimal measurement")
        })
        .collect()
}

pub fn summarize(
    name: &str,
    raw_samples_ms: &[f64],
    valid_warm_samples_ms: Option<&[f64]>,
    release_grade: bool,
) -> Result<Value, &'static str> {
    if name.trim().is_empty() {
        return Err("benchmark sample name must be non-empty");
    }
    let raw = measurements(raw_samples_ms)?;
    let (&first, warm) = raw
        .split_first()
        .ok_or("benchmark samples must not be empty")?;
    let valid = valid_warm_samples_ms.map(measurements).transpose()?;
    let valid = valid.as_deref().unwrap_or(warm);
    let mut ordered = valid.to_vec();
    ordered.sort_by(f64::total_cmp);
    let mut stats = json!({
        "sampleCount": warm.len(),
        "validSampleCount": valid.len(),
        "minimumValidSampleCount": MINIMUM_WARM,
        "quantileMethod": "nearest-rank-on-sorted-samples",
        "reliable": {},
        "unavailableReason": {}
    });
    for (label, rank, floor) in PERCENTILES {
        let minimum = if release_grade { MINIMUM_WARM } else { floor };
        let enough = valid.len() >= minimum;
        stats["reliable"][label] = json!(enough);
        stats[format!("{label}Ms")] = json!(enough.then(|| nearest_rank(&ordered, rank)));
        if !enough {
            stats["unavailableReason"][label] =
                json!(format!("insufficient_samples:{}<{minimum}", valid.len()));
        }
    }
    Ok(json!({
        "name": name,
        "rawSamplesMs": raw,
        "rawSampleCount": raw.len(),
        "sampleCount": raw.len(),
        "firstMeasurementMs": first,
        "warmSamplesMs": warm,
        "validWarmSamplesMs": valid,
        "validWarmSampleCount": valid.len(),
        "warm": stats
    }))
}
