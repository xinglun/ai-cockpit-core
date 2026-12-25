use super::{
    REQUIRED_FIELDS, python_integer, python_json_equal, python_json_quote, python_string,
    valid_digest,
};
use cockpit_verification::benchmark_stats::{
    MINIMUM_RELEASE_WARM_SAMPLES, WARM_PERCENTILES, WARM_QUANTILE_METHOD, WarmPercentile,
    insufficient_samples_reason, nearest_rank_index, release_warm_samples_sufficient,
};
use cockpit_verification::runtime_benchmark_scenarios::{
    SCENARIO_NAMES, ScenarioFacts, scenario_matrix_entry, unselected_scenario_entry,
};
use serde_json::Value;
use std::{cmp::Ordering, collections::BTreeMap};

const PHASES: [&str; 6] = [
    "processStartupAndRuntimeIdentity",
    "gitSnapshot",
    "fileReadHashParse",
    "evidenceAndGovernance",
    "schedulingSubprocessCapture",
    "outcomeProjectionSerialization",
];
const RESOURCES: [&str; 6] = [
    "actualReadBytes",
    "actualHashedBytes",
    "gitCalls",
    "runtimeChildProcesses",
    "peakMemoryBytes",
    "processesSpawned",
];

pub(super) fn compare(baseline: &Value, candidate: &Value) -> Result<(String, u8), String> {
    let schema = &baseline["schemaVersion"];
    if !python_json_equal(schema, &candidate["schemaVersion"]) {
        return Err("schemaVersion mismatch between baseline and candidate".into());
    }
    let schema = if python_json_equal(schema, &Value::from(1)) {
        1
    } else if python_json_equal(schema, &Value::from(2)) {
        2
    } else {
        return Err("unsupported schemaVersion".into());
    };
    validate_identity(baseline, "baseline")?;
    validate_identity(candidate, "candidate")?;
    if schema == 1 {
        return compare_legacy(baseline, candidate);
    }
    let mut failures = Vec::new();
    let baseline_samples = validate_record(baseline, "baseline", &mut failures)?;
    let candidate_samples = validate_record(candidate, "candidate", &mut failures)?;
    for (field, reason) in [
        ("repositoryId", "repository_identity_mismatch"),
        ("scenario", "scenario_mismatch"),
        ("scenarioMatrix", "scenario_matrix_mismatch"),
    ] {
        require(
            equal(&baseline[field], &candidate[field]),
            &mut failures,
            || reason.into(),
        );
    }
    validate_environment_pair(
        &baseline["environment"],
        &candidate["environment"],
        &mut failures,
    );
    require(
        equal(&baseline["budgets"], &candidate["budgets"]),
        &mut failures,
        || "budget_contract_mismatch".into(),
    );
    let budgets = baseline["budgets"].as_array();
    for budget in budgets.into_iter().flatten() {
        validate_budget(budget, &baseline_samples, &candidate_samples, &mut failures);
    }
    Ok(report(schema, budgets.map_or(0, Vec::len), &failures))
}

fn report(schema: u8, budgets: usize, failures: &[String]) -> (String, u8) {
    if failures.is_empty() {
        (
            format!(r#"{{"budgets": {budgets}, "schemaVersion": {schema}, "state": "passed"}}"#),
            0,
        )
    } else {
        let failures = failures
            .iter()
            .map(|s| python_json_quote(s))
            .collect::<Vec<_>>()
            .join(", ");
        (
            format!(r#"{{"failures": [{failures}], "state": "failed"}}"#),
            1,
        )
    }
}

fn validate_identity(value: &Value, label: &str) -> Result<(), String> {
    let missing = REQUIRED_FIELDS
        .into_iter()
        .filter(|field| value.get(field).is_none())
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "{label} missing required fields: {}",
            missing.join(", ")
        ));
    }
    for field in ["runtimeDigest", "repositoryId"] {
        if !valid_digest(&value[field]) {
            return Err(format!("{label} has invalid {field}"));
        }
    }
    if !nonempty(&value["runtimeVersion"]) {
        return Err(format!("{label} has invalid runtimeVersion"));
    }
    Ok(())
}

