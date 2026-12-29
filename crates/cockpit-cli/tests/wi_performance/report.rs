use crate::probe::Sample;
use cockpit_verification::benchmark_stats::{nearest_rank, summarize};
use serde_json::{Value, json};
use std::{env, thread};

const MINIMUM_OUTLIER_SAMPLES: usize = 5;

const UNSUPPORTED: [(&str, &str); 4] = [
    (
        "peakResidentMemory",
        "no_reusable_source_without_default_child_tests",
    ),
    ("lockWait", "not_reported_by_the_product"),
    (
        "coldOperatingSystemCache",
        "dropping_it_requires_privileges",
    ),
    ("logicalIoBytes", "block_operations_are_not_bytes"),
];

fn outlier_bounds(mut ordered: Vec<f64>) -> Option<(f64, f64)> {
    if ordered.len() < MINIMUM_OUTLIER_SAMPLES {
        return None;
    }
    ordered.sort_by(f64::total_cmp);
    let (low, high) = (nearest_rank(&ordered, 25), nearest_rank(&ordered, 75));
    let reach = (high - low) * 1.5;
    Some((low - reach, high + reach))
}

pub(crate) fn report(
    operation: &str,
    samples: &[Sample],
    binary_digest: &str,
    context: Value,
) -> Result<Value, &'static str> {
    let raw: Vec<f64> = samples.iter().map(|sample| sample.wall_ms).collect();
    let repeated: Vec<f64> = samples
        .iter()
        .skip(1)
        .filter(|sample| sample.exit == Some(0))
        .map(|sample| sample.wall_ms)
        .collect();
    let statistics = summarize(operation, &raw, Some(&repeated), false)?;
    let bounds = outlier_bounds(repeated);
    let records: Vec<Value> = samples
        .iter()
        .enumerate()
        .map(|(ordinal, sample)| {
            let valid = sample.exit == Some(0);
            let outlier = bounds
                .filter(|_| valid && ordinal > 0)
                .map(|(low, high)| sample.wall_ms < low || sample.wall_ms > high);
            json!({
                "ordinal": ordinal,
                "invocation": if ordinal == 0 { "first" } else { "repeated" },
                "exit": sample.exit,
                "valid": valid,
                "wallMs": sample.wall_ms,
                "outlier": outlier,
                "stdoutBytes": sample.stdout.len(),
                "stderrBytes": sample.stderr.len(),
                "childResources": sample.resources,
            })
        })
        .collect();
    let unsupported: serde_json::Map<_, _> = UNSUPPORTED
        .into_iter()
        .map(|(metric, reason)| {
            (
                metric.to_owned(),
                json!({"available": false, "reason": reason}),
            )
        })
        .collect();
    Ok(json!({
        "operation": operation,
        "binarySha256": binary_digest,
        "host": {
            "os": env::consts::OS,
            "arch": env::consts::ARCH,
            "logicalCpus": thread::available_parallelism().map(usize::from).ok(),
        },
        "context": context,
        "samples": records,
        "statistics": statistics,
        "unsupported": unsupported,
    }))
}
