use cockpit_verification::benchmark_stats::{
    MINIMUM_RELEASE_WARM_SAMPLES, WARM_PERCENTILES, nearest_rank, release_warm_samples_sufficient,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: cockpit-paired-performance-report --baseline CAPTURE --candidate CAPTURE --output REPORT [--noise-budget-ms NUMBER] [--diagnostics-off CAPTURE --diagnostics-on CAPTURE]";

#[derive(Default)]
struct Arguments {
    baseline: Vec<PathBuf>,
    candidate: Vec<PathBuf>,
    diagnostics_off: Vec<PathBuf>,
    diagnostics_on: Vec<PathBuf>,
    output: Option<PathBuf>,
    noise_budget: Option<f64>,
}

fn parse(values: Vec<OsString>) -> Result<Arguments, String> {
    let mut result = Arguments::default();
    let mut args = values.into_iter();
    while let Some(argument) = args.next() {
        let name = argument.to_str().ok_or("argument name is not UTF-8")?;
        let (flag, inline) = name
            .split_once('=')
            .map_or((name, None), |(flag, value)| (flag, Some(value)));
        if !matches!(
            flag,
            "--baseline"
                | "--candidate"
                | "--diagnostics-off"
                | "--diagnostics-on"
                | "--output"
                | "--noise-budget-ms"
        ) {
            return Err(format!("unknown argument: {flag}"));
        }
        let value = if let Some(value) = inline {
            OsString::from(value)
        } else {
            args.next()
                .filter(|value| !value.to_string_lossy().starts_with("--"))
                .ok_or_else(|| format!("{flag} requires a value"))?
        };
        match flag {
            "--baseline" => result.baseline.push(value.into()),
            "--candidate" => result.candidate.push(value.into()),
            "--diagnostics-off" => result.diagnostics_off.push(value.into()),
            "--diagnostics-on" => result.diagnostics_on.push(value.into()),
            "--output" => result.output = Some(value.into()),
            "--noise-budget-ms" => {
                let number = value
                    .to_string_lossy()
                    .parse::<f64>()
                    .ok()
                    .filter(|number| number.is_finite() && *number >= 0.0)
                    .ok_or("noise budget must be a finite non-negative number")?;
                result.noise_budget = Some(number);
            }
            _ => unreachable!(),
        }
    }
    if result.baseline.is_empty() || result.candidate.is_empty() || result.output.is_none() {
        return Err("--baseline, --candidate, and --output are required".into());
    }
    Ok(result)
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| !value.trim().is_empty())
}

struct Capture {
    scenario: String,
    document: Value,
}

fn read_captures(paths: &[PathBuf]) -> Result<Vec<Capture>, String> {
    let mut captures: Vec<Capture> = Vec::new();
    for path in paths {
        let display = path.display();
        let unreadable = |error| format!("capture unreadable: {display}: {error}");
        let bytes = fs::read(path).map_err(|error| unreadable(error.to_string()))?;
        let document: Value =
            serde_json::from_slice(&bytes).map_err(|error| unreadable(error.to_string()))?;
        if document["schemaVersion"].as_f64() != Some(2.0) {
            return Err(format!("capture is not schema 2: {display}"));
        }
        for field in ["runtimeDigest", "repositoryId", "binaryDigest"] {
            let valid = document[field]
                .as_str()
                .and_then(|digest| digest.strip_prefix("sha256:"))
                .is_some_and(|suffix| {
                    suffix.len() == 64 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
                });
            if !valid {
                return Err(format!("{display}:{field} must be a sha256 digest"));
            }
        }
        text(&document["runtimeVersion"])
            .ok_or_else(|| format!("capture runtimeVersion missing: {display}"))?;
        let scenario = text(&document["scenario"])
            .ok_or_else(|| format!("capture scenario missing: {display}"))?
            .to_owned();
        if !document["samples"]
            .as_array()
            .is_some_and(|samples| !samples.is_empty())
        {
            return Err(format!("capture samples missing: {display}"));
        }
        if captures.iter().any(|capture| capture.scenario == scenario) {
            return Err("a capture set contains duplicate scenarios".into());
        }
        captures.push(Capture { scenario, document });
    }
    Ok(captures)
}