fn sample_map<'a>(record: &'a Value, label: &str) -> Result<BTreeMap<&'a str, &'a Value>, String> {
    let samples = record["samples"]
        .as_array()
        .filter(|samples| !samples.is_empty())
        .ok_or_else(|| format!("{label} samples must be a non-empty array"))?;
    let mut result = BTreeMap::new();
    for sample in samples {
        let name = sample["name"]
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| format!("{label} has malformed sample"))?;
        if result.insert(name, sample).is_some() {
            return Err(format!("{label} has duplicate sample: {name}"));
        }
    }
    Ok(result)
}

fn compare_legacy(baseline: &Value, candidate: &Value) -> Result<(String, u8), String> {
    for field in ["runtimeVersion", "runtimeDigest", "repositoryId"] {
        if !equal(&baseline[field], &candidate[field]) {
            return Err(format!("identity mismatch for {field}"));
        }
    }
    let samples = sample_map(candidate, "candidate")?;
    let budgets = baseline["budgets"]
        .as_array()
        .ok_or("baseline budgets must be an array")?;
    let mut failures = Vec::new();
    for budget in budgets {
        let name = python_string(&budget["name"]);
        let Some(sample) = budget["name"].as_str().and_then(|key| samples.get(key)) else {
            failures.push(format!("sample_missing:{name}"));
            continue;
        };
        match (
            python_integer(&sample["elapsedMs"]),
            python_integer(&sample["iterations"]),
            python_integer(&budget["maxElapsedMs"]),
        ) {
            (Some(_), Some(iterations), Some(_)) if iterations <= 0 => {
                failures.push(format!("iterations_zero:{name}"))
            }
            (Some(elapsed), Some(_), Some(limit)) if elapsed > limit => {
                failures.push(format!("budget_exceeded:{name}:{elapsed}>{limit}"))
            }
            (Some(_), Some(_), Some(_)) => {}
            _ => failures.push(format!("sample_malformed:{name}")),
        }
    }
    Ok(report(1, budgets.len(), &failures))
}

fn require(condition: bool, failures: &mut Vec<String>, reason: impl FnOnce() -> String) {
    if !condition {
        failures.push(reason());
    }
}

fn nonempty(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn count(value: &Value) -> Option<usize> {
    python_integer(value).and_then(|n| usize::try_from(n).ok())
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_bool().map(|b| f64::from(u8::from(b))))
}

fn equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| equal(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, left)| right.get(key).is_some_and(|right| equal(left, right)))
        }
        (Value::Number(_) | Value::Bool(_), Value::Number(_) | Value::Bool(_)) => {
            numeric_order(left, right) == Some(Ordering::Equal)
        }
        _ => left == right,
    }
}

fn numeric_order(left: &Value, right: &Value) -> Option<Ordering> {
    fn integer_float(integer: i128, float: f64) -> Option<Ordering> {
        match integer.cmp(&(float as i128)) {
            Ordering::Equal => 0.0_f64.partial_cmp(&float.fract()),
            order => Some(order),
        }
    }
    match (python_integer(left), python_integer(right)) {
        (Some(left), Some(right)) => Some(left.cmp(&right)),
        (Some(left), None) => integer_float(left, number(right)?),
        (None, Some(right)) => integer_float(right, number(left)?).map(Ordering::reverse),
        (None, None) => number(left)?.partial_cmp(&number(right)?),
    }
}

fn metric(value: &Value, label: &str, failures: &mut Vec<String>) {
    let code = match value["available"].as_bool() {
        Some(true) if !number(&value["value"]).is_some_and(|n| n >= 0.0) => "metric_value_missing",
        Some(false) if !nonempty(&value["reason"]) => "metric_unavailable_reason_missing",
        None => "metric_malformed",
        _ => return,
    };
    failures.push(format!("{code}:{label}"));
}

fn metric_group(
    value: &Value,
    group: &str,
    singular: &str,
    names: &[&str],
    label: &str,
    failures: &mut Vec<String>,
) {
    if !value.is_object() {
        failures.push(format!("{group}_missing:{label}"));
        return;
    }
    for name in names {
        if let Some(record) = value.get(name) {
            metric(record, &format!("{label}:{name}"), failures);
        } else {
            failures.push(format!("{singular}_missing:{label}:{name}"));
        }
    }
}

