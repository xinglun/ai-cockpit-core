use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let id = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("cockpit-p0-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(baseline: &Value, candidate: &Value) -> (i32, Value) {
    let directory = Fixture::new();
    for (name, value) in [("baseline.json", baseline), ("candidate.json", candidate)] {
        fs::write(directory.0.join(name), serde_json::to_vec(value).unwrap()).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-performance-regression-gate"))
        .current_dir(&directory.0)
        .args(["--p0", "baseline.json", "candidate.json"])
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    (output.status.code().unwrap(), report)
}

fn evidence() -> Value {
    serde_json::from_str(include_str!("fixtures/p0-synthetic.json")).unwrap()
}

fn reject(baseline: &Value, candidate: &Value, reason: &str) {
    let (status, report) = run(baseline, candidate);
    assert_eq!(status, 1);
    assert_eq!(report["state"], "failed");
    assert!(
        report["failures"]
            .as_array()
            .unwrap()
            .contains(&json!(reason)),
        "{report}"
    );
}

#[test]
fn p0_report_preserves_pass_and_rejection_outcomes() {
    let baseline = evidence();
    let mut candidate = baseline.clone();
    candidate["runtimeVersion"] = json!("different-runtime");
    candidate["runtimeDigest"] = json!(format!("sha256:{}", "d".repeat(64)));
    assert_eq!(
        run(&baseline, &candidate),
        (0, json!({"state":"passed","budgets":1,"schemaVersion":2}))
    );

    let mut candidate = baseline.clone();
    let sample = &mut candidate["samples"][0];
    sample["rawSamplesMs"] = json!(vec![20; 101]);
    sample["warmSamplesMs"] = json!(vec![20; 100]);
    sample["firstMeasurementMs"] = json!(20);
    for metric in ["p50Ms", "p95Ms", "p99Ms"] {
        sample["warm"][metric] = json!(20);
    }
    reject(&baseline, &candidate, "budget_exceeded:inspect:20>15");

    let mut candidate = baseline.clone();
    candidate["samples"][0]["warm"]["reliable"]["p95"] = json!(false);
    reject(
        &baseline,
        &candidate,
        "reliability_mismatch:candidate:inspect:warm.p95Ms",
    );

    let mut candidate = baseline.clone();
    let sample = &mut candidate["samples"][0];
    sample["rawSamplesMs"].as_array_mut().unwrap().pop();
    sample["warmSamplesMs"].as_array_mut().unwrap().pop();
    sample["sampleCount"] = json!(100);
    sample["warm"]["sampleCount"] = json!(99);
    for percentile in ["p50", "p95", "p99"] {
        sample["warm"][format!("{percentile}Ms")] = Value::Null;
        sample["warm"]["reliable"][percentile] = json!(false);
        sample["warm"]["unavailableReason"][percentile] = json!("insufficient_samples:99<100");
    }
    reject(
        &baseline,
        &candidate,
        "metric_unreliable:candidate:inspect:warm.p95Ms",
    );
}

#[test]
fn p0_report_binds_environment_scenario_toolchain_and_trace() {
    let mut baseline = evidence();
    let mut candidate = baseline.clone();
    candidate["environment"]["comparisonKey"] = json!("different");
    reject(&baseline, &candidate, "environment_incomparable");

    let mut candidate = baseline.clone();
    candidate["environment"]["repository"]["dirty"] = json!(true);
    reject(
        &baseline,
        &candidate,
        "scenario_fact_mismatch:candidate:small-clean",
    );

    let mut candidate = baseline.clone();
    baseline["environment"]["toolchain"] = json!({"rustcVersion":"rustc 1.98.1"});
    candidate["environment"]["toolchain"] = json!({"rustcVersion":"rustc 1.94.1"});
    reject(&baseline, &candidate, "toolchain_mismatch");

    let mut baseline = evidence();
    baseline["traceSchemaVersion"] = json!(2);
    reject(
        &baseline,
        &baseline,
        "measurement_records_missing:candidate:inspect",
    );
}

#[test]
fn p0_report_keeps_the_original_schema_one_shape_and_strict_identity() {
    let mut baseline = evidence();
    baseline["schemaVersion"] = json!(1);
    baseline["samples"] = json!([{"name":"inspect","elapsedMs":10,"iterations":1}]);
    baseline["budgets"] = json!([{"name":"inspect","maxElapsedMs":15}]);
    assert_eq!(
        run(&baseline, &baseline),
        (0, json!({"state":"passed","budgets":1,"schemaVersion":1}))
    );
    let mut candidate = baseline.clone();
    candidate["samples"][0]["elapsedMs"] = json!(20);
    reject(&baseline, &candidate, "budget_exceeded:inspect:20>15");
}

#[test]
fn p0_percentiles_and_budgets_do_not_round_large_integers() {
    let mut evidence = evidence();
    let amount = 9_007_199_254_740_993_u64;
    evidence["budgets"][0]["maxValueMs"] = json!(amount - 1);
    let sample = &mut evidence["samples"][0];
    sample["rawSamplesMs"] = json!(vec![amount; 101]);
    sample["warmSamplesMs"] = json!(vec![amount; 100]);
    sample["firstMeasurementMs"] = json!(amount);
    for percentile in ["p50Ms", "p95Ms", "p99Ms"] {
        sample["warm"][percentile] = json!(amount);
    }
    reject(
        &evidence,
        &evidence,
        "budget_exceeded:inspect:9007199254740993>9007199254740992",
    );
}

#[test]
fn acquisition_data_distinguishes_descriptive_and_release_grade_percentiles() {
    let mut baseline = evidence();
    baseline["budgets"][0]["maxValueMs"] = json!(95);
    let runtime = env!("CARGO_BIN_EXE_cockpit-runtime-benchmark");
    let diagnostic = |count: u32| {
        let raw = std::iter::once(1_000)
            .chain((1..=count).rev())
            .collect::<Vec<_>>();
        let out = Command::new(runtime)
            .args([
                "--summarize",
                "inspect",
                &serde_json::to_string(&raw).unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut sample: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            sample["rawSamplesMs"],
            json!(raw.into_iter().map(f64::from).collect::<Vec<_>>())
        );
        assert_eq!(sample["validWarmSampleCount"], count);
        sample["warmupCount"] = json!(0);
        sample["warmupSamplesMs"] = json!([]);
        sample
    };

    let five = diagnostic(5);
    assert_eq!(five["warm"]["p50Ms"], 3.0);
    assert!(five["warm"]["p95Ms"].is_null());
    let twenty = diagnostic(20);
    assert_eq!(twenty["warm"]["p95Ms"], 19.0);
    assert!(twenty["warm"]["p99Ms"].is_null());

    let mut candidate = baseline.clone();
    candidate["samples"][0] = diagnostic(99);
    assert_eq!(candidate["samples"][0]["warm"]["p95Ms"], 95.0);
    reject(
        &baseline,
        &candidate,
        "reliability_mismatch:candidate:inspect:warm.p95Ms",
    );

    candidate["samples"][0] = diagnostic(100);
    assert_eq!(
        run(&baseline, &candidate),
        (0, json!({"state":"passed","budgets":1,"schemaVersion":2}))
    );
    candidate["samples"][0]["warm"]["p95Ms"] = json!(94);
    reject(
        &baseline,
        &candidate,
        "percentile_mismatch:candidate:inspect:warm.p95Ms",
    );
}

#[test]
fn runtime_cli_grade_boundary_precedes_any_measurement() {
    let runtime = std::path::Path::new(env!("CARGO_BIN_EXE_cockpit-runtime-benchmark"));
    let directory = Fixture::new();
    let output = directory.0.join("capture.json");
    let run = |count| {
        Command::new(runtime)
            .arg(runtime)
            .arg(runtime.parent().unwrap())
            .arg(&output)
            .arg(count)
            .output()
            .unwrap()
    };
    let below = run("99");
    assert_eq!(below.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&below.stderr).trim(),
        "warm sample count must be at least 100"
    );
    let admitted = run("100");
    assert_eq!(admitted.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&admitted.stderr).trim(),
        "source/runtime binary inside the measured repository is not accepted"
    );
    assert!(!output.exists());
}