fn identity<'a>(capture: &'a Value, label: &str) -> Result<&'a Value, String> {
    let environment = &capture["environment"];
    if !environment.is_object() {
        return Err(format!("{label} environment is missing"));
    }
    if !environment["comparisonKey"]
        .as_str()
        .is_some_and(|key| !key.starts_with("unavailable:"))
    {
        return Err(format!("{label} environment comparison key is unavailable"));
    }
    if !environment["toolchain"].is_object() {
        return Err(format!("{label} toolchain identity is missing"));
    }
    Ok(environment)
}

fn sample_map<'a>(capture: &'a Value, label: &str) -> Result<BTreeMap<&'a str, &'a Value>, String> {
    let mut samples = BTreeMap::new();
    for sample in capture["samples"].as_array().into_iter().flatten() {
        let name = sample["name"]
            .as_str()
            .ok_or_else(|| format!("{label} has a malformed sample"))?;
        if samples.insert(name, sample).is_some() {
            return Err(format!("{label} has duplicate operation: {name}"));
        }
    }
    Ok(samples)
}

fn round_ms(value: f64) -> f64 {
    format!("{value:.3}")
        .parse()
        .expect("finite rounded measurement")
}

fn warm(sample: &Value, label: &str) -> Result<Vec<f64>, String> {
    let malformed = || format!("{label} has malformed validWarmSamplesMs");
    let samples = sample["validWarmSamplesMs"]
        .as_array()
        .ok_or_else(malformed)?;
    let values = samples
        .iter()
        .map(|value| {
            value
                .as_f64()
                .filter(|number| number.is_finite() && *number >= 0.0)
                .map(round_ms)
                .ok_or_else(malformed)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !release_warm_samples_sufficient(values.len()) {
        return Err(format!(
            "{label} has insufficient valid warm samples: {}<{MINIMUM_RELEASE_WARM_SAMPLES}",
            values.len()
        ));
    }
    Ok(values)
}

fn percentiles(values: &[f64]) -> BTreeMap<&'static str, f64> {
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    WARM_PERCENTILES
        .into_iter()
        .map(|percentile| {
            (
                percentile.millis_field,
                nearest_rank(&ordered, percentile.rank),
            )
        })
        .collect()
}

struct ComparisonSet {
    identity: Value,
    comparisons: Vec<Value>,
}

fn compare(
    baseline: &[Capture],
    candidate: &[Capture],
    noise: Option<f64>,
    diagnostics: bool,
) -> Result<ComparisonSet, String> {
    let before = baseline
        .iter()
        .map(|capture| (capture.scenario.as_str(), &capture.document))
        .collect::<BTreeMap<_, _>>();
    let after = candidate
        .iter()
        .map(|capture| (capture.scenario.as_str(), &capture.document))
        .collect::<BTreeMap<_, _>>();
    if before.keys().ne(after.keys()) {
        return Err("baseline and candidate scenario sets differ".into());
    }
    let toolchain = &identity(&baseline[0].document, "baseline")?["toolchain"];
    if *toolchain != identity(&candidate[0].document, "candidate")?["toolchain"] {
        return Err("baseline/candidate identity mismatch: toolchain".into());
    }
    let mut identities = BTreeMap::new();
    let mut comparisons = Vec::new();
    for (scenario, left) in before {
        let right = after[scenario];
        let baseline_env = identity(left, &format!("baseline:{scenario}"))?;
        let candidate_env = identity(right, &format!("candidate:{scenario}"))?;
        for (field, equal) in [
            (
                "repositoryId",
                left["repositoryId"] == right["repositoryId"],
            ),
            (
                "comparisonKey",
                baseline_env["comparisonKey"] == candidate_env["comparisonKey"],
            ),
        ] {
            if !equal {
                return Err(format!(
                    "baseline/candidate identity mismatch for {scenario}: {field}"
                ));
            }
        }
        identities.insert(scenario, json!({
            "repositoryId": left["repositoryId"], "comparisonKey": baseline_env["comparisonKey"],
            "baselineRepository": baseline_env["repository"], "candidateRepository": candidate_env["repository"],
        }));
        let (before_label, after_label) = if diagnostics {
            ("diagnostics-off", "diagnostics-on")
        } else {
            ("baseline", "candidate")
        };
        let left_samples = sample_map(left, &format!("{before_label}:{scenario}"))?;
        let right_samples = sample_map(right, &format!("{after_label}:{scenario}"))?;
        if left_samples.keys().ne(right_samples.keys()) {
            let prefix = if diagnostics { "diagnostic " } else { "" };
            return Err(format!(
                "{prefix}operation sets differ for scenario: {scenario}"
            ));
        }
        for (operation, left_sample) in left_samples {
            let left = warm(
                left_sample,
                &format!("{before_label}:{scenario}:{operation}"),
            )?;
            let right = warm(
                right_samples[operation],
                &format!("{after_label}:{scenario}:{operation}"),
            )?;
            let left_q = percentiles(&left);
            let right_q = percentiles(&right);
            let delta = left_q
                .iter()
                .map(|(&key, value)| (key, round_ms(right_q[key] - value)))
                .collect::<BTreeMap<_, _>>();
            if diagnostics {
                comparisons.push(json!({
                    "scenario": scenario, "operation": operation,
                    "rawWarmSamplesMs": {"off":left,"on":right},
                    "p50P95Ms": {"off":left_q,"on":right_q}, "overheadMs": delta,
                }));
            } else {
                let (decision, reason) = decision(&delta, noise);
                comparisons.push(json!({
                    "scenario": scenario, "operation": operation,
                    "validWarmSampleCount": {"baseline":left.len(),"candidate":right.len()},
                    "rawWarmSamplesMs": {"baseline":left,"candidate":right},
                    "p50P95Ms": {"baseline":left_q,"candidate":right_q},
                    "deltaMs": delta, "decisionPercentiles":["p50Ms","p95Ms"],
                    "decision": decision, "reason": reason,
                }));
            }
        }
    }
    Ok(ComparisonSet {
        identity: json!({"toolchain":toolchain,"scenarios":identities}),
        comparisons,
    })
}

fn decision(delta: &BTreeMap<&str, f64>, noise: Option<f64>) -> (&'static str, &'static str) {
    let Some(noise) = noise else {
        return ("unknown", "noise_budget_unavailable");
    };
    let values = [delta["p50Ms"], delta["p95Ms"]];
    if values.iter().all(|value| *value <= -noise) {
        ("improved", "both_percentiles_clear_noise_budget")
    } else if values.iter().any(|value| *value > noise) {
        ("regressed", "percentile_exceeds_noise_budget")
    } else {
        ("within_noise", "delta_within_noise_budget")
    }
}

fn build_report(args: &Arguments) -> Result<Value, String> {
    let baseline = read_captures(&args.baseline)?;
    let candidate = read_captures(&args.candidate)?;
    let diagnostics_off = read_captures(&args.diagnostics_off)?;
    let diagnostics_on = read_captures(&args.diagnostics_on)?;
    let ComparisonSet {
        identity,
        comparisons,
    } = compare(&baseline, &candidate, args.noise_budget, false)?;
    let status = if comparisons
        .iter()
        .any(|item| item["decision"] == "regressed")
    {
        "regressed"
    } else if comparisons.iter().any(|item| item["decision"] == "unknown") {
        "unknown"
    } else {
        "compared"
    };
    let overhead = match (diagnostics_off.is_empty(), diagnostics_on.is_empty()) {
        (true, true) => {
            json!({"available":false,"reason":"provide otherwise identical diagnostics=on and diagnostics=off captures separately"})
        }
        (false, false) => json!({
            "available":true,"basis":"paired same-binary diagnostics=off versus diagnostics=on captures",
            "comparisons":compare(&diagnostics_off,&diagnostics_on,None,true)?.comparisons,
        }),
        _ => return Err("diagnostics off and on captures must be provided together".into()),
    };
    let project = |captures: &[Capture], projection: fn(&Value) -> &Value| {
        captures
            .iter()
            .map(|capture| projection(&capture.document).clone())
            .collect::<Vec<_>>()
    };
    let mut scenarios: Vec<_> = baseline.iter().map(|capture| &capture.scenario).collect();
    scenarios.sort_unstable();
    Ok(json!({
        "schemaVersion":1,"kind":"paired-performance-comparison","status":status,
        "validWarmSampleMinimum":MINIMUM_RELEASE_WARM_SAMPLES,"noiseBudgetMs":args.noise_budget,
        "identity":identity,"scenarios":scenarios,"comparisons":comparisons,
        "cacheInvalidationReasons":{
            "baseline":project(&baseline,|v| &v["cacheInvalidationReasons"]),
            "candidate":project(&candidate,|v| &v["cacheInvalidationReasons"]),
        },
        "diagnostics":{
            "baselineModes":project(&baseline,|v| &v["diagnostics"]["mode"]),
            "candidateModes":project(&candidate,|v| &v["diagnostics"]["mode"]),
            "onOffOverhead":overhead,
        },
    }))
}

fn save(path: &Path, report: &Value) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
    fs::write(path, format!("{json}\n")).map_err(|error| format!("{}: {error}", path.display()))
}

