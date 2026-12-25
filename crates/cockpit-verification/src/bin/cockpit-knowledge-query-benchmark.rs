use cockpit_verification::benchmark_stats::{
    MINIMUM_RELEASE_WARM_SAMPLES, WARM_PERCENTILES, WARM_QUANTILE_METHOD, WarmPercentile,
    insufficient_samples_reason, nearest_rank,
};
use serde_json::{Value, json};
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn round(value: f64) -> f64 {
    (value * 1000.0).round_ties_even() / 1000.0
}

fn metric(payload: &Value, field: &str) -> Result<f64> {
    payload[field]
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(round)
        .ok_or_else(|| format!("{field} must be finite and non-negative").into())
}

fn measurement(payload: &Value, elapsed: f64, resources: Value, phase: &str) -> Result<Value> {
    let materialization = payload["projection"]["materialization"]
        .as_str()
        .filter(|value| matches!(*value, "created" | "rebuilt" | "reused"))
        .ok_or("CLI payload has an invalid projection materialization")?;
    let metrics = &payload["metrics"]["knowledgeQuery"];
    if !metrics.is_object() {
        return Err("CLI payload does not contain knowledge query metrics".into());
    }
    let projection = metric(metrics, "projectionMs")?;
    let candidate_count = metrics["candidateRecordAccessCount"]
        .as_u64()
        .ok_or("candidateRecordAccessCount must be a non-negative integer")?;
    let mut record = json!({
        "phase": phase,
        "elapsedMs": round(elapsed),
        "projectionMaterialization": materialization,
        "projectionMs": projection,
        "queryMs": metric(metrics, "queryMs")?,
        "candidateRecordAccessCount": candidate_count,
        "resourceUsage": resources,
        "cacheValidationMs": (materialization == "reused").then_some(projection),
    });
    if materialization != "reused" {
        record["cacheValidationUnavailableReason"] = json!("projection_not_reused");
    }
    Ok(record)
}

fn resources(text: &str) -> Value {
    let mut rss = None;
    let mut read = None;
    for line in text.lines() {
        let line = line.to_ascii_lowercase();
        let value = line
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .split(|c: char| !c.is_ascii_digit() && c != ',')
            .next()
            .and_then(|digits| digits.replace(',', "").parse::<u64>().ok());
        let Some(value) = value else { continue };
        if line.contains("maximum resident set size") {
            rss = if line.contains("kbytes") || line.contains("kb") {
                value.checked_mul(1024)
            } else {
                Some(value)
            };
        } else if line.contains("bytes read") {
            read = Some(value);
        } else if line.contains("file system inputs") {
            read = value.checked_mul(512);
        }
    }
    let reason = if text.trim().is_empty() {
        "host_does_not_expose_resource_metrics"
    } else {
        "resource_metric_not_found_in_host_output"
    };
    let report = |value: Option<u64>| {
        value.map_or_else(
            || json!({"available": false, "reason": reason}),
            |value: u64| json!({"available": true, "value": value}),
        )
    };
    json!({"rssBytes": report(rss), "readBytes": report(read)})
}

fn percentiles(values: &[f64], empty_reason: &str) -> Value {
    if values.is_empty() {
        let mut report = json!({"unavailableReason": {"all": empty_reason}});
        for percentile in WARM_PERCENTILES {
            report[percentile.millis_field] = Value::Null;
        }
        return report;
    }
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    let count = ordered.len();
    let mut report = json!({
        "sampleCount": count, "validSampleCount": count, "minimumValidSampleCount": MINIMUM_RELEASE_WARM_SAMPLES,
        "quantileMethod": WARM_QUANTILE_METHOD,
        "reliable": {}, "unavailableReason": {},
    });
    for WarmPercentile {
        label,
        millis_field,
        rank,
        descriptive_minimum,
    } in WARM_PERCENTILES
    {
        let reliable = count >= descriptive_minimum;
        report["reliable"][label] = json!(reliable);
        report[millis_field] = json!(reliable.then(|| nearest_rank(&ordered, rank)));
        if !reliable {
            report["unavailableReason"][label] =
                json!(insufficient_samples_reason(count, descriptive_minimum));
        }
    }
    report
}

