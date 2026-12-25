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
pub(super) fn fixture_child(mode: &str) -> Command {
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

#[cfg(test)]
mod tests {
    use super::*;

    const CHILD_PID_RECORD: &str = "COCKPIT_MEASURED_FIXTURE_PID_RECORD";

    fn observed_pid(record: &std::path::Path) -> io::Result<u32> {
        use std::io::Read as _;

        let mut bytes = Vec::new();
        std::fs::File::open(record)?
            .take(32)
            .read_to_end(&mut bytes)?;
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid child PID record");
        let digits = bytes.strip_suffix(b"\n").ok_or_else(invalid)?;
        if !matches!(digits, [b'1'..=b'9', ..])
            || digits.len() > 10
            || !digits.iter().all(u8::is_ascii_digit)
        {
            return Err(invalid());
        }
        std::str::from_utf8(digits)
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .ok_or_else(invalid)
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
                use std::io::Write as _;

                let record = std::env::var_os(CHILD_PID_RECORD).expect("private child PID record");
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(record)
                    .unwrap();
                writeln!(file, "{}", std::process::id()).unwrap();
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
        let temp = tempfile::tempdir().unwrap();
        let record = temp.path().join("child-pid");
        let mut command = fixture_child("allocate");
        command.env(CHILD_PID_RECORD, &record);
        let (output, bytes) = capture(&mut command, Duration::from_secs(3)).unwrap();
        assert!(output.status.success());
        assert_ne!(observed_pid(&record).unwrap(), std::process::id());
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert!(
                bytes.is_some_and(|peak| peak >= 16 * 1024 * 1024),
                "{bytes:?}"
            );
        } else {
            assert_eq!(bytes, None);
        }
        check_invalid_child_pid_records();
    }

    fn check_invalid_child_pid_records() {
        let temp = tempfile::tempdir().unwrap();
        let record = temp.path().join("child-pid");
        assert_eq!(
            observed_pid(&record).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        for invalid in [
            b"".as_slice(),
            b"0\n",
            b"01\n",
            b"42",
            b"42\n43\n",
            b"4294967296\n",
            b"42\nextra\n",
            &[b'9'; 256],
        ] {
            std::fs::write(&record, invalid).unwrap();
            assert_eq!(
                observed_pid(&record).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        std::fs::write(&record, b"42\n").unwrap();
        assert_eq!(observed_pid(&record).unwrap(), 42);
        let mut duplicate = fixture_child("allocate");
        duplicate.env(CHILD_PID_RECORD, &record);
        let (output, _) = capture(&mut duplicate, Duration::from_secs(3)).unwrap();
        assert!(
            !output.status.success(),
            "duplicate PID writer unexpectedly succeeded"
        );
        assert_eq!(
            observed_pid(&record).unwrap(),
            42,
            "duplicate PID writer changed the record"
        );
    }

    #[test]
    fn serial_capture_preserves_failure_deadline_and_unavailable_evidence() {
        let (failed, _) = capture(&mut fixture_child("failed"), Duration::from_secs(3)).unwrap();
        assert_eq!(failed.status.code(), Some(23));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            use std::os::unix::process::ExitStatusExt;
            let (signaled, _) =
                capture(&mut fixture_child("signaled"), Duration::from_secs(3)).unwrap();
            assert_eq!(signaled.status.signal(), Some(libc::SIGTERM));
        }
        let timeout = capture(&mut fixture_child("sleep"), Duration::from_millis(40)).unwrap_err();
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
