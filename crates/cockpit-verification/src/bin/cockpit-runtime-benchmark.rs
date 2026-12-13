#![recursion_limit = "256"]
use cockpit_verification::benchmark_stats::{
    MINIMUM_RELEASE_WARM_SAMPLES, release_warm_samples_sufficient, summarize,
};
use cockpit_verification::runtime_benchmark_scenarios::{
    SCENARIO_NAMES, ScenarioFacts, scenario_id, scenario_matrix_entry, unselected_scenario_entry,
};
use serde_json::{Value, json};
use sha2::Digest;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
mod benchmark_io;
#[path = "runtime_benchmark/direct_child_memory.rs"]
mod direct_child_memory;
#[path = "runtime_benchmark/host.rs"]
mod host;
#[path = "runtime_benchmark/measure.rs"]
mod measure;
fn usage() -> String {
    format!(
        "usage: cockpit-runtime-benchmark <runtime-binary> <repo> <output.json> [warm-samples>={MINIMUM_RELEASE_WARM_SAMPLES}] [work-item-id] [budgets.json]\n       cockpit-runtime-benchmark --summarize NAME RAW_JSON [VALID_WARM_JSON]"
    )
}

fn comparable_sha(mut material: Value) -> Result<String> {
    use std::fmt::Write;
    material.sort_all_objects();
    let mut ascii = String::new();
    for c in serde_json::to_string(&material)?.chars() {
        if c < '\u{7f}' {
            ascii.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(ascii, "\\u{unit:04x}")?;
            }
        }
    }
    Ok(format!(
        "sha256:{:x}",
        sha2::Sha256::digest(ascii.as_bytes())
    ))
}

fn cache(r: &Value) -> Value {
    let paths = r["changedPaths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let evidence = paths.iter().any(|s| s.starts_with(".ai/evidence/"));
    let governance = !paths.is_empty()
        && !evidence
        && paths
            .iter()
            .all(|s| s.starts_with(".ai/") || s.starts_with("docs/"));
    json!({"available":false,"reason":"runtime_does_not_expose_cache_invalidation_events","rules":{
        "input_unchanged":"reuse only when command, source identity, governance identity, and evidence binding are unchanged and valid",
        "governance_metadata_only":"recheck authorization and evidence binding; do not reuse an execution node whose binding changed",
        "source_or_command_changed":"invalidate affected execution and verification nodes",
        "evidence_stale_or_invalid":"invalidate the affected evidence node and fail closed before subprocess launch"},
        "observedRepositoryShape":{"dirty":r["dirty"],"changedPathCount":paths.len(),"governanceMetadataOnly":governance,
        "sourceOrCommandChanged":!paths.is_empty()&&!governance&&!evidence,"evidenceStaleOrInvalid":evidence},
        "eventBinding":host::unavailable("capture Runtime internal invalidation events when exposed")})
}

fn budgets(path: Option<&String>) -> Result<Value> {
    let Some(path) = path.filter(|s| !s.is_empty()) else {
        return Ok(json!([]));
    };
    let v: Value = fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| format!("budgets unreadable: {path}"))?;
    let items = v
        .as_array()
        .filter(|a| a.iter().all(Value::is_object))
        .ok_or("budgets must be a JSON array of objects")?;
    if items
        .iter()
        .any(|i| i.get("metric").is_none() || i.get("maxValueMs").is_none())
    {
        return Err(
            "P0 budgets must declare metric and maxValueMs; no elapsed fallback is allowed".into(),
        );
    }
    Ok(v)
}