fn validate_record<'a>(
    value: &'a Value,
    label: &str,
    failures: &mut Vec<String>,
) -> Result<BTreeMap<&'a str, &'a Value>, String> {
    for field in [
        "capturedAt",
        "source",
        "binaryDigest",
        "measurementModel",
        "preMeasurementProbeCount",
        "environment",
        "phaseMetrics",
        "resourceMetrics",
        "cacheInvalidationReasons",
        "scenario",
        "scenarioMatrix",
        "preMeasurementProbes",
    ] {
        require(value.get(field).is_some(), failures, || {
            format!("field_missing:{label}:{field}")
        });
    }
    if let Some(digest) = value.get("binaryDigest") {
        require(valid_digest(digest), failures, || {
            format!("invalid_binaryDigest:{label}")
        });
    }
    let model = &value["measurementModel"];
    if model.is_object() {
        for field in ["firstMeasurement", "warmMeasurement"] {
            require(nonempty(&model[field]), failures, || {
                format!("measurement_model_field_missing:{label}:{field}")
            });
        }
        require(count(&model["warmupCount"]).is_some(), failures, || {
            format!("warmup_count_invalid:{label}")
        });
        match model["residentMcp"]["status"].as_str() {
            Some("measured") => {}
            Some("not_measured") => {
                require(model["residentMcp"]["reason"].is_string(), failures, || {
                    format!("resident_mcp_reason_missing:{label}")
                })
            }
            _ => failures.push(format!("resident_mcp_boundary_missing:{label}")),
        }
    } else {
        failures.push(format!("measurement_model_missing:{label}"));
    }
    let actual = count(&value["preMeasurementProbeCount"]);
    require(actual.is_some(), failures, || {
        format!("pre_measurement_probe_count_invalid:{label}")
    });
    require(
        value["preMeasurementProbes"]
            .as_array()
            .is_some_and(|v| Some(v.len()) == actual),
        failures,
        || format!("pre_measurement_probes_mismatch:{label}"),
    );

    validate_environment(&value["environment"], label, failures);
    metric_group(
        &value["phaseMetrics"],
        "phase_metrics",
        "phase_metric",
        &PHASES,
        label,
        failures,
    );
    metric_group(
        &value["resourceMetrics"],
        "resource_metrics",
        "resource_metric",
        &RESOURCES,
        label,
        failures,
    );
    validate_matrix(value, label, failures);
    metric(
        &value["cacheInvalidationReasons"],
        &format!("{label}:cacheInvalidationReasons"),
        failures,
    );
    let samples = sample_map(value, label)?;
    for sample in value["samples"].as_array().into_iter().flatten() {
        let sample_label = format!("{label}:{}", python_string(&sample["name"]));
        validate_sample(sample, &sample_label, failures);
        if model.is_object() {
            require(
                equal(&sample["warmupCount"], &model["warmupCount"]),
                failures,
                || format!("warmup_count_binding_mismatch:{sample_label}"),
            );
        }
    }
    require(
        value["budgets"].as_array().is_some_and(|v| !v.is_empty()),
        failures,
        || format!("budgets_missing:{label}"),
    );
    if number(&value["traceSchemaVersion"]).is_some_and(|schema| schema >= 2.0) {
        validate_trace(value, label, failures);
    } else if value.get("traceSchemaVersion").is_some()
        && number(&value["traceSchemaVersion"]).is_none()
    {
        return Err(format!("invalid traceSchemaVersion:{label}"));
    }
    Ok(samples)
}

