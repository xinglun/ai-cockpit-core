use super::*;
use cockpit_verification::benchmark_stats::{MINIMUM_RELEASE_WARM_SAMPLES, summarize};
use cockpit_verification::serial_child_resource_usage::measure_serial_child_resources;
use std::time::{Duration, Instant};

pub struct Sampler<'a> {
    pub runtime: &'a Path,
    pub repo: &'a Path,
    pub work_item: Option<&'a str>,
    pub diagnose: bool,
    #[cfg(not(unix))]
    pub origin: Instant,
    pub probes: usize,
    pub warmups: usize,
    pub measured: usize,
    pub diagnoses: usize,
    pub identity: Value,
    pub trace: String,
    pub scenario: &'a str,
}

impl Sampler<'_> {
    fn monotonic_ns(&self) -> u64 {
        #[cfg(unix)]
        {
            let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
        }
        #[cfg(not(unix))]
        {
            self.origin.elapsed().as_nanos() as u64
        }
    }

    fn command(&self, args: &[&str], repo: bool) -> Command {
        let mut cmd = Command::new(self.runtime);
        cmd.args(args);
        if repo {
            cmd.arg("--repo").arg(self.repo);
        }
        cmd
    }

    fn checked_stdout(out: std::process::Output) -> std::result::Result<Vec<u8>, String> {
        if !out.status.success() {
            return Err(format!("exit:{}", host::code(out.status)));
        }
        Ok(out.stdout)
    }

    fn invoke(&self, args: &[&str], repo: bool) -> std::result::Result<Vec<u8>, String> {
        let out = host::capture(&mut self.command(args, repo), Duration::from_secs(300))
            .map_err(|e| host::exception(&e).to_owned())?;
        Self::checked_stdout(out)
    }
    pub fn probe(&mut self, args: &[&str], parse: bool) -> Result<(Value, f64)> {
        let t = Instant::now();
        self.probes += 1;
        let data = self.invoke(args, parse).map_err(|s| {
            format!(
                "benchmark command failed: {} ({})",
                args[0],
                s.replace("exit:", "exit ")
            )
        })?;
        let elapsed = host::ms(t.elapsed());
        let v = if parse {
            serde_json::from_slice(&data)
                .map_err(|_| format!("benchmark command returned invalid JSON: {}", args[0]))?
        } else {
            json!(String::from_utf8_lossy(&data).trim())
        };
        Ok((v, host::rounded(elapsed)))
    }
    fn diagnosis(&mut self) -> Value {
        let mut args = vec!["diagnose"];
        if let Some(w) = self.work_item {
            args.extend(["--work-item", w]);
        }
        self.diagnoses += 1;
        let t = Instant::now();
        let result = self.invoke(&args, true);
        let elapsed = host::rounded(host::ms(t.elapsed()));
        let value = result
            .and_then(|bytes| {
                serde_json::from_slice::<Value>(&bytes).map_err(|_| "invalid_json".into())
            })
            .and_then(|v| {
                if v.is_object() {
                    Ok(v)
                } else {
                    Err("diagnosis_not_object".into())
                }
            });
        match value {
            Err(reason) => {
                json!({"available":false,"reason":reason,"sequentialBoundary":true,"elapsedMs":elapsed})
            }
            Ok(v) => {
                json!({"available":true,"elapsedMs":elapsed,"sequentialBoundary":true,"measurementScope":v["measurementScope"],"cost":v["cost"],"phases":v["phases"],"counters":v["counters"],"unknowns":v["unknowns"]})
            }
        }
    }
    fn record(&mut self, op: &str, kind: &str, i: usize, args: &[&str]) -> (Value, Option<Value>) {
        if kind == "warmup" {
            self.warmups += 1;
        } else {
            self.measured += 1;
        }
        let ((result, start, end), resources) = measure_serial_child_resources(|| {
            let start = self.monotonic_ns();
            let result = direct_child_memory::capture(
                &mut self.command(args, true),
                Duration::from_secs(300),
            );
            let end = self.monotonic_ns();
            (result, start, end)
        });
        let elapsed = end
            .checked_sub(start)
            .filter(|duration| *duration > 0)
            .map(|duration| host::rounded(host::ms(Duration::from_nanos(duration))));
        let spawn_confirmed = result.is_ok();
        let (mut out, peak) = match result {
            Ok((out, peak)) => (Self::checked_stdout(out), peak),
            Err(error) => (Err(host::exception(&error).into()), None),
        };
        if elapsed.is_none() {
            out = Err("invalid_monotonic_measurement_interval".into());
        }
        let data = out
            .and_then(|v| serde_json::from_slice::<Value>(&v).map_err(|_| "invalid_json".into()));
        let binding = if self.diagnose && data.is_ok() {
            self.diagnosis()
        } else {
            json!({"available":false,"reason":"diagnosis_capture_disabled","sameSample":true})
        };
        let counter = |k: &str, r: &str| {
            data.as_ref()
                .ok()
                .and_then(|v| v.get(k))
                .filter(|v| v.is_number() || v.is_boolean())
                .map_or_else(
                    || host::unavailable(r),
                    |v| json!({"available":true,"value":v}),
                )
        };
        let mut record = json!({"traceId":self.trace,"measurementId":format!("{op}:{kind}:{i}"),"operationId":op,"scenarioId":self.scenario,
            "runtime":self.identity["runtime"],"repository":self.identity["repository"],
            "phase":{"parentId":format!("{op}:process"),"scope":if spawn_confirmed {"external_process_boundary"} else {"external_process_attempt_boundary"},"startNs":start,"endNs":end,"overlap":if spawn_confirmed {json!({"status":"none","basis":"single_external_process_interval"})} else {json!({"status":"unknown","reason":"process_interval_not_attested_on_capture_failure"})}},
            "boundaryCounters":{"available":spawn_confirmed,"processesSpawned":if spawn_confirmed {json!(1)} else {Value::Null},"scope":if spawn_confirmed {"one measured external CLI process"} else {"external CLI process spawn unconfirmed"},
                 "runtimeInternal":host::unavailable("runtime_internal_counters_are_not_embedded_in_command_result"),
                 "executionNodes":counter("nodesExecuted","command_result_does_not_expose_execution_nodes"),"reusedNodes":counter("nodesReused","command_result_does_not_expose_reuse_nodes")},
            "kind":kind,"ordinal":i,"elapsedMs":elapsed,"processScope":if kind=="warmup"{"warmup"}else{"measured_command"},
            "valid":data.is_ok(),"diagnosisBinding":binding,"childResourceUsage":resources,
            "waitedChildPeakResidentBytes":direct_child_memory::sample(peak)});
        if !spawn_confirmed {
            record["boundaryCounters"]["reason"] =
                json!("process_spawn_not_attested_on_capture_failure");
        }
        if let Err(e) = &data {
            record["invalidReason"] = json!(e);
        }
        (record, data.ok())
    }
    pub fn measure(
        &mut self,
        name: &str,
        args: &[&str],
        iterations: usize,
    ) -> Result<(Value, Value)> {
        let op = format!("cli.{name}");
        let (first, payload) = self.record(&op, "first", 0, args);
        let mut last = payload.ok_or_else(|| {
            format!(
                "first benchmark sample is invalid: {name} ({})",
                first["invalidReason"].as_str().unwrap_or_default()
            )
        })?;
        let (warmup, _) = self.record(&op, "warmup", 0, args);
        let mut ids = vec![first["measurementId"].clone()];
        let mut order = vec!["first".to_string()];
        let mut raw = vec![first["elapsedMs"].as_f64().unwrap_or_default()];
        let warmup_id = warmup["measurementId"].clone();
        let warmup_ms = warmup["elapsedMs"].clone();
        let mut records = vec![first, warmup];
        let mut invalid = Vec::new();
        let mut attempts = 0;
        while raw.len() <= iterations && attempts < iterations.saturating_mul(3) {
            let (r, p) = self.record(&op, "warm", attempts, args);
            if let Some(p) = p {
                last = p;
                raw.push(r["elapsedMs"].as_f64().unwrap_or_default());
                ids.push(r["measurementId"].clone());
                order.push(format!("warm:{attempts}"));
            } else {
                invalid.push(json!({"ordinal":attempts,"reason":r["invalidReason"],"elapsedMs":r["elapsedMs"]}));
            }
            records.push(r);
            attempts += 1;
        }
        let warm = &raw[1..];
        if warm.len() < iterations {
            let details = invalid
                .iter()
                .map(|v| {
                    format!(
                        "{{'ordinal': {}, 'reason': '{}', 'elapsedMs': {}}}",
                        v["ordinal"],
                        v["reason"].as_str().unwrap_or_default(),
                        v["elapsedMs"]
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "warm benchmark batch invalid: {name} ({}/{} valid; invalid=[{}])",
                warm.len(),
                iterations,
                details
            )
            .into());
        }
        let mut batch = summarize(name, &raw, None, true)?;
        let metadata = json!({"operationId":op,"scenarioId":self.scenario,"measurementId":format!("{op}:batch"),"rawSampleOrder":order,
            "measurementOrder":records.iter().map(|r|&r["measurementId"]).collect::<Vec<_>>(),"rawMeasurementIds":ids,"warmupMeasurementIds":[warmup_id],
            "measurementRecords":records,"validWarmSampleMinimum":MINIMUM_RELEASE_WARM_SAMPLES,"invalidWarmSamples":invalid,"warmAttemptCount":attempts,
            "e2eMeaning":"wall-clock process invocation through output capture","warmupSamplesMs":[warmup_ms],"warmupCount":1});
        let Value::Object(fields) = metadata else {
            return Err("invalid measurement metadata".into());
        };
        batch
            .as_object_mut()
            .ok_or("invalid sample summary")?
            .extend(fields);
        Ok((batch, last))
    }
}
pub fn phase(d: &Value, names: &[&str]) -> Value {
    let selected = d["phases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["name"].as_str().is_some_and(|s| names.contains(&s)))
        .collect::<Vec<_>>();
    if selected.is_empty() {
        return host::unavailable("runtime_diagnosis_phase_missing");
    }
    let Some(ns) = selected.iter().try_fold(0u64, |n, p| {
        p["elapsedNs"].as_u64().and_then(|x| n.checked_add(x))
    }) else {
        return host::unavailable("runtime_diagnosis_phase_elapsed_missing_or_invalid");
    };
    let field = |k: &str| {
        selected
            .iter()
            .filter_map(|p| p[k].as_str().filter(|s| !s.is_empty()))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let scopes = field("measurement");
    if scopes.len() != 1 {
        return host::unavailable("runtime_diagnosis_phase_measurement_scope_ambiguous");
    }
    let intervals = selected
        .iter()
        .map(|p| {
            p["startNs"]
                .as_u64()
                .zip(p["endNs"].as_u64())
                .filter(|(a, b)| a <= b)
        })
        .collect::<Option<Vec<_>>>();
    let overlap = if let Some(mut v) = intervals {
        v.sort_unstable();
        let detected = v.windows(2).any(|w| w[0].1 > w[1].0);
        json!({"status":if detected{"detected"}else{"none"},"detected":detected,"basis":"explicit_monotonic_intervals"})
    } else {
        json!({"status":"unknown","reason":"runtime_diagnosis_phase_intervals_unavailable","basis":"parent denotes nesting and does not prove wall-time overlap"})
    };
    json!({"available":true,"value":ns as f64/1_000_000.0,"unit":"ms","elapsedNs":ns,"measurement":scopes.first(),"phaseNames":selected.iter().map(|p|&p["name"]).collect::<Vec<_>>(),"parentIds":field("parent"),"overlap":overlap})
}

#[cfg(test)]
mod measurement_record_tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn sampler<'a>(runtime: &'a Path, repo: &'a Path, diagnose: bool) -> Sampler<'a> {
        Sampler {
            runtime,
            repo,
            work_item: None,
            diagnose,
            #[cfg(not(unix))]
            origin: Instant::now(),
            probes: 0,
            warmups: 0,
            measured: 0,
            diagnoses: 0,
            identity: json!({"runtime":{},"repository":{}}),
            trace: "fixture".into(),
            scenario: "fixture",
        }
    }

    #[cfg(unix)]
    #[test]
    fn measurement_record_phase_excludes_separate_diagnosis() {
        let directory = tempfile::tempdir().unwrap();
        let runtime = directory.path().join("fixture-runtime");
        std::fs::write(
            &runtime,
            "#!/bin/sh\nif [ \"$1\" = diagnose ]; then /bin/sleep 0.15; fi\nprintf '{}\n'\n",
        )
        .unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut sampler = sampler(&runtime, directory.path(), true);
        let (record, payload) = sampler.record("cli.inspect", "warm", 0, &["inspect"]);
        assert!(payload.is_some());
        assert_eq!(sampler.diagnoses, 1);
        assert!(record["diagnosisBinding"]["elapsedMs"].as_f64().unwrap() >= 100.0);
        let start = record["phase"]["startNs"].as_u64().unwrap();
        let end = record["phase"]["endNs"].as_u64().unwrap();
        let interval_ms = (end - start) as f64 / 1_000_000.0;
        let elapsed_ms = record["elapsedMs"].as_f64().unwrap();
        assert!((interval_ms - elapsed_ms).abs() < 0.01, "{record}");
        assert_eq!(record["phase"]["overlap"]["status"], "none");
    }

    #[test]
    fn measurement_record_failed_capture_cannot_invent_process_spawn_count() {
        let directory = tempfile::tempdir().unwrap();
        let runtime = directory.path().join("absent-runtime");
        let mut sampler = sampler(&runtime, directory.path(), false);
        let (record, payload) = sampler.record("cli.inspect", "warm", 0, &["inspect"]);
        assert!(payload.is_none());
        assert_eq!(record["valid"], false);
        assert_eq!(record["boundaryCounters"]["available"], false);
        assert!(!record["boundaryCounters"]["processesSpawned"].is_u64());
        assert_eq!(record["phase"]["overlap"]["status"], "unknown");
    }
}