fn run(args: &[String], repo: &Path, binary: &Path, iterations: usize) -> Result<()> {
    let work = args.get(4).filter(|s| !s.is_empty()).map(String::as_str);
    let scenario =
        env::var("AI_COCKPIT_BENCHMARK_SCENARIO").unwrap_or_else(|_| "current-repository".into());
    let diagnostics = env::var("AI_COCKPIT_BENCHMARK_DIAGNOSTICS")
        .unwrap_or_else(|_| "off".into())
        .trim()
        .to_lowercase();
    if !matches!(diagnostics.as_str(), "on" | "off") {
        return Err("AI_COCKPIT_BENCHMARK_DIAGNOSTICS must be on or off".into());
    }
    let capture = env::var("AI_COCKPIT_BENCHMARK_CAPTURE_DIAGNOSIS").is_ok_and(|s| s.trim() == "1");
    scenario_id(&scenario)?;
    let mut sampler = measure::Sampler {
        runtime: binary,
        repo,
        work_item: work,
        diagnose: capture,
        #[cfg(not(unix))]
        origin: std::time::Instant::now(),
        probes: 0,
        warmups: 0,
        measured: 0,
        diagnoses: 0,
        identity: Value::Null,
        trace: String::new(),
        scenario: &scenario,
    };
    let (version, t0) = sampler.probe(&["--version"], false)?;
    if !version
        .as_str()
        .is_some_and(|v| v.starts_with("ai-cockpit "))
    {
        return Err("runtime binary did not report an ai-cockpit version".into());
    }
    let (inspect, t1) = sampler.probe(&["inspect"], true)?;
    let (status, t2) = sampler.probe(&["status"], true)?;
    let version = &inspect["runtimeVersion"];
    let digest = &inspect["runtimeDigest"];
    let id = &status["repositoryId"];
    if ![digest, id]
        .iter()
        .all(|v| v.as_str().is_some_and(|s| s.starts_with("sha256:")))
    {
        return Err("inspect did not provide runtime/repository identity".into());
    }
    let binary_digest = format!("sha256:{}", host::file_digest(binary)?);
    let trace = format!(
        "{}|{}|{}|{}|{}",
        binary_digest,
        version.as_str().unwrap_or("None"),
        digest.as_str().unwrap_or_default(),
        id.as_str().unwrap_or_default(),
        scenario
    );
    sampler.trace = format!("sha256:{:x}", sha2::Sha256::digest(trace.as_bytes()));
    sampler.identity = json!({"runtime":{"version":version,"digest":digest,"binaryDigest":binary_digest},"repository":{"repositoryId":id}});
    let mut git_calls = 0;
    let repo_info = host::repository(repo, &mut git_calls)?;
    let (os, machine) = host::host();
    let filesystem = host::filesystem(repo, os["system"].as_str().unwrap_or_default());
    let toolchain = host::toolchain();
    let key = if filesystem["available"] == true {
        comparable_sha(
            json!({"system":os["system"],"release":os["release"],"machine":machine["name"],"filesystem":filesystem,"repositoryHead":repo_info["head"],"trackedFileCount":repo_info["trackedFileCount"],"trackedBytes":repo_info["trackedBytes"],"toolchain":toolchain}),
        )?
    } else {
        "unavailable:filesystem_comparison".into()
    };
    let facts = ScenarioFacts {
        dirty: repo_info["dirty"] == true,
        tracked_file_count: repo_info["trackedFileCount"].as_u64().unwrap_or_default() as usize,
        changed_path_count: repo_info["changedPathCount"].as_u64().unwrap_or_default() as usize,
        large_changed_file: repo_info["largeChangedFile"] == true,
        historical_work_item_count: repo_info["historicalWorkItemCount"]
            .as_u64()
            .unwrap_or_default() as usize,
    };
    let mut matrix = Vec::new();
    for name in SCENARIO_NAMES {
        if name == scenario {
            let entry = scenario_matrix_entry(name, facts)?;
            if entry.status != "measured" {
                return Err(format!(
                    "requested scenario is not evidenced by repository facts: {name} ({})",
                    entry.reason
                )
                .into());
            }
            matrix.push(entry);
        } else {
            matrix.push(unselected_scenario_entry(name)?);
        }
    }
    let mut samples = Vec::new();
    for name in ["inspect", "status", "doctor", "observe"] {
        samples.push(sampler.measure(name, &[name], iterations)?.0);
    }
    let mut diag = vec!["diagnose"];
    if let Some(id) = work {
        for (name, argv) in [
            (
                "work-item-status",
                vec!["work-item", "status", "--id", id, "--json"],
            ),
            (
                "work-item-outcome",
                vec!["work-item", "outcome", "--id", id, "--json"],
            ),
            (
                "verification-plan",
                vec![
                    "verify",
                    "--work-item",
                    id,
                    "--plan-only",
                    "--stage",
                    "task",
                ],
            ),
        ] {
            samples.push(sampler.measure(name, &argv, iterations)?.0);
        }
        diag.extend(["--work-item", id]);
    }
    let (batch, last) = sampler.measure("diagnose", &diag, iterations)?;
    samples.push(batch);
    let budgets = budgets(args.get(5))?;
    let scopes = json!({"probeProcesses":sampler.probes,"warmupProcesses":sampler.warmups,"measuredCommandProcesses":sampler.measured,"diagnosisProcesses":sampler.diagnoses});
    let total = sampler.probes + sampler.warmups + sampler.measured + sampler.diagnoses;
    let mut accounting = scopes.clone();
    accounting["totalExternalProcesses"] = json!(total);
    accounting["metadataGitProcesses"] = json!(git_calls);
    accounting["metadataGitScope"] = json!("benchmark metadata collection only");
    let counter = |k: &str| {
        let v = &last["counters"][k];
        if v.is_null() {
            host::unavailable(format!("runtime_diagnosis_counter_unavailable:{k}"))
        } else {
            json!({"available":true,"value":v,"scope":"runtime_internal"})
        }
    };
    let resource = json!({"actualReadBytes":counter("readBytes"),"actualHashedBytes":counter("hashedBytes"),"gitCalls":counter("gitCalls"),
        "runtimeChildProcesses":host::unavailable("runtime_does_not_expose_process_tree"),"peakMemoryBytes":direct_child_memory::peak_for_samples(&samples),
        "processesSpawned":{"available":true,"value":total,"scope":"all benchmark-spawned external CLI processes; metadata Git is separate","byScope":scopes},
        "measuredCommandProcesses":{"available":true,"value":sampler.measured,"scope":"measured command processes only; excludes probes and warmups"},
        "metadataGitProcesses":{"available":true,"value":git_calls,"scope":"benchmark metadata Git subprocesses only; excludes measured commands"}});
    let phase = |names: &[&str]| measure::phase(&last, names);
    let mut doc = json!({"schemaVersion":2,"traceSchemaVersion":2,"traceId":sampler.trace,"scenarioId":scenario,"runtimeVersion":version,"runtimeDigest":digest,"repositoryId":id,
        "binaryDigest":binary_digest,"capturedAt":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,true),"source":"explicit-external-binary",
        "measurementModel":{"firstMeasurement":"first measured independent CLI process after Runtime identity probes; not true cold cache","warmMeasurement":"independent CLI processes after one OS-cache warmup process",
            "warmupCount":1,"validWarmSampleMinimum":MINIMUM_RELEASE_WARM_SAMPLES,"residentMcp":{"status":"not_measured","reason":"harness invokes the external CLI and has no resident MCP transport"}},
        "preMeasurementProbeCount":sampler.probes,"preMeasurementProbes":[{"name":"runtime-version","kind":"runtime_identity","elapsedMs":t0},{"name":"inspect","kind":"runtime_identity","elapsedMs":t1},{"name":"status","kind":"repository_identity","elapsedMs":t2}],
        "environment":{"comparisonKey":key,"os":os,"machine":machine,"filesystem":filesystem,"toolchain":toolchain,"repository":repo_info,"dataScale":{"trackedFileCount":repo_info["trackedFileCount"],"trackedBytes":repo_info["trackedBytes"]}},
        "phaseMetrics":{"runtimeIdentityResolution":phase(&["identity"]),"processStartupAndRuntimeIdentity":host::unavailable("external_process_startup_is_measured_by_e2e_wall_clock"),"gitSnapshot":phase(&["git_snapshot"]),
            "fileReadHashParse":phase(&["read_hash","parse"]),"evidenceAndGovernance":phase(&["governance"]),"schedulingSubprocessCapture":host::unavailable("runtime_does_not_expose_internal_process_timing"),"outcomeProjectionSerialization":phase(&["projection_serialization"])},
        "resourceMetrics":resource,"processAccounting":accounting,"diagnostics":{"mode":diagnostics,"captureEnabled":capture,
            "binding":"each measurement record carries a same-sample diagnosisBinding; when capture is enabled the diagnosis is sequential and its elapsed cost is retained",
            "internalCounters":if capture{"captured_after_each_sample"}else{"unavailable:enable_AI_COCKPIT_BENCHMARK_CAPTURE_DIAGNOSIS"},
            "onOffOverhead":host::unavailable("pair an otherwise identical diagnostics=on and diagnostics=off capture; this run does not infer the delta")},
        "cacheInvalidationReasons":cache(&repo_info),"scenario":scenario,"scenarioMatrix":matrix,"requestedWarmMeasurements":iterations,"samples":samples,"budgets":budgets});
    doc.sort_all_objects();
    host::atomic_report(Path::new(&args[2]), &doc, 0o600)
}

