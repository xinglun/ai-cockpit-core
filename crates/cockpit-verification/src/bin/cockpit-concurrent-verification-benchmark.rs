#![recursion_limit = "256"]
mod benchmark_io;
#[path = "concurrent_benchmark/request.rs"]
mod request;
use benchmark_io::{code, ms, rounded, unavailable};
use cockpit_verification::benchmark_stats::{
    WARM_PERCENTILES, WARM_QUANTILE_METHOD, WarmPercentile, insufficient_samples_reason,
    nearest_rank,
};
use request::{Settings, Work};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TERM: &str = concat!("PhysicalSingleFlight", "Coordinator");
const PREFIX: &str = "concurrent-verification";
const USAGE: &str =
    "usage: cockpit-concurrent-verification-benchmark BINARY REPO OUTPUT [rounds] [concurrency]";

fn latencies(values: impl Iterator<Item = f64>) -> Value {
    let raw: Vec<_> = values.map(rounded).collect();
    let mut sorted = raw.clone();
    sorted.sort_by(f64::total_cmp);
    let mut v = json!({"rawMs":raw,"sampleCount":raw.len(),"quantileMethod":WARM_QUANTILE_METHOD,"reliable":{},"unavailableReason":{}});
    for WarmPercentile {
        label,
        millis_field,
        rank,
        descriptive_minimum,
    } in WARM_PERCENTILES
    {
        v[millis_field] = json!((!sorted.is_empty()).then(|| nearest_rank(&sorted, rank)));
        v["reliable"][label] = json!(raw.len() >= descriptive_minimum);
        if raw.len() < descriptive_minimum {
            v["unavailableReason"][label] =
                json!(insufficient_samples_reason(raw.len(), descriptive_minimum));
        }
    }
    v
}
fn peaks(max: usize) -> Value {
    json!({"maxConcurrentRequestsObserved":{"available":true,"value":max},"peakMemoryBytes":unavailable("platform_metric_not_collected"),
    "cpuTimeMs":unavailable("CLI_does_not_expose_cpu_time"),"readBytes":unavailable("CLI_does_not_expose_read_bytes"),"hashedBytes":unavailable("CLI_does_not_expose_hashed_bytes")})
}