fn validate_environment(environment: &Value, label: &str, failures: &mut Vec<String>) {
    if !nonempty(&environment["comparisonKey"]) {
        failures.push(format!("environment_comparison_key_missing:{label}"));
        return;
    }
    for field in ["os", "machine", "filesystem", "repository", "dataScale"] {
        require(environment.get(field).is_some(), failures, || {
            format!("environment_field_missing:{label}:{field}")
        });
    }
    let repo = &environment["repository"];
    if repo.is_object() {
        for field in [
            "dirty",
            "trackedFileCount",
            "changedPathCount",
            "largeChangedFile",
            "historicalWorkItemCount",
        ] {
            require(repo.get(field).is_some(), failures, || {
                format!("scenario_fact_missing:{label}:{field}")
            });
        }
        for (field, valid) in [
            ("dirty", repo["dirty"].is_boolean()),
            (
                "trackedFileCount",
                count(&repo["trackedFileCount"]).is_some(),
            ),
            (
                "changedPathCount",
                count(&repo["changedPathCount"]).is_some(),
            ),
            (
                "historicalWorkItemCount",
                count(&repo["historicalWorkItemCount"]).is_some(),
            ),
            ("largeChangedFile", repo["largeChangedFile"].is_boolean()),
        ] {
            require(valid, failures, || {
                format!("scenario_fact_invalid:{label}:{field}")
            });
        }
    } else {
        failures.push(format!("environment_repository_missing:{label}"));
    }
    require(environment["dataScale"].is_object(), failures, || {
        format!("environment_data_scale_missing:{label}")
    });
}

fn scenario_facts(repo: &Value) -> Option<ScenarioFacts> {
    Some(ScenarioFacts {
        dirty: repo["dirty"].as_bool()?,
        tracked_file_count: count(&repo["trackedFileCount"])?,
        changed_path_count: count(&repo["changedPathCount"])?,
        large_changed_file: repo["largeChangedFile"].as_bool()?,
        historical_work_item_count: count(&repo["historicalWorkItemCount"])?,
    })
}

fn validate_matrix(value: &Value, label: &str, failures: &mut Vec<String>) {
    let Some(matrix) = value["scenarioMatrix"].as_array().filter(|v| !v.is_empty()) else {
        failures.push(format!("scenario_matrix_missing:{label}"));
        return;
    };
    let mut entries = Vec::new();
    for entry in matrix {
        if let Some(name) = entry["name"].as_str() {
            if let Some((_, current)) = entries.iter_mut().find(|(key, _)| *key == name) {
                failures.push(format!("scenario_matrix_duplicate:{label}:{name}"));
                *current = entry;
            } else {
                entries.push((name, entry));
            }
        } else {
            failures.push(format!("scenario_matrix_entry_malformed:{label}"));
        }
    }
    require(
        entries.len() == SCENARIO_NAMES.len()
            && entries
                .iter()
                .all(|(name, _)| SCENARIO_NAMES.contains(name)),
        failures,
        || format!("scenario_matrix_names_mismatch:{label}"),
    );
    let Some(scenario) = value["scenario"]
        .as_str()
        .filter(|s| SCENARIO_NAMES.contains(s))
    else {
        failures.push(format!("scenario_invalid:{label}"));
        return;
    };
    let repo = &value["environment"]["repository"];
    if !repo.is_object() {
        return;
    }
    let expected = scenario_facts(repo)
        .and_then(|facts| scenario_matrix_entry(scenario, facts).ok())
        .and_then(|entry| serde_json::to_value(entry).ok());
    require(
        expected.as_ref()
            == entries
                .iter()
                .find(|(name, _)| *name == scenario)
                .map(|(_, entry)| *entry)
            && expected.is_some(),
        failures,
        || format!("scenario_fact_mismatch:{label}:{scenario}"),
    );
    for (name, entry) in entries {
        if name != scenario {
            let expected = unselected_scenario_entry(name)
                .ok()
                .and_then(|entry| serde_json::to_value(entry).ok());
            require(expected.as_ref() == Some(entry), failures, || {
                format!("unselected_scenario_mismatch:{label}:{name}")
            });
        }
    }
}

