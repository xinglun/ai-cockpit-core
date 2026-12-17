use serde_json::{Value, json};
use std::{
    io,
    process::{Command, Output},
    time::Duration,
};

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn capture(command: &mut Command, limit: Duration) -> io::Result<(Output, Option<u64>)> {
    use std::process::Stdio;

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let result =
        super::benchmark_io::Pipes::new(&mut child)
            .wait_with_status(&mut child, limit, |child| observe_child(child.id()));
    if let Err(error) = &result
        && error.raw_os_error() != Some(libc::ECHILD)
    {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn capture(command: &mut Command, limit: Duration) -> io::Result<(Output, Option<u64>)> {
    super::benchmark_io::capture(command, limit).map(|output| (output, None))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn observe_child(pid: u32) -> io::Result<Option<(std::process::ExitStatus, Option<u64>)>> {
    use std::os::unix::process::ExitStatusExt;

    let pid = libc::pid_t::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut status = 0;
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    let observed = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, usage.as_mut_ptr()) };
    match observed {
        0 => Ok(None),
        -1 => {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                Ok(None)
            } else {
                Err(error)
            }
        }
        observed if observed == pid => {
            let usage = unsafe { usage.assume_init() };
            #[cfg(target_os = "linux")]
            let units = 1024;
            #[cfg(target_os = "macos")]
            let units = 1;
            let peak = u64::try_from(usage.ru_maxrss)
                .ok()
                .filter(|value| *value > 0)
                .and_then(|value| value.checked_mul(units));
            Ok(Some((std::process::ExitStatus::from_raw(status), peak)))
        }
        _ => Err(io::Error::from_raw_os_error(libc::ECHILD)),
    }
}

pub(super) fn sample(peak: Option<u64>) -> Value {
    peak.map_or_else(
        || super::host::unavailable("waited_child_rusage_peak_resident_bytes_unavailable"),
        |bytes| json!({"available":true,"value":bytes,"scope":"kernel_rusage_for_exact_waited_cli_child","mayIncludeReapedDescendantMaximum":true,"aggregateProcessTreePeak":false}),
    )
}

pub(super) fn peak_for_samples(samples: &[Value]) -> Value {
    fn observed_max(samples: &[Value]) -> Option<(u64, usize)> {
        let mut peak = 0;
        let mut count = 0;
        for batch in samples {
            for row in batch["measurementRecords"].as_array()? {
                if !matches!(row["kind"].as_str(), Some("first" | "warm")) || row["valid"] != true {
                    continue;
                }
                let observed = &row["waitedChildPeakResidentBytes"];
                if observed["available"] != true
                    || observed["scope"] != "kernel_rusage_for_exact_waited_cli_child"
                {
                    return None;
                }
                peak = peak.max(observed["value"].as_u64().filter(|value| *value != 0)?);
                count += 1;
            }
        }
        (count > 0).then_some((peak, count))
    }
    observed_max(samples).map_or_else(
        || super::host::unavailable("missing_exact_waited_child_memory_evidence"),
        |(peak, count)| {
            json!({
                "available":true, "value":peak, "sampleCount":count,
                "scope":"maximum_waited_child_rusage_peak_over_valid_measured_samples",
            "mayIncludeReapedDescendantMaximum": true, "aggregateProcessTreePeak": false
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "direct_child_memory::tests::native_memory_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("COCKPIT_MEASURED_FIXTURE_MODE", mode);
        command
    }

    #[test]
    #[ignore = "child fixture invoked only by measured capture test"]
    fn native_memory_fixture() {
        match std::env::var("COCKPIT_MEASURED_FIXTURE_MODE").as_deref() {
            Ok("allocate") => {
                let mut bytes = vec![0u8; 16 * 1024 * 1024];
                for offset in (0..bytes.len()).step_by(4096) {
                    bytes[offset] = 42;
                }
                use std::io::Write;

                writeln!(
                    io::stdout().lock(),
                    "\nmeasurement-fixture-child:{}",
                    std::process::id()
                )
                .unwrap();
                std::hint::black_box(bytes);
            }
            Ok("failed") => std::process::exit(23),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Ok("signaled") => {
                unsafe { libc::raise(libc::SIGTERM) };
                std::process::exit(24);
            }
            Ok("sleep") => std::thread::sleep(Duration::from_secs(30)),
            _ => panic!("missing explicit measured fixture mode"),
        }
    }

    #[test]
    fn serial_peak_memory_binds_to_the_single_actual_child() {
        for threads in ["1", "2"] {
            let mut command = child("allocate");
            command.env("RUST_TEST_THREADS", threads);
            let (output, bytes) = capture(&mut command, Duration::from_secs(3)).unwrap();
            assert!(output.status.success());
            let text = String::from_utf8(output.stdout).unwrap();
            let children: Vec<_> = text
                .lines()
                .filter_map(|line| line.strip_prefix("measurement-fixture-child:"))
                .map(|pid| pid.parse::<u32>().unwrap())
                .collect();
            assert_eq!(children.len(), 1, "RUST_TEST_THREADS={threads}: {text:?}");
            assert_ne!(children[0], std::process::id());
            if cfg!(any(target_os = "linux", target_os = "macos")) {
                assert!(
                    bytes.is_some_and(|peak| peak >= 16 * 1024 * 1024),
                    "{bytes:?}"
                );
            } else {
                assert_eq!(bytes, None);
            }
        }
    }

    #[test]
    fn serial_capture_preserves_failure_deadline_and_unavailable_evidence() {
        let (failed, _) = capture(&mut child("failed"), Duration::from_secs(3)).unwrap();
        assert_eq!(failed.status.code(), Some(23));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            use std::os::unix::process::ExitStatusExt;
            let (signaled, _) = capture(&mut child("signaled"), Duration::from_secs(3)).unwrap();
            assert_eq!(signaled.status.signal(), Some(libc::SIGTERM));
        }
        let timeout = capture(&mut child("sleep"), Duration::from_millis(40)).unwrap_err();
        assert_eq!(timeout.kind(), io::ErrorKind::TimedOut);
        let batch = |size| {
            json!({"measurementRecords":[
                {"kind":"warmup","valid":true,"waitedChildPeakResidentBytes":sample(None)},
                {"kind":"warm","valid":true,"waitedChildPeakResidentBytes":sample(size)}
            ]})
        };
        assert_eq!(sample(None)["available"], false);
        assert_eq!(peak_for_samples(&[batch(Some(512))])["value"], 512);
        assert_eq!(
            peak_for_samples(&[batch(Some(512)), batch(None)])["available"],
            false
        );
    }
}
