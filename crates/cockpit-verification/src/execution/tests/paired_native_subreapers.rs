use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;

const FIXTURE_SOURCE: &[u8] = include_bytes!("../../supervisor_native_fixture.rs");
const FIXTURE_LIMIT: u64 = 2 * 1024 * 1024;

fn verified_precompiled_fixture(
    mut file: std::fs::File,
    binary_sha256: &str,
    source_sha256: &str,
) -> Result<NativeSupervisorFixture, String> {
    if source_sha256 != format!("{:x}", Sha256::digest(FIXTURE_SOURCE)) {
        return Err("precompiled fixture does not identify the exact embedded Rust source".into());
    }
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("precompiled fixture must be a regular file".into());
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(FIXTURE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > FIXTURE_LIMIT
        || binary_sha256 != format!("{:x}", Sha256::digest(&bytes))
    {
        return Err("precompiled fixture byte limit or pinned SHA-256 failed".into());
    }
    if !cfg!(target_arch = "x86_64")
        || bytes.len() < 64
        || bytes[0..7] != *b"\x7fELF\x02\x01\x01"
        || !matches!(&bytes[16..18], [2 | 3, 0])
        || bytes[18..20] != [62, 0]
    {
        return Err("precompiled fixture must be an x86_64 little-endian ELF executable".into());
    }
    Ok(NativeSupervisorFixture::from_image(&bytes))
}

fn paired_fixture() -> NativeSupervisorFixture {
    let path = std::env::var_os("AI_COCKPIT_PAIRED_TEST_PRECOMPILED_ELF");
    match (
        option_env!("COCKPIT_PAIRED_TEST_ELF_SHA256"),
        option_env!("COCKPIT_PAIRED_TEST_SOURCE_SHA256"),
        path,
    ) {
        (None, None, None) => NativeSupervisorFixture::new(),
        (Some(binary), Some(source), Some(path)) => {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(path)
                .expect("open exact precompiled supervisor fixture");
            verified_precompiled_fixture(file, binary, source)
                .expect("verify privately pinned precompiled supervisor fixture")
        }
        _ => {
            panic!("precompiled paired fixture requires both build-time pins and an exact ELF path")
        }
    }
}

#[test]
fn precompiled_paired_fixture_refuses_unbound_or_non_executable_bytes() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let bytes = b"not an ELF file";
    std::io::Write::write_all(&mut file, bytes).unwrap();
    let source = format!("{:x}", Sha256::digest(FIXTURE_SOURCE));
    let digest = format!("{:x}", Sha256::digest(bytes));
    assert_eq!(
        verified_precompiled_fixture(file.reopen().unwrap(), &digest, "bad-source")
            .err()
            .unwrap(),
        "precompiled fixture does not identify the exact embedded Rust source"
    );
    assert_eq!(
        verified_precompiled_fixture(file.reopen().unwrap(), "bad-binary", &source)
            .err()
            .unwrap(),
        "precompiled fixture byte limit or pinned SHA-256 failed"
    );
    assert_eq!(
        verified_precompiled_fixture(file.reopen().unwrap(), &digest, &source)
            .err()
            .unwrap(),
        "precompiled fixture must be an x86_64 little-endian ELF executable"
    );
}

#[test]
fn timeout_reaps_one_dedicated_subreaper_lane_without_stopping_the_other() {
    const STOPPING: &str = "paired-stopping-lane";
    const SURVIVING: &str = "paired-surviving-lane";
    let fixture = paired_fixture();
    let sync = tempfile::tempdir().expect("paired lane rendezvous");
    let release = sync.path().join("release");
    let release_path = release.as_os_str().to_owned();
    let stop = fixture
        .command(STOPPING, "paired-detached-timeout")
        .with_timeout_seconds(2);
    let survive = fixture
        .command(SURVIVING, "paired-surviving-marker")
        .with_environment(vec![("PAIRED_RELEASE".into(), release_path)])
        .with_timeout_seconds(7);
    let original_deadline = Instant::now() + Duration::from_secs(12);
    let start: ProcessStartGate = Arc::new(move |_, spawn| {
        if original_deadline.saturating_duration_since(Instant::now()) < Duration::from_secs(9) {
            return Err("original paired fixture deadline cannot accommodate bounded work".into());
        }
        spawn()
    });
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let events = Arc::clone(&observed);
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![stop, survive],
        2,
        move |id, pid, started| {
            events.lock().unwrap().push((id.to_owned(), pid, started));
            if id == STOPPING && !started {
                std::fs::write(&release, b"stopping lane terminal").map_err(|e| e.to_string())?;
            }
            Ok(())
        },
        start,
        direct_test_supervisor(),
    )
    .expect("run real separately supervised fixture lanes");

    assert!(Instant::now() < original_deadline);
    assert!(!receipt.passed, "timed out lane cannot be promoted");
    assert_eq!(receipt.processes_spawned, 2);
    assert_eq!(receipt.max_concurrent_processes, 2);
    assert_eq!(receipt.execution_records.len(), 2);
    assert!(receipt.receipt_candidates.is_empty());
    let failed = receipt
        .execution_records
        .iter()
        .find(|r| r.node_id == STOPPING)
        .unwrap();
    let passed = receipt
        .execution_records
        .iter()
        .find(|r| r.node_id == SURVIVING)
        .unwrap();
    assert!(
        failed.timed_out && !failed.passed && failed.exit_code.is_none(),
        "{failed:?}"
    );
    assert!(
        failed.cleanup_uncertainty.is_none(),
        "cleanup uncertainty cannot be treated as reaped"
    );
    assert!(
        passed.passed && !passed.timed_out && passed.exit_code == Some(0),
        "{passed:?}"
    );
    assert!(passed.cleanup_uncertainty.is_none());
    assert!(!failed.stdout_truncated && !passed.stdout_truncated);

    let read_identity = |record: &VerificationExecutionRecord, count| {
        let output = decode_hex_bytes(&record.stdout_hex).unwrap();
        let identity = std::str::from_utf8(&output)
            .unwrap()
            .split_whitespace()
            .map(|field| field.parse::<u32>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            identity.len(),
            count,
            "exact supervisor, target, and optional detached PID"
        );
        identity
    };
    let stopped = read_identity(failed, 3);
    let survived = read_identity(passed, 2);
    let observed = observed.lock().unwrap();
    for (lane, identity) in [(STOPPING, &stopped), (SURVIVING, &survived)] {
        assert_eq!(
            observed
                .iter()
                .filter(|(id, pid, _)| id == lane && *pid == identity[1])
                .count(),
            2
        );
        assert_ne!(identity[0], std::process::id());
    }
    let index = |id, start| {
        observed
            .iter()
            .position(|(lane, _, entered)| lane == id && *entered == start)
            .unwrap()
    };
    assert!(index(SURVIVING, true) < index(STOPPING, false));
    assert!(index(STOPPING, false) < index(SURVIVING, false));
    assert_ne!(stopped[0], survived[0], "two distinct dedicated subreapers");
    for process in stopped.iter().chain(&survived) {
        assert!(
            !std::path::Path::new(&format!("/proc/{process}/stat")).exists(),
            "owned fixture process {process} was not reaped"
        );
    }
}