fn phase_values(samples: &[Value], phase: &str, key: &str) -> Vec<f64> {
    samples
        .iter()
        .filter(|sample| sample["phase"] == phase)
        .filter_map(|sample| sample[key].as_f64())
        .collect()
}

fn phase_summary(samples: &[Value], phase: &str) -> Value {
    let values = phase_values(samples, phase, "elapsedMs");
    let counts: Vec<u64> = samples
        .iter()
        .filter(|sample| sample["phase"] == phase)
        .filter_map(|sample| sample["candidateRecordAccessCount"].as_u64())
        .collect();
    let mut report = json!({"sampleCount": values.len(), "rawElapsedMs": values,
                           "percentiles": percentiles(&values, "no_samples")});
    if !counts.is_empty() {
        report["candidateRecordAccess"] = json!({
            "raw": counts, "min": counts.iter().min(), "max": counts.iter().max(),
            "average": round(counts.iter().map(|&count| count as f64).sum::<f64>() / counts.len() as f64),
        });
    }
    report
}

fn metric_summary(samples: &[Value], key: &str) -> Value {
    let phase = |name| {
        let values = phase_values(samples, name, key);
        json!({"sampleCount": values.len(), "rawMs": values,
               "percentiles": percentiles(&values, "no_reused_projection_samples")})
    };
    json!({"cold": phase("cold"), "warm": phase("warm")})
}

fn summarize(samples: &[Value]) -> Value {
    let elapsed: Vec<_> = samples.iter().map(|sample| &sample["elapsedMs"]).collect();
    json!({
        "rawSampleCount": samples.len(), "rawElapsedMs": elapsed,
        "cold": phase_summary(samples, "cold"), "warm": phase_summary(samples, "warm"),
        "cacheValidation": metric_summary(samples, "cacheValidationMs"),
        "projection": metric_summary(samples, "projectionMs"), "query": metric_summary(samples, "queryMs"),
    })
}

fn capture(command: &mut Command, limit: Duration) -> Result<std::process::Output> {
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let started = Instant::now();
    let mut child = command.spawn()?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(1)),
            result => {
                #[cfg(unix)]
                if let Some(pid) = i32::try_from(child.id())
                    .ok()
                    .and_then(rustix::process::Pid::from_raw)
                {
                    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                result?;
                return Err("knowledge query timed out after 300 seconds".into());
            }
        }
    };
    fn read(mut file: fs::File) -> io::Result<Vec<u8>> {
        use std::io::{Read, Seek};
        file.rewind()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    Ok(std::process::Output {
        status,
        stdout: read(stdout)?,
        stderr: read(stderr)?,
    })
}