fn main() -> ExitCode {
    let values: Vec<_> = env::args_os().skip(1).collect();
    if matches!(values.as_slice(), [argument] if argument == "--help" || argument == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let result = parse(values).and_then(|args| {
        let report = build_report(&args)?;
        Ok((args.output.expect("validated output path"), report))
    });
    let (path, report) = match result {
        Ok(result) => result,
        Err(error) => {
            eprintln!("{USAGE}\n{error}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = save(&path, &report) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    let state = report["status"].as_str().expect("report status");
    let comparisons = report["comparisons"]
        .as_array()
        .expect("report comparisons")
        .len();
    println!(r#"{{"comparisons": {comparisons}, "state": "{state}"}}"#);
    if state == "regressed" {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(samples: usize, adjustment: f64) -> Capture {
        let values = (1..=samples)
            .map(|index| (index as f64 + adjustment).max(0.0))
            .collect::<Vec<_>>();
        Capture {
            scenario: "small-clean".into(),
            document: json!({
                "repositoryId":format!("sha256:{}", "a".repeat(64)),
                "environment":{
                    "comparisonKey":"sha256:env",
                    "toolchain":{"rustcVersion":"fixture"},
                    "repository":{"head":"fixture","dirty":false},
                },
                "samples":[{"name":"status","validWarmSamplesMs":values}],
            }),
        }
    }

    #[test]
    fn rejects_ninety_nine_samples() {
        let outcome = compare(&[capture(99, 0.0)], &[capture(99, 0.0)], Some(1.0), false);
        assert!(
            matches!(outcome, Err(error) if error.contains("insufficient valid warm samples: 99<100"))
        );
    }

    #[test]
    fn compares_one_hundred_samples_and_retains_tail_and_raw_order() {
        let result = compare(
            &[capture(100, 0.0)],
            &[capture(100, -2.0)],
            Some(1.0),
            false,
        )
        .unwrap();
        let item = &result.comparisons[0];
        assert_eq!(
            item["validWarmSampleCount"],
            json!({"baseline":100,"candidate":100})
        );
        assert_eq!(
            item["rawWarmSamplesMs"]["baseline"]
                .as_array()
                .unwrap()
                .len(),
            100
        );
        assert_eq!(item["rawWarmSamplesMs"]["baseline"][0], 1.0);
        assert_eq!(item["rawWarmSamplesMs"]["baseline"][99], 100.0);
        assert_eq!(item["p50P95Ms"]["candidate"]["p50Ms"], 48.0);
        assert_eq!(item["p50P95Ms"]["candidate"]["p99Ms"], 97.0);
        assert_eq!(item["decision"], "improved");
    }

    #[test]
    fn missing_noise_budget_leaves_decision_unknown() {
        let result = compare(&[capture(100, 0.0)], &[capture(100, -2.0)], None, false).unwrap();
        assert_eq!(result.comparisons[0]["decision"], "unknown");
    }

    #[test]
    fn rejects_different_comparison_environments() {
        let mut candidate = capture(100, 0.0);
        candidate.document["environment"]["comparisonKey"] = json!("different");
        let outcome = compare(&[capture(100, 0.0)], &[candidate], Some(1.0), false);
        assert!(matches!(outcome, Err(error) if error.contains("identity mismatch")));
    }

    #[test]
    fn reports_diagnostics_overhead_separately() {
        let result = compare(&[capture(100, 0.0)], &[capture(100, 3.0)], None, true).unwrap();
        assert_eq!(result.comparisons[0]["overheadMs"]["p50Ms"], 3.0);
        assert!(result.comparisons[0].get("decision").is_none());
    }
}
