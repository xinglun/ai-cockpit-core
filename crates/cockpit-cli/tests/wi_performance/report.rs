use crate::probe::Sample;
use cockpit_verification::benchmark_stats::{
    WARM_PERCENTILES, WARM_QUANTILE_METHOD, insufficient_samples_reason, nearest_rank,
};
use serde_json::{Value, json};
use std::{env, thread};

const MINIMUM_OUTLIER_SAMPLES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Invocation {
    First,
    Repeated,
}

impl Invocation {
    fn name(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Repeated => "repeated",
        }
    }
}

#[derive(Default)]
pub(crate) struct Fixture {
    invoked: bool,
}

impl Fixture {
    pub(crate) fn observe(&mut self, sample: Sample) -> Observation {
        let invocation = if self.invoked {
            Invocation::Repeated
        } else {
            Invocation::First
        };
        self.invoked = true;
        Observation { invocation, sample }
    }
}

pub(crate) struct Observation {
    invocation: Invocation,
    sample: Sample,
}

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

fn outlier_bounds(ordered: &[f64]) -> Option<(f64, f64)> {
    if ordered.len() < MINIMUM_OUTLIER_SAMPLES {
        return None;
    }
    let (low, high) = (nearest_rank(ordered, 25), nearest_rank(ordered, 75));
    let reach = (high - low) * 1.5;
    Some((low - reach, high + reach))
}

fn valid_times(observations: &[Observation], invocation: Invocation) -> Vec<f64> {
    let mut times: Vec<f64> = observations
        .iter()
        .filter(|one| one.invocation == invocation && one.sample.exit == Some(0))
        .map(|one| one.sample.wall_ms)
        .collect();
    times.sort_by(f64::total_cmp);
    times
}

fn percentiles(ordered: &[f64]) -> Value {
    let mut summary = json!({"validSampleCount": ordered.len(), "unavailableReason": {}});
    for percentile in WARM_PERCENTILES {
        let enough = ordered.len() >= percentile.descriptive_minimum;
        summary[percentile.millis_field] =
            json!(enough.then(|| nearest_rank(ordered, percentile.rank)));
        if !enough {
            summary["unavailableReason"][percentile.label] = json!(insufficient_samples_reason(
                ordered.len(),
                percentile.descriptive_minimum
            ));
        }
    }
    summary
}

pub(crate) fn report(
    operation: &str,
    observations: &[Observation],
    binary_digest: &str,
    context: Value,
) -> Result<Value, &'static str> {
    if operation.is_empty() || observations.is_empty() {
        return Err("a report needs an operation name and at least one sample");
    }
    let first = valid_times(observations, Invocation::First);
    let repeated = valid_times(observations, Invocation::Repeated);
    let records: Vec<Value> = observations
        .iter()
        .enumerate()
        .map(|(ordinal, one)| {
            let sample = &one.sample;
            let valid = sample.exit == Some(0);
            let population = match one.invocation {
                Invocation::First => &first,
                Invocation::Repeated => &repeated,
            };
            let outlier = outlier_bounds(population)
                .filter(|_| valid)
                .map(|(low, high)| sample.wall_ms < low || sample.wall_ms > high);
            json!({
                "ordinal": ordinal,
                "invocation": one.invocation.name(),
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
        "statistics": {
            "quantileMethod": WARM_QUANTILE_METHOD,
            "first": percentiles(&first),
            "repeated": percentiles(&repeated),
        },
        "unsupported": unsupported,
    }))
}
