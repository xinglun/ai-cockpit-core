use super::*;
use std::io;
use std::process::{Child, Stdio};
use std::sync::{
    Barrier,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
const LIMIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub enum Work {
    Quick,
    Distinct,
    Fail,
    Cancel,
    Slow,
}
impl Work {
    const OPTIONS: [Self; 5] = [
        Self::Quick,
        Self::Distinct,
        Self::Fail,
        Self::Cancel,
        Self::Slow,
    ];

    pub fn parse(argument: &str) -> Option<Self> {
        Self::OPTIONS
            .into_iter()
            .find(|work| work.name() == argument)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Distinct => "distinct",
            Self::Fail => "fail",
            Self::Cancel => "cancel",
            Self::Slow => "slow",
        }
    }

    pub fn execute(self) -> ExitCode {
        match self {
            Self::Quick => {}
            Self::Distinct => println!("different-command-identity"),
            Self::Fail => return ExitCode::from(17),
            Self::Cancel => std::thread::sleep(Duration::from_secs(5)),
            Self::Slow => std::thread::sleep(Duration::from_millis(50)),
        }
        ExitCode::SUCCESS
    }
}

fn argv(runtime: &Path, repo: &Path, workload_binary: &str, work: Work) -> Vec<String> {
    vec![
        runtime.display().to_string(),
        "verify".into(),
        "--repo".into(),
        repo.display().to_string(),
        "--command".into(),
        workload_binary.into(),
        format!("--args=--workload,{}", work.name()),
    ]
}

#[cfg(unix)]
pub fn start_session(args: &[String]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    if rustix::fs::FileType::from_raw_mode(rustix::fs::fstat(io::stdin())?.st_mode)
        != rustix::fs::FileType::Socket
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut ack = fs::File::from(rustix::io::fcntl_dupfd_cloexec(io::stdin(), 3)?);
    let start = || -> io::Result<()> {
        let [runtime, verb, repo_flag, _, command_flag, _, workload] = args else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        if verb != "verify"
            || repo_flag != "--repo"
            || command_flag != "--command"
            || workload
                .strip_prefix("--args=--workload,")
                .and_then(Work::parse)
                .is_none()
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        rustix::process::setsid()?;
        rustix::stdio::dup2_stdin(fs::File::open("/dev/null")?)?;
        Err(Command::new(runtime).args(&args[1..]).exec())
    };
    let error = start().expect_err("exec returns only on error");
    ack.write_all(&error.raw_os_error().unwrap_or(22).to_ne_bytes())?;
    Err(error)
}

