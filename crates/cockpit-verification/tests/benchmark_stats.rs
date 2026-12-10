use cockpit_verification::benchmark_stats::summarize;
use serde_json::{Value, json};

fn values(n: u32) -> Vec<f64> {
    (1..=n).map(f64::from).collect()
}
fn summary(n: u32, release: bool) -> Value {
    let mut samples = vec![120.0];
    samples.extend(values(n));
    summarize("status", &samples, None, release).unwrap()
}

#[test]
fn acquisition_order_precedes_sorting() {
    let s = summarize("status", &[120.0, 20.0, 22.0, 21.0], None, false).unwrap();
    assert_eq!(s["rawSamplesMs"], json!([120., 20., 22., 21.]));
    assert_eq!(s["rawSampleCount"], 4);
    assert_eq!(s["firstMeasurementMs"], 120.);
    assert_eq!(s["warmSamplesMs"], json!([20., 22., 21.]));
    assert_eq!(s["validWarmSampleCount"], 3);
    assert_eq!(
        s["warm"]["quantileMethod"],
        "nearest-rank-on-sorted-samples"
    );
    assert!(s["warm"]["p95Ms"].is_null());
    assert_eq!(
        s["warm"]["unavailableReason"]["p95"],
        "insufficient_samples:3<20"
    );
}

#[test]
fn diagnostic_percentiles_observe_each_minimum() {
    for (name, limit) in [("p50", 5), ("p95", 20), ("p99", 100)] {
        for n in [limit - 1, limit] {
            let w = &summary(n, false)["warm"];
            assert_eq!(w["reliable"][name], n == limit);
            assert_eq!(w[format!("{name}Ms")].is_null(), n < limit);
            if n < limit {
                assert_eq!(
                    w["unavailableReason"][name],
                    format!("insufficient_samples:{n}<{limit}")
                );
            }
        }
    }
    let seven = &summary(7, false)["warm"];
    assert_eq!(seven["sampleCount"], 7);
    assert_eq!(seven["p50Ms"], 4.);
    assert!(seven["p95Ms"].is_null() && seven["p99Ms"].is_null());
    let twenty = &summary(20, false)["warm"];
    assert_eq!(twenty["p50Ms"], 10.);
    assert_eq!(twenty["p95Ms"], 19.);
    assert_eq!(
        twenty["unavailableReason"]["p99"],
        "insufficient_samples:20<100"
    );
}

#[test]
fn release_grade_uses_one_hundred_valid_samples_for_every_percentile() {
    let below = summary(99, true);
    for k in ["p50", "p95", "p99"] {
        assert!(below["warm"][format!("{k}Ms")].is_null());
        assert_eq!(
            below["warm"]["unavailableReason"][k],
            "insufficient_samples:99<100"
        );
        assert_eq!(below["warm"]["reliable"][k], false);
    }
    let w = &summary(100, true)["warm"];
    assert_eq!(w["validSampleCount"], 100);
    assert_eq!(w["minimumValidSampleCount"], 100);
    for (k, value) in [("p50", 50.), ("p95", 95.), ("p99", 99.)] {
        assert_eq!(w[format!("{k}Ms")], value);
        assert_eq!(w["reliable"][k], true);
    }
}

#[test]
fn valid_samples_are_independent_of_raw_warm_count() {
    let valid = values(100);
    let mut raw = vec![120.];
    raw.extend(&valid);
    raw.push(999.);
    let s = summarize("status", &raw, Some(&valid), false).unwrap();
    assert_eq!(s["rawSampleCount"], 102);
    assert_eq!(s["validWarmSampleCount"], 100);
    assert_eq!(s["warm"]["sampleCount"], 101);
    assert_eq!(s["warm"]["validSampleCount"], 100);
    assert_eq!(s["warm"]["p50Ms"], 50.);
    assert_eq!(s["warm"]["p95Ms"], 95.);
    assert_eq!(
        summarize("status", &raw, Some(&[]), false).unwrap()["validWarmSampleCount"],
        0
    );
}

#[test]
fn invalid_values_and_empty_series_are_rejected() {
    assert!(summarize(" ", &[1.], None, false).is_err());
    assert!(summarize("status", &[], None, false).is_err());
    for value in [-1., f64::NAN, f64::INFINITY] {
        assert!(summarize("status", &[value], None, false).is_err());
        assert!(summarize("status", &[1.], Some(&[value]), false).is_err());
    }
}

#[test]
fn decimal_rounding_matches_the_measured_binary_value() {
    let s = summarize("status", &[1.2345, 0.0625, 0.1875, 2.6755], None, false).unwrap();
    assert_eq!(s["rawSamplesMs"], json!([1.234, 0.062, 0.188, 2.675]));
}

#[test]
fn shared_grade_and_rank_policy_is_usable_without_float_conversion() {
    use cockpit_verification::benchmark_stats::{
        MINIMUM_RELEASE_WARM_SAMPLES, nearest_rank_index, release_warm_samples_sufficient,
    };
    assert_eq!(MINIMUM_RELEASE_WARM_SAMPLES, 100);
    assert!(!release_warm_samples_sufficient(99));
    assert!(release_warm_samples_sufficient(100));
    assert_eq!(nearest_rank_index(101, 99), Some(99));
    assert_eq!(nearest_rank_index(0, 50), None);
}