fn git(repo: &Path, args: &[&str]) -> Option<String> {
    benchmark_io::text(Command::new("git").arg("-C").arg(repo).args(args))
}
fn graph(repo: &Path) -> Result<Value> {
    let mut paths = Vec::new();
    let mut dirs = vec![repo.join("crates")];
    while let Some(dir) = dirs.pop() {
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if e.file_type().is_ok_and(|k| k.is_dir()) {
                    dirs.push(p);
                } else if p.extension().is_some_and(|e| e == "rs") && p.is_file() {
                    paths.push(p);
                }
            }
        }
    }
    paths.sort();
    let mut defs = vec![];
    let mut impls = vec![];
    let mut tests = vec![];
    let mut callers = vec![];
    for p in paths {
        let Ok(bytes) = fs::read(&p) else { continue };
        let is_test = p.iter().any(|c| c == "tests");
        for (i, line) in std::str::from_utf8(&bytes)?
            .lines()
            .enumerate()
            .filter(|(_, s)| s.contains(TERM))
        {
            let m = json!({"path":p.strip_prefix(repo)?.iter().map(|s|s.to_string_lossy()).collect::<Vec<_>>().join("/"),"line":i+1,"text":line.trim()});
            let bucket = if line.contains(&format!("struct {TERM}")) {
                &mut defs
            } else if line.contains(&format!("impl {TERM}")) {
                &mut impls
            } else if is_test {
                &mut tests
            } else {
                &mut callers
            };
            bucket.push(m);
        }
    }
    Ok(
        json!({"sourceRevision":git(repo,&["rev-parse","HEAD"]),"searchTerm":TERM,"productionCallerMatches":callers,"definitionMatches":defs,"implementationMatches":impls,
        "testOnlyMatches":tests,"productionCallerCount":callers.len(),"interpretation":if callers.is_empty(){"No production caller was found; test references and the type definition are not production execution evidence."}else{"Production references require manual classification before any integration decision."}}),
    )
}
fn probe(runtime: &Path, args: &[&str]) -> Result<(i32, String, String)> {
    let o = benchmark_io::capture(Command::new(runtime).args(args), Duration::from_secs(30))?;
    Ok((
        code(o.status),
        String::from_utf8(o.stdout)?,
        String::from_utf8(o.stderr)?,
    ))
}
fn environment(binary: &Path, repo: &Path, workload: &Path) -> Result<Value> {
    let path = repo.to_str().ok_or("repository path is not UTF-8")?;
    let (vcode, version, _) = probe(binary, &["--version"])?;
    let (scode, sout, serr) = probe(binary, &["status", "--repo", path])?;
    let (icode, iout, ierr) = probe(binary, &["inspect", "--repo", path])?;
    let parse = |code: i32, s: &str| {
        if code == 0 {
            serde_json::from_str::<Value>(s).unwrap_or(Value::Null)
        } else {
            Value::Null
        }
    };
    let (status, inspect) = (parse(scode, &sout), parse(icode, &iout));
    let uname = |arg: &str| benchmark_io::text(Command::new("uname").arg(arg)).unwrap_or_default();
    let system = uname("-s");
    let args = match system.as_str() {
        "Linux" => &["-f", "-c", "%T"][..],
        "Darwin" => &["-f", "%T"][..],
        _ => &[],
    };
    let filesystem = if args.is_empty() {
        unavailable("platform_filesystem_type_unsupported")
    } else {
        benchmark_io::text(Command::new("stat").args(args).arg(repo))
            .filter(|s| !s.is_empty())
            .map_or_else(
                || unavailable("filesystem_type_unavailable"),
                |s| json!({"available":true,"value":s}),
            )
    };
    Ok(
        json!({"capturedAt":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros,false),"measurementBeforeIdentityProbe":false,"coldCacheClaim":false,
        "platform":{"system":system,"release":uname("-r"),"machine":uname("-m"),"filesystem":filesystem},
        "workload":{"kind":"rust-benchmark-self","path":workload,"fileSha256":benchmark_io::file_digest(workload)?},
        "runtime":{"versionOutput":version.trim(),"versionExitCode":vcode,"fileSha256":benchmark_io::file_digest(binary)?,"reportedDigest":inspect["runtimeDigest"],"reportedVersion":inspect["runtimeVersion"]},
        "repository":{"path":repo,"head":git(repo,&["rev-parse","HEAD"]),"branch":git(repo,&["branch","--show-current"]),"status":git(repo,&["status","--porcelain=v1","--untracked-files=all"]),
            "repositoryId":status["repositoryId"],"snapshotDigest":inspect["treeDigest"],"trackedFileCount":git(repo,&["ls-files","-z"]).unwrap_or_default().matches('\0').count()},
        "identityProbe":{"statusExitCode":scode,"statusStderr":request::tail(&serr,1024),"inspectExitCode":icode,"inspectStderr":request::tail(&ierr,1024)}}),
    )
}
fn save(path: &Path, v: &Value) -> Result<()> {
    benchmark_io::atomic_report(path, v, 0o666)
}
fn sidecars(output: &Path, result: &Value) -> Result<()> {
    let parent = output.parent().unwrap_or(Path::new("."));
    let raw = output
        .file_name()
        .ok_or("missing output name")?
        .to_string_lossy();
    let mut summaries = json!({});
    for (name, suffix) in [
        ("same-identity", "same-identity"),
        ("distinct-command-identity", "distinct-identity"),
        ("failure-propagation", "failure"),
        ("cancellation", "cancellation"),
        ("resource-contention", "resource-contention"),
    ] {
        let scenario = &result["scenarios"][name];
        if scenario["status"] == "not_measured" {
            summaries[name] = scenario.clone();
            continue;
        }
        let rounds = scenario["rounds"].as_array().ok_or("missing rounds")?;
        let counts = rounds
            .iter()
            .filter(|r| r["executionCount"]["available"] == true)
            .map(|r| &r["executionCount"]["value"])
            .collect::<Vec<_>>();
        let sum = |k: &str| rounds.iter().filter_map(|r| r[k].as_u64()).sum::<u64>();
        let request_times = rounds
            .iter()
            .flat_map(|r| r["requests"].as_array().into_iter().flatten())
            .filter_map(|r| r["elapsedMs"].as_f64());
        let maximum = rounds
            .iter()
            .filter_map(|r| r["resourcePeaks"]["maxConcurrentRequestsObserved"]["value"].as_u64())
            .max()
            .unwrap_or_default();
        let summary = json!({"scenario":name,"roundCount":scenario["roundCount"],"concurrency":scenario["concurrency"],"rawEvidence":raw,"executionCountPerRound":counts,
            "roundWallClock":latencies(rounds.iter().filter_map(|r|r["wallClockMs"].as_f64())),"requestLatency":latencies(request_times),
            "successfulRequests":sum("successfulRequestCount"),"failedRequests":sum("failedRequestCount"),"queueWaitLatency":unavailable("CLI_does_not_expose_request_queue_timing"),"resourcePeaks":peaks(maximum as usize)});
        save(
            &parent.join(format!("{PREFIX}.{suffix}.json")),
            &json!({"schemaVersion":1,"kind":"concurrent-verification-scenario","scenario":name,"rawEvidence":raw,
            "environment":result["environment"],"rawSampleOrder":result["rawSampleOrder"],"rounds":rounds,"summary":summary}),
        )?;
        summaries[name] = summary;
    }
    save(
        &parent.join(format!("{PREFIX}.measurement-summary.json")),
        &json!({"schemaVersion":1,"kind":"concurrent-verification-measurement-summary","rawEvidence":raw,
        "environment":result["environment"],"rawSampleOrder":result["rawSampleOrder"],"scenarios":summaries,"callGraphEvidence":format!("{PREFIX}.call-graph.json"),"decision":result["decision"],"decisionBoundary":result["decisionBoundary"]}),
    )?;
    save(
        &parent.join(format!("{PREFIX}.call-graph.json")),
        &json!({"schemaVersion":1,"kind":"physical-single-flight-call-graph","rawEvidence":raw,"environment":result["environment"],"callGraph":result["callGraph"]}),
    )
}
fn run(args: &[String], rounds: usize, count: usize) -> Result<()> {
    let binary = PathBuf::from(&args[0]).canonicalize()?;
    let repo = PathBuf::from(&args[1]).canonicalize()?;
    let valid = binary.is_file();
    #[cfg(unix)]
    let valid = {
        use rustix::fs::{Access, AtFlags, CWD, accessat};
        valid & accessat(CWD, &binary, Access::EXEC_OK, AtFlags::EACCESS).is_ok()
    };
    if !valid {
        return Err("runtime binary must be an executable regular file (no symlink)".into());
    }
    if !repo.is_dir() {
        return Err("repository directory must exist".into());
    }
    if rounds < 20 {
        return Err("rounds must be at least 20 for the primary scenario".into());
    }
    if !(2..=8).contains(&count) {
        return Err("concurrency must be between 2 and 8".into());
    }
    let workload = env::current_exe()?.canonicalize()?;
    let env = environment(&binary, &repo, &workload)?;
    let settings = Settings {
        binary: &binary,
        repo: &repo,
        workload_binary: workload
            .to_str()
            .ok_or("workload binary path is not UTF-8")?,
    };
    let mut scenarios = json!({});
    let secondary = rounds.clamp(5, 20);
    scenarios["same-identity"] =
        settings.scenario("same-identity", &vec![Work::Quick; count], rounds, false)?;
    let distinct = (0..count)
        .map(|i| {
            if i % 2 == 0 {
                Work::Quick
            } else {
                Work::Distinct
            }
        })
        .collect::<Vec<_>>();
    scenarios["distinct-command-identity"] =
        settings.scenario("distinct-command-identity", &distinct, rounds, false)?;
    scenarios["failure-propagation"] = settings.scenario(
        "failure-propagation",
        &vec![Work::Fail; count],
        secondary,
        false,
    )?;
    scenarios["cancellation"] = if cfg!(unix) {
        settings.scenario("cancellation", &[Work::Cancel], 1, true)?
    } else {
        json!({"scenario":"cancellation","status":"not_measured","unavailableReason":"process_group_cancellation_not_implemented_on_this_platform"})
    };
    scenarios["resource-contention"] = settings.scenario(
        "resource-contention",
        &vec![Work::Slow; count],
        secondary,
        false,
    )?;
    let graph = graph(&repo)?;
    let (boundary, decision) = decision(&scenarios, &graph);
    let report = json!({"schemaVersion":1,"kind":"concurrent-verification-measurement","measurementMethod":"independent CLI processes launched through the public verify path",
       "rawSampleOrder":"round order, then requestIndex order; no sorting before grouping","environment":env,"scenarios":scenarios,"decisionBoundary":boundary,"callGraph":graph,"decision":decision});
    let output = Path::new(&args[2]);
    save(output, &report)?;
    sidecars(output, &report)
}
fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [option, workload] = args.as_slice()
        && option == "--workload"
    {
        return Work::parse(workload).map_or(ExitCode::from(2), Work::execute);
    }
    #[cfg(unix)]
    if args.first().is_some_and(|s| s == "--start-session") {
        let _ = request::start_session(&args[1..]);
        return ExitCode::FAILURE;
    }
    if args.iter().any(|s| s == "-h" || s == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if !(3..=5).contains(&args.len()) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let num = |i: usize, default: i64| args.get(i).map_or(Ok(default), |v| v.parse::<i64>());
    let (Ok(rounds), Ok(count)) = (num(3, 20), num(4, 4)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&args, rounds.max(0) as usize, count.max(0) as usize) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn decision(scenarios: &Value, graph: &Value) -> (Value, Value) {
    let boundary = json!({
        "productionCoordinatorCaller": "not established by this harness; inspect call-graph evidence separately",
        "sameIdentityPhysicalExecutionCount": "sum receipt.processesSpawned per independent CLI request",
        "acceptIntegrationOnlyIf": [
            "same-identity requests demonstrate duplicate physical execution",
            "the duplicated cost is material in a declared target scenario",
            "identity, authorization, evidence binding, failure, cancellation and resource limits remain explicit"
        ],
        "otherwise": "decline coordinator integration and record prerequisites for a successor Work Item"
    });
    let rounds = scenarios["same-identity"]["rounds"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let expected = scenarios["same-identity"]["concurrency"]
        .as_u64()
        .unwrap_or_default();
    let complete = rounds.iter().all(|r| {
        r["executionCount"]["available"] == true
            && r["executionCount"]["value"] == expected
            && r["observedRequestCount"] == expected
    });
    let matches = graph["productionCallerCount"].as_u64().unwrap_or_default();
    let reason = if expected == 4 && !rounds.is_empty() && complete && matches == 0 {
        format!(
            "Four independent CLI requests produced four physical executions per round, but the production call-graph inventory found no caller for {TERM}. The observed duplication is therefore an independent-process baseline, not evidence that the in-process coordinator can be safely wired into a live request path."
        )
    } else {
        let counts: Vec<_> = rounds
            .iter()
            .map(|r| &r["executionCount"]["value"])
            .collect();
        format!(
            "Same-identity requests per round: {expected}. Receipt-reported physical execution counts in round order: {}. Production source matches requiring classification: {matches}.",
            json!(counts)
        )
    };
    let decision = json!({
        "state": "declined_for_now",
        "reason": reason,
        "successorPrerequisites": [
            "Measure a real in-process MCP or service request path with the same repository, Work Item, command, Runtime and toolchain identity.",
            "Bind per-request authorization and evidence receipts before sharing any physical result.",
            "Measure failure, timeout, cancellation, waiter exit and nested Cargo resource behavior on that path."
        ],
        "productionBehaviorChanged": false
    });
    (boundary, decision)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidecars_use_project_neutral_names_and_link_to_raw_evidence() {
        let temp = tempfile::tempdir().unwrap();
        let raw = temp.path().join("raw.json");
        let skipped = json!({"status":"not_measured"});
        let result = json!({
            "scenarios":{
                "same-identity":{
                    "status":"measured","roundCount":0,"concurrency":2,"rounds":[]
                },
                "distinct-command-identity":skipped,
                "failure-propagation":skipped,
                "cancellation":skipped,
                "resource-contention":skipped
            }
        });
        sidecars(&raw, &result).unwrap();
        let mut names = fs::read_dir(temp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        names.sort();
        assert_eq!(
            names,
            [
                "concurrent-verification.call-graph.json",
                "concurrent-verification.measurement-summary.json",
                "concurrent-verification.same-identity.json"
            ]
        );
        let read = |name| {
            serde_json::from_slice::<Value>(&fs::read(temp.path().join(name)).unwrap()).unwrap()
        };
        let summary = read("concurrent-verification.measurement-summary.json");
        assert_eq!(summary["rawEvidence"], "raw.json");
        assert_eq!(
            summary["callGraphEvidence"],
            "concurrent-verification.call-graph.json"
        );
        let scenario = read("concurrent-verification.same-identity.json");
        assert_eq!(scenario["rawEvidence"], "raw.json");
        assert_eq!(scenario["summary"]["executionCountPerRound"], json!([]));
    }

    #[test]
    fn acquisition_order_and_reliability_are_retained() {
        let summary = latencies([120., 20., 22., 21.].into_iter());
        assert_eq!(summary["rawMs"], json!([120., 20., 22., 21.]));
        assert_eq!(summary["sampleCount"], 4);
        assert_eq!(summary["p50Ms"], 21.);
        assert_eq!(summary["reliable"]["p95"], false);
        assert_eq!(
            summary["unavailableReason"]["p95"],
            "insufficient_samples:4<20"
        );
    }
    #[test]
    fn unavailable_counters_do_not_become_zero() {
        let v = unavailable("platform_metric_not_collected");
        assert_eq!(v["available"], false);
        assert!(v.get("value").is_none());
    }
    #[test]
    fn decision_reports_only_observed_counts() {
        let scenarios = json!({"same-identity":{"concurrency":2,"rounds":[{"observedRequestCount":2,"executionCount":{"available":false,"value":null}}]}});
        let (_, d) = decision(&scenarios, &json!({"productionCallerCount":3}));
        let reason = d["reason"].as_str().unwrap();
        assert!(reason.contains("per round: 2"));
        assert!(reason.contains("[null]"));
        assert!(reason.contains("classification: 3"));
        assert_eq!(d["state"], "declined_for_now");
    }
}