fn spawn(vector: &[String]) -> io::Result<Child> {
    #[cfg(unix)]
    {
        use std::{
            io::Read,
            os::{fd::OwnedFd, unix::net::UnixStream},
        };
        let (mut ack, input) = UnixStream::pair()?;
        ack.set_read_timeout(Some(LIMIT))?;
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--start-session")
            .args(vector)
            .stdin(Stdio::from(OwnedFd::from(input)))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut status = Vec::new();
        match ack.read_to_end(&mut status) {
            Ok(0) => Ok(child),
            Ok(_) => {
                let _ = child.wait();
                let bytes = status
                    .as_slice()
                    .try_into()
                    .map_err(|_| io::ErrorKind::InvalidData)?;
                Err(io::Error::from_raw_os_error(i32::from_ne_bytes(bytes)))
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(e)
            }
        }
    }
    #[cfg(not(unix))]
    {
        Command::new(&vector[0])
            .args(&vector[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}
fn terminate(child: &Child) -> &'static str {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        let Some(id) = Pid::from_raw(child.id() as i32) else {
            return "process_already_exited";
        };
        match kill_process_group(id, Signal::TERM) {
            Ok(()) => "process_group_sigterm",
            Err(rustix::io::Errno::SRCH) => "process_already_exited",
            Err(rustix::io::Errno::PERM) => "process_group_signal_failed:PermissionError",
            Err(_) => "process_group_signal_failed:OSError",
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child;
        "platform_cancellation_unavailable"
    }
}
fn output(
    child: &mut Child,
    cancel: bool,
    limit: Duration,
) -> io::Result<(std::process::Output, Option<&'static str>)> {
    let mut action = None;
    let mut pipes = benchmark_io::Pipes::new(child);
    if cancel {
        std::thread::sleep(Duration::from_millis(100));
        action = Some(terminate(child));
    }
    let mut out = pipes.wait(child, limit);
    if out
        .as_ref()
        .is_err_and(|e| e.kind() == io::ErrorKind::TimedOut)
    {
        action = Some(terminate(child));
        out = pipes.wait(child, Duration::from_secs(5));
    }
    if out.is_err() {
        #[cfg(unix)]
        if let Some(id) = rustix::process::Pid::from_raw(child.id() as i32) {
            let _ = rustix::process::kill_process_group(id, rustix::process::Signal::KILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok((out?, action))
}
fn metrics(receipt: &Value) -> Value {
    if receipt.is_null() {
        return unavailable("verification_did_not_return_json_receipt");
    }
    let mut v = json!({});
    for k in [
        "processesSpawned",
        "elapsedMs",
        "planningElapsedMs",
        "executionElapsedMs",
        "maxConcurrentProcesses",
        "gitCalls",
        "filesRead",
        "filesHashed",
    ] {
        let value = &receipt[k];
        v[k] = if value.is_number() || value.is_boolean() {
            json!({"available":true,"value":value})
        } else {
            unavailable(format!("receipt_missing:{k}"))
        };
    }
    v
}
pub fn tail(s: &str, n: usize) -> String {
    let start = s
        .char_indices()
        .rev()
        .nth(n.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    cockpit_verification::text_normalization::normalize_text_line_endings(&s[start..])
}
pub struct Settings<'a> {
    pub binary: &'a Path,
    pub repo: &'a Path,
    pub workload_binary: &'a str,
}
impl Settings<'_> {
    fn request(&self, work: Work, index: usize, label: &str, cancel: bool) -> Result<Value> {
        let t = Instant::now();
        let vector = argv(self.binary, self.repo, self.workload_binary, work);
        let mut record = json!({"requestIndex":index,"round":label,"argv":vector,"commandIdentityMaterial":{"command":self.workload_binary,"args":["--workload",work.name()]},"startedOrder":index});
        let measured = match spawn(&vector) {
            Err(e) => {
                json!({"returnCode":null,"governancePassed":null,"succeeded":false,"cancelled":false,"cancellationAction":null,"receipt":null,
                "stderr":format!("{}: {}",benchmark_io::exception(&e),e),"receiptMetrics":unavailable("process_spawn_failed")})
            }
            Ok(mut child) => {
                let (o, action) = output(&mut child, cancel, LIMIT)?;
                let elapsed = rounded(ms(t.elapsed()));
                let receipt = serde_json::from_slice::<Value>(&o.stdout)
                    .ok()
                    .filter(Value::is_object)
                    .unwrap_or(Value::Null);
                let passed = &receipt["passed"];
                record["elapsedMs"] = json!(elapsed);
                json!({"returnCode":code(o.status),"governancePassed":passed,"succeeded":o.status.success()&&passed==true,"cancelled":action.is_some(),
                    "cancellationAction":action,"receipt":receipt,"stderr":tail(std::str::from_utf8(&o.stderr)?,4096),"receiptMetrics":metrics(&receipt)})
            }
        };
        if record.get("elapsedMs").is_none() {
            record["elapsedMs"] = json!(rounded(ms(t.elapsed())));
        }
        record
            .as_object_mut()
            .unwrap()
            .extend(measured.as_object().unwrap().clone());
        Ok(record)
    }
    pub fn scenario(
        &self,
        name: &str,
        jobs: &[Work],
        rounds: usize,
        cancel: bool,
    ) -> Result<Value> {
        let mut results = Vec::new();
        for round in 1..=rounds {
            results.push(self.round(name, jobs, round, cancel)?);
        }
        Ok(json!({"scenario":name,"roundCount":rounds,"concurrency":jobs.len(),"rounds":results}))
    }
    fn round(&self, name: &str, jobs: &[Work], number: usize, cancel: bool) -> Result<Value> {
        let label = format!("{name}-{number:03}");
        let gate = Barrier::new(jobs.len() + 1);
        let active = AtomicUsize::new(0);
        let maximum = AtomicUsize::new(0);
        let start = Instant::now();
        let values = std::thread::scope(|scope| -> Result<Vec<Value>> {
            let handles: Vec<_> = jobs
                .iter()
                .enumerate()
                .map(|(i, &work)| {
                    let (gate, active, maximum, label) = (&gate, &active, &maximum, &label);
                    scope.spawn(move || {
                        gate.wait();
                        let n = active.fetch_add(1, Ordering::SeqCst) + 1;
                        maximum.fetch_max(n, Ordering::SeqCst);
                        let r = self
                            .request(work, i, label, cancel)
                            .map_err(|e| e.to_string());
                        active.fetch_sub(1, Ordering::SeqCst);
                        r
                    })
                })
                .collect();
            gate.wait();
            handles
                .into_iter()
                .map(|h| Ok(h.join().map_err(|_| "request worker panicked")??))
                .collect()
        })?;
        let wall = rounded(ms(start.elapsed()));
        let successes = values.iter().filter(|r| r["succeeded"] == true).count();
        let counts: Option<Vec<_>> = values
            .iter()
            .map(|r| r["receiptMetrics"]["processesSpawned"]["value"].as_f64())
            .collect();
        let sum = counts.map(|a| a.iter().sum::<f64>());
        let total = sum.map(|n| {
            if n.fract() == 0.0 {
                json!(n as i64)
            } else {
                json!(n)
            }
        });
        Ok(
            json!({"round":number,"label":name,"requestOrder":(0..jobs.len()).collect::<Vec<_>>(),"requests":values,"observedRequestCount":jobs.len(),
            "successfulRequestCount":successes,"failedRequestCount":jobs.len()-successes,
            "executionCount":{"available":total.is_some(),"value":total,"reason":total.is_none().then_some("one_or_more_requests_missing_receipt_process_count")},
            "wallClockMs":wall,"perRequestLatency":latencies(values.iter().filter_map(|r|r["elapsedMs"].as_f64())),
            "queueWaitLatency":unavailable("CLI_does_not_expose_request_queue_timing"),"resourcePeaks":peaks(maximum.into_inner())}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_command_preserves_payload_identity() {
        let v = argv(
            Path::new("/runtime"),
            Path::new("/repo"),
            "/workload",
            Work::Quick,
        );
        assert_eq!(
            v,
            [
                "/runtime",
                "verify",
                "--repo",
                "/repo",
                "--command",
                "/workload",
                "--args=--workload,quick"
            ]
        );
    }
    #[cfg(unix)]
    #[test]
    fn timeout_terminates_the_owned_group_and_reaps_the_child() {
        use std::os::unix::process::CommandExt;
        let mut child = Command::new("sleep")
            .arg("10")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let id = rustix::process::Pid::from_raw(child.id() as i32).unwrap();
        let (out, action) = output(&mut child, false, Duration::from_millis(40)).unwrap();
        assert_eq!(action, Some("process_group_sigterm"));
        assert_eq!(code(out.status), -15);
        assert!(child.try_wait().unwrap().is_some());
        assert_eq!(
            rustix::process::test_kill_process_group(id),
            Err(rustix::io::Errno::SRCH)
        );
    }
}