fn validate_sample(sample: &Value, label: &str, failures: &mut Vec<String>) {
    let raw = sample["rawSamplesMs"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    require(!raw.is_empty(), failures, || {
        format!("raw_samples_missing:{label}")
    });
    require(raw.iter().all(valid_time), failures, || {
        format!("raw_samples_malformed:{label}")
    });
    require(
        count(&sample["sampleCount"]) == Some(raw.len()),
        failures,
        || format!("sample_count_mismatch:{label}"),
    );
    if let Some(first) = raw.first() {
        require(
            equal(first, &sample["firstMeasurementMs"]),
            failures,
            || format!("first_measurement_mismatch:{label}"),
        );
    }
    let expected_warm = raw.get(1..).unwrap_or(&[]);
    let warm = match sample["warmSamplesMs"].as_array() {
        Some(warm)
            if warm.len() == expected_warm.len()
                && warm.iter().zip(expected_warm).all(|(l, r)| equal(l, r)) =>
        {
            warm.as_slice()
        }
        _ => {
            failures.push(format!("warm_group_mismatch:{label}"));
            &[]
        }
    };
    let warm_record = &sample["warm"];
    require(warm_record.is_object(), failures, || {
        format!("warm_record_missing:{label}")
    });
    require(
        equal(&warm_record["sampleCount"], &Value::from(warm.len())),
        failures,
        || format!("warm_sample_count_mismatch:{label}"),
    );
    require(
        warm_record["quantileMethod"] == WARM_QUANTILE_METHOD,
        failures,
        || format!("quantile_method_mismatch:{label}"),
    );

    let warmups = sample["warmupSamplesMs"].as_array();
    let warmup_count = count(&sample["warmupCount"]);
    require(warmup_count.is_some(), failures, || {
        format!("warmup_count_invalid:{label}")
    });
    require(
        warmups.is_some_and(|v| Some(v.len()) == warmup_count),
        failures,
        || format!("warmup_samples_mismatch:{label}"),
    );
    require(
        warmups.into_iter().flatten().all(valid_time),
        failures,
        || format!("warmup_samples_malformed:{label}"),
    );

    let reliable = &warm_record["reliable"];
    let reasons = &warm_record["unavailableReason"];
    let reliability_exists = reliable.is_object() && reasons.is_object();
    require(reliability_exists, failures, || {
        format!("reliability_record_missing:{label}")
    });
    let expected_reliable = release_warm_samples_sufficient(warm.len());
    let mut sortable: Vec<_> = warm.iter().filter(|value| valid_time(value)).collect();
    sortable.sort_by(|left, right| numeric_order(left, right).unwrap_or(Ordering::Equal));
    for WarmPercentile {
        label: percentile,
        millis_field: field,
        rank,
        ..
    } in WARM_PERCENTILES
    {
        let actual = &warm_record[field];
        require(
            reliability_exists && reliable[percentile].as_bool() == Some(expected_reliable),
            failures,
            || format!("reliability_mismatch:{label}:warm.{field}"),
        );
        if expected_reliable {
            let expected =
                nearest_rank_index(warm.len(), rank).and_then(|index| sortable.get(index));
            require(expected.is_some_and(|n| equal(n, actual)), failures, || {
                format!("percentile_mismatch:{label}:warm.{field}")
            });
            require(number(actual).is_some(), failures, || {
                format!("percentile_value_missing:{label}:warm.{field}")
            });
        } else {
            require(actual.is_null(), failures, || {
                format!("unreliable_percentile_value_present:{label}:warm.{field}")
            });
            let reason = insufficient_samples_reason(warm.len(), MINIMUM_RELEASE_WARM_SAMPLES);
            require(
                reliability_exists && reasons[percentile] == reason,
                failures,
                || format!("unreliable_percentile_reason_mismatch:{label}:warm.{field}"),
            );
        }
    }
}

fn valid_time(value: &Value) -> bool {
    number(value).is_some_and(|n| n.is_finite() && n >= 0.0)
}

fn validate_trace(value: &Value, label: &str, failures: &mut Vec<String>) {
    let diagnostics = &value["diagnostics"];
    if diagnostics.is_object() {
        require(
            matches!(diagnostics["mode"].as_str(), Some("on" | "off")),
            failures,
            || format!("diagnostics_mode_invalid:{label}"),
        );
        require(diagnostics["captureEnabled"].is_boolean(), failures, || {
            format!("diagnostics_capture_flag_missing:{label}")
        });
        let overhead = &diagnostics["onOffOverhead"];
        match overhead["available"].as_bool() {
            None => failures.push(format!("diagnostics_overhead_missing:{label}")),
            Some(false) => require(overhead["reason"].is_string(), failures, || {
                format!("diagnostics_overhead_reason_missing:{label}")
            }),
            Some(true) => {}
        }
    } else {
        failures.push(format!("diagnostics_missing:{label}"));
    }
    for sample in value["samples"].as_array().into_iter().flatten() {
        let Some(records) = sample["measurementRecords"]
            .as_array()
            .filter(|v| !v.is_empty())
        else {
            failures.push(format!(
                "measurement_records_missing:{label}:{}",
                python_string(&sample["name"])
            ));
            continue;
        };
        for record in records {
            if !record.is_object() {
                failures.push(format!("measurement_record_malformed:{label}"));
                continue;
            }
            let phase = &record["phase"];
            require(
                python_integer(&phase["startNs"])
                    .zip(python_integer(&phase["endNs"]))
                    .is_some_and(|(start, end)| end >= start),
                failures,
                || format!("measurement_phase_boundary_invalid:{label}"),
            );
            require(
                record["boundaryCounters"]["available"].as_bool() == Some(true),
                failures,
                || format!("measurement_boundary_counters_missing:{label}"),
            );
            let binding = &record["diagnosisBinding"];
            if !binding.is_object() {
                failures.push(format!("measurement_diagnosis_binding_missing:{label}"));
            } else if binding["available"].as_bool() == Some(false) {
                require(binding["reason"].is_string(), failures, || {
                    format!("measurement_diagnosis_reason_missing:{label}")
                });
            }
        }
    }
}

fn validate_environment_pair(baseline: &Value, candidate: &Value, failures: &mut Vec<String>) {
    if !baseline.is_object() || !candidate.is_object() {
        return;
    }
    require(
        equal(&baseline["comparisonKey"], &candidate["comparisonKey"]),
        failures,
        || "environment_incomparable".into(),
    );
    for (label, env) in [("baseline", baseline), ("candidate", candidate)] {
        if env["comparisonKey"]
            .as_str()
            .is_some_and(|key| key.starts_with("unavailable:"))
        {
            failures.push(format!("environment_comparison_key_unavailable:{label}"));
        }
        if env["filesystem"]["available"].as_bool() == Some(false) {
            failures.push(format!("environment_filesystem_unknown:{label}"));
        }
    }
    let (left, right) = (&baseline["repository"], &candidate["repository"]);
    if left.is_object() && right.is_object() {
        require(equal(&left["head"], &right["head"]), failures, || {
            "repository_snapshot_mismatch".into()
        });
    }
    let (left, right) = (&baseline["toolchain"], &candidate["toolchain"]);
    if left.is_null() != right.is_null() {
        failures.push("toolchain_identity_missing".into());
    } else if !equal(left, right) {
        failures.push("toolchain_mismatch".into());
    }
}

fn validate_budget(
    budget: &Value,
    baseline: &BTreeMap<&str, &Value>,
    candidate: &BTreeMap<&str, &Value>,
    failures: &mut Vec<String>,
) {
    if !budget.is_object() {
        failures.push("budget_malformed".into());
        return;
    }
    let name = python_string(&budget["name"]);
    let field = budget["metric"]
        .as_str()
        .and_then(|metric| metric.strip_prefix("warm."));
    let percentile = WARM_PERCENTILES
        .into_iter()
        .find(|p| field == Some(p.millis_field));
    require(percentile.is_some(), failures, || {
        format!("budget_metric_invalid:{name}")
    });
    let limit = &budget["maxValueMs"];
    require(valid_time(limit), failures, || {
        format!("budget_limit_invalid:{name}")
    });
    for (label, samples) in [("baseline", baseline), ("candidate", candidate)] {
        let Some(sample) = budget["name"].as_str().and_then(|key| samples.get(key)) else {
            failures.push(format!("sample_missing:{label}:{name}"));
            continue;
        };
        let Some(WarmPercentile {
            label: percentile,
            millis_field: field,
            ..
        }) = percentile
        else {
            continue;
        };
        let warm = &sample["warm"];
        if warm["reliable"][percentile].as_bool() != Some(true) {
            failures.push(format!("metric_unreliable:{label}:{name}:warm.{field}"));
        } else if number(&warm[field]).is_some() {
            if label == "candidate" && numeric_order(&warm[field], limit) == Some(Ordering::Greater)
            {
                failures.push(format!(
                    "budget_exceeded:{name}:{}>{}",
                    python_string(&warm[field]),
                    python_string(&budget["maxValueMs"])
                ));
            }
        } else {
            failures.push(format!("metric_value_missing:{label}:{name}:warm.{field}"));
        }
    }
}
