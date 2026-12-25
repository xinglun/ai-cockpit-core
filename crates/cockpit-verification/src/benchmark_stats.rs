use serde_json::{Value, json};

pub const MINIMUM_RELEASE_WARM_SAMPLES: usize = 100;
pub const WARM_QUANTILE_METHOD: &str = "nearest-rank-on-sorted-samples";

#[derive(Clone, Copy)]
pub struct WarmPercentile {
    pub label: &'static str,
    pub millis_field: &'static str,
    pub rank: usize,
    pub descriptive_minimum: usize,
}

pub const WARM_PERCENTILES: [WarmPercentile; 3] = [
    WarmPercentile {
        label: "p50",
        millis_field: "p50Ms",
        rank: 50,
        descriptive_minimum: 5,
    },
    WarmPercentile {
        label: "p95",
        millis_field: "p95Ms",
        rank: 95,
        descriptive_minimum: 20,
    },
    WarmPercentile {
        label: "p99",
        millis_field: "p99Ms",
        rank: 99,
        descriptive_minimum: 100,
    },
];

pub const fn release_warm_samples_sufficient(valid: usize) -> bool {
    valid >= MINIMUM_RELEASE_WARM_SAMPLES
}

pub fn nearest_rank_index(sample_count: usize, percentile: usize) -> Option<usize> {
    if sample_count == 0 || !(1..=100).contains(&percentile) {
        return None;
    }
    let rank = (percentile as u128 * sample_count as u128).div_ceil(100) as usize;
    Some(rank - 1)
}

pub fn nearest_rank(ordered: &[f64], percentile: usize) -> f64 {
    ordered[nearest_rank_index(ordered.len(), percentile).expect("nonempty percentile input")]
}

pub fn insufficient_samples_reason(valid: usize, minimum: usize) -> String {
    format!("insufficient_samples:{valid}<{minimum}")
}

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
        "minimumValidSampleCount": MINIMUM_RELEASE_WARM_SAMPLES,
        "quantileMethod": WARM_QUANTILE_METHOD,
        "reliable": {},
        "unavailableReason": {}
    });
    for WarmPercentile {
        label,
        millis_field,
        rank,
        descriptive_minimum,
    } in WARM_PERCENTILES
    {
        let (minimum, enough) = if release_grade {
            (
                MINIMUM_RELEASE_WARM_SAMPLES,
                release_warm_samples_sufficient(valid.len()),
            )
        } else {
            (descriptive_minimum, valid.len() >= descriptive_minimum)
        };
        stats["reliable"][label] = json!(enough);
        stats[millis_field] = json!(enough.then(|| nearest_rank(&ordered, rank)));
        if !enough {
            stats["unavailableReason"][label] =
                json!(insufficient_samples_reason(valid.len(), minimum));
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