fn diagnostic_summary(args: &[String]) -> Result<()> {
    let raw: Vec<f64> = serde_json::from_str(&args[1])?;
    let valid = args
        .get(2)
        .map(|s| serde_json::from_str::<Vec<f64>>(s))
        .transpose()?;
    let report = summarize(&args[0], &raw, valid.as_deref(), false)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--summarize") {
        if !(3..=4).contains(&args.len()) {
            eprintln!("{}", usage());
            return ExitCode::from(2);
        }
        return match diagnostic_summary(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if args.first().is_some_and(|s| s == "-h" || s == "--help") {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }
    if !(3..=6).contains(&args.len()) {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    }
    let binary = PathBuf::from(&args[0]);
    let repo = PathBuf::from(&args[1]);
    let executable = binary.symlink_metadata().is_ok_and(|m| {
        #[cfg(unix)]
        {
            use rustix::fs::{Access, AtFlags, CWD, accessat};
            m.is_file() && accessat(CWD, &binary, Access::EXEC_OK, AtFlags::EACCESS).is_ok()
        }
        #[cfg(not(unix))]
        {
            m.is_file()
        }
    });
    if !executable {
        eprintln!("runtime binary must be an executable regular file (no symlink)");
        return ExitCode::FAILURE;
    }
    if !repo.is_dir() {
        eprintln!("repository directory does not exist");
        return ExitCode::FAILURE;
    }
    let iterations = if let Some(count) = args.get(3).filter(|s| !s.is_empty()) {
        let Ok(iterations) = count.parse::<usize>() else {
            eprintln!("iterations must be a positive integer");
            return ExitCode::from(2);
        };
        if count.starts_with('0') || !count.bytes().all(|b| b.is_ascii_digit()) {
            eprintln!("iterations must be a positive integer");
            return ExitCode::from(2);
        }
        iterations
    } else {
        MINIMUM_RELEASE_WARM_SAMPLES
    };
    if !release_warm_samples_sufficient(iterations) {
        eprintln!("warm sample count must be at least {MINIMUM_RELEASE_WARM_SAMPLES}");
        return ExitCode::from(2);
    }
    let result = (|| -> Result<()> {
        let binary = binary.canonicalize()?;
        let repo = repo.canonicalize()?;
        if binary.starts_with(&repo) {
            return Err(
                "source/runtime binary inside the measured repository is not accepted".into(),
            );
        }
        run(&args, &repo, &binary, iterations)
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnosis_preserves_intervals_and_unavailable_phases() {
        let value = json!({"phases":[{"name":"parse","startNs":2,"endNs":8,"elapsedNs":6,"measurement":"wall","parent":"load"},{"name":"read_hash","startNs":5,"endNs":10,"elapsedNs":5,"measurement":"wall","parent":"load"}]});
        let result = measure::phase(&value, &["read_hash", "parse"]);
        assert_eq!(result["elapsedNs"], 11);
        assert_eq!(result["overlap"]["status"], "detected");
        assert_eq!(result["parentIds"], json!(["load"]));
        assert_eq!(
            measure::phase(&value, &["identity"]),
            host::unavailable("runtime_diagnosis_phase_missing")
        );
    }
    #[cfg(unix)]
    #[test]
    fn bounded_runtime_capture_expires_without_waiting_for_the_workload() {
        let start = std::time::Instant::now();
        let error = host::capture(
            Command::new("sleep").arg("10"),
            std::time::Duration::from_millis(40),
        )
        .unwrap_err();
        assert_eq!(host::exception(&error), "TimeoutExpired");
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
    #[test]
    fn budget_requires_an_explicit_metric() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("budgets.json");
        fs::write(&path, br#"[{"maxValueMs":17}]"#).unwrap();
        let name = path.display().to_string();
        assert_eq!(
            budgets(Some(&name)).unwrap_err().to_string(),
            "P0 budgets must declare metric and maxValueMs; no elapsed fallback is allowed"
        );
    }
}