fn invoke(binary: &Path, fixture: &Path, phase: &str) -> Result<Value> {
    let directory = tempfile::tempdir()?;
    let timing = directory.path().join("time.txt");
    let time = Path::new("/usr/bin/time");
    let mut command = if time.is_file() {
        let mut command = Command::new(time);
        let flag = if cfg!(target_os = "macos") {
            "-l"
        } else {
            "-v"
        };
        command.args([flag, "-o"]).arg(&timing).arg(binary);
        command
    } else {
        Command::new(binary)
    };
    command.args(["knowledge", "query", "--repo"]).arg(fixture);
    let started = Instant::now();
    let output = capture(&mut command, Duration::from_secs(300))
        .map_err(|error| format!("knowledge query failed in {phase}: {error}"))?;
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    if !output.status.success() {
        return Err(format!(
            "knowledge query failed in {phase}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let payload = serde_json::from_slice(&output.stdout)
        .map_err(|_| format!("knowledge query returned invalid JSON in {phase}"))?;
    let timing = match fs::read_to_string(timing) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    measurement(&payload, elapsed, resources(&timing), phase)
}

fn git(repo: &Path, args: &[&std::ffi::OsStr]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn run(binary: &Path, repo: &Path, output: &Path, warm: usize) -> Result<()> {
    let metadata = binary.symlink_metadata();
    let executable = metadata.as_ref().is_ok_and(|metadata| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        metadata.is_file()
    });
    if !executable {
        return Err("runtime binary must be an executable regular file (no symlink)".into());
    }
    if !repo.is_dir() {
        return Err("repository directory does not exist".into());
    }
    let repo = repo.canonicalize()?;
    let binary = binary.canonicalize()?;
    if binary.starts_with(&repo) {
        return Err("runtime binary inside measured repository is not accepted".into());
    }

    let revision = git(
        &repo,
        &[
            "rev-parse".as_ref(),
            "--verify".as_ref(),
            "HEAD^{commit}".as_ref(),
        ],
    )?;
    let directory = tempfile::Builder::new()
        .prefix("knowledge-query-fixture-")
        .tempdir()?;
    let fixture = directory.path().join("fixture");
    git(
        &repo,
        &[
            "worktree".as_ref(),
            "add".as_ref(),
            "--detach".as_ref(),
            fixture.as_os_str(),
            revision.as_ref(),
        ],
    )?;
    let capture = (|| -> Result<Vec<Value>> {
        match fs::remove_dir_all(fixture.join(".ai/knowledge")) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut samples = vec![invoke(&binary, &fixture, "cold")?];
        for _ in 0..warm {
            samples.push(invoke(&binary, &fixture, "warm")?);
        }
        Ok(samples)
    })();
    let cleanup = git(
        &repo,
        &[
            "worktree".as_ref(),
            "remove".as_ref(),
            "--force".as_ref(),
            fixture.as_os_str(),
        ],
    );
    if let Err(error) = &cleanup {
        eprintln!("failed to remove benchmark worktree: {error}");
    }
    let samples = capture?;
    cleanup?;
    let report = json!({
        "schemaVersion": 1, "operation": "knowledge-query-cli", "repository": repo,
        "sourceRevision": revision, "command": ["knowledge", "query"],
        "summary": summarize(&samples), "samples": samples,
        "unknowns": ["cacheValidationMs_is_only_available_for_reused_projection_samples",
                     "candidateRecordAccessCount_is_a_query_work_metric_not_a_full_memory_cost"],
    });
    if let Some(parent) = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::File::create(output)?;
    serde_json::to_writer_pretty(&mut file, &report)?;
    writeln!(file)?;
    Ok(())
}

fn warm_count(argument: &OsString) -> Option<usize> {
    let argument = argument.to_str()?;
    if argument.starts_with('0') || !argument.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    argument.parse().ok()
}

fn main() -> std::process::ExitCode {
    const USAGE: &str = "usage: cockpit-knowledge-query-benchmark <runtime-binary> <repo> <output.json> [warm-samples]";
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments
        .first()
        .is_some_and(|value| value == "--help" || value == "-h")
    {
        println!("{USAGE}");
        return std::process::ExitCode::SUCCESS;
    }
    let (binary, repo, output, warm) = match arguments.as_slice() {
        [binary, repo, output] => (binary, repo, output, Some(20)),
        [binary, repo, output, warm] => (binary, repo, output, warm_count(warm)),
        _ => {
            eprintln!("{USAGE}");
            return std::process::ExitCode::from(2);
        }
    };
    let Some(warm) = warm else {
        eprintln!("warm sample count must be a positive integer");
        return std::process::ExitCode::from(2);
    };
    match run(
        &PathBuf::from(binary),
        &PathBuf::from(repo),
        &PathBuf::from(output),
        warm,
    ) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("knowledge query benchmark failed: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(materialization: &str, projection: f64, query: f64, count: u64) -> Value {
        json!({"projection": {"materialization": materialization},
               "metrics": {"knowledgeQuery": {"projectionMs": projection,
               "queryMs": query, "candidateRecordAccessCount": count}}})
    }

    #[test]
    fn reused_projection_preserves_validation_and_candidate_count() -> Result<()> {
        let sample = measurement(
            &payload("reused", 4.25, 0.31, 1),
            5.0,
            json!({"rssBytes": {"available": true, "value": 1024},
                   "readBytes": {"available": false, "reason": "not_exposed"}}),
            "warm",
        )?;
        assert_eq!(sample["phase"], "warm");
        assert_eq!(sample["elapsedMs"], 5.0);
        assert_eq!(sample["cacheValidationMs"], 4.25);
        assert_eq!(sample["queryMs"], 0.31);
        assert_eq!(sample["candidateRecordAccessCount"], 1);
        assert_eq!(
            sample["resourceUsage"]["readBytes"]["reason"],
            "not_exposed"
        );
        Ok(())
    }

    #[test]
    fn new_projection_has_no_validation_measurement() -> Result<()> {
        let sample = measurement(&payload("created", 12.0, 1.0, 4), 13.0, json!({}), "cold")?;
        assert!(sample["cacheValidationMs"].is_null());
        assert_eq!(
            sample["cacheValidationUnavailableReason"],
            "projection_not_reused"
        );
        Ok(())
    }

    #[test]
    fn resource_metrics_handle_units_and_missing_host_output() {
        let mac = resources("maximum resident set size: 8192\nbytes read: 4096\n");
        assert_eq!(mac["rssBytes"], json!({"available": true, "value": 8192}));
        assert_eq!(mac["readBytes"], json!({"available": true, "value": 4096}));
        let gnu = resources("Maximum resident set size (kbytes): 1,024\nFile system inputs: 8\n");
        assert_eq!(gnu["rssBytes"]["value"], 1_048_576);
        assert_eq!(gnu["readBytes"]["value"], 4096);
        let unavailable = resources("");
        assert_eq!(unavailable["rssBytes"]["available"], false);
        assert_eq!(unavailable["readBytes"]["available"], false);
        assert_eq!(
            unavailable["readBytes"]["reason"],
            "host_does_not_expose_resource_metrics"
        );
    }

    #[test]
    fn summary_retains_raw_order_and_percentile_floors() -> Result<()> {
        let cold = measurement(&payload("created", 4.0, 1.0, 10), 10.0, json!({}), "cold")?;
        let warm = measurement(&payload("reused", 1.5, 0.2, 1), 2.0, json!({}), "warm")?;
        let report = summarize(&[cold, warm]);
        assert_eq!(report["rawSampleCount"], 2);
        assert_eq!(report["rawElapsedMs"], json!([10.0, 2.0]));
        assert_eq!(report["cold"]["sampleCount"], 1);
        assert_eq!(report["warm"]["sampleCount"], 1);
        assert!(report["warm"]["percentiles"]["p50Ms"].is_null());
        assert_eq!(
            report["warm"]["percentiles"]["unavailableReason"]["p50"],
            "insufficient_samples:1<5"
        );
        let samples: Vec<_> = (1..=100).rev().map(f64::from).collect();
        for (key, rank, count) in [("p50Ms", 50, 5), ("p95Ms", 95, 20), ("p99Ms", 99, 100)] {
            assert!(percentiles(&samples[..count - 1], "no_samples")[key].is_null());
            assert!(percentiles(&samples[..count], "no_samples")[key].is_number());
            assert_eq!(percentiles(&samples, "no_samples")[key], rank as f64);
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn group_fixture(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().expect("test executable"));
        command
            .args(["--exact", "tests::process_group_child", "--nocapture"])
            .env("AI_COCKPIT_BENCHMARK_GROUP_FIXTURE", mode);
        command
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn process_group_child() -> Result<()> {
        match std::env::var("AI_COCKPIT_BENCHMARK_GROUP_FIXTURE").as_deref() {
            Ok("leader") => {
                let mut child = group_fixture("descendant").spawn()?;
                fs::write(
                    "process-ids",
                    format!("{} {}", std::process::id(), child.id()),
                )?;
                assert!(child.wait()?.success());
            }
            Ok("descendant") => std::thread::sleep(Duration::from_secs(20)),
            Ok(mode) => panic!("unknown benchmark fixture mode: {mode}"),
            Err(_) => {}
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn short_timeout_stops_the_process_group_and_reaps_the_leader() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let started = Instant::now();
        let result = capture(
            group_fixture("leader").current_dir(directory.path()),
            Duration::from_millis(300),
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("knowledge query timed out")
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        let ids = fs::read_to_string(directory.path().join("process-ids"))?;
        let (parent, child) = ids
            .split_once(' ')
            .ok_or("missing fixture process identities")?;
        assert!(
            !Path::new(&format!("/proc/{parent}")).exists(),
            "group leader still present"
        );
        let stat = format!("/proc/{child}/stat");
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match fs::read_to_string(&stat) {
                Ok(contents)
                    if contents
                        .rsplit_once(") ")
                        .is_some_and(|(_, rest)| rest.starts_with("Z ")) =>
                {
                    break;
                }
                Ok(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                Ok(contents) => panic!("fixture descendant still live: {contents}"),
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}
