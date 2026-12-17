use super::*;
use cockpit_verification::{CapturedOutputStream, TaskOutputCaptureRecord};
use sha2::{Digest, Sha256};
use std::fs;

#[test]
fn shared_behavior_rejects_warning_output_after_successful_cargo_tests() {
    let fixture = tempfile::tempdir().unwrap();
    let id = "shared-warning-parity-fixture";
    let (stdout, stderr) = task_output_capture_paths(fixture.path(), id);
    let normal = "running 1 test\ntest observed ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    let stream = |bytes: &[u8]| CapturedOutputStream {
        bytes_written: bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(bytes)),
        complete: true,
        failure: None,
    };
    let run = |suffix: &str, err: &str, complete: bool| {
        let output = format!("{normal}{suffix}");
        fs::write(&stdout, &output).unwrap();
        fs::write(&stderr, err).unwrap();
        let mut record = TaskOutputCaptureRecord {
            max_bytes: 4096,
            stdout: stream(output.as_bytes()),
            stderr: stream(err.as_bytes()),
            complete: true,
        };
        record.stdout.complete = complete;
        let command = ["cargo", "test", "--lib", "--", "--exact", "observed"]
            .map(str::to_owned)
            .to_vec();
        captured_result::finish(id, fixture.path(), Some(&record), 0, Some(command), true)
    };
    assert_eq!(run("", "", true).unwrap().0, 0);
    for (suffix, err) in [
        ("warning: fixture stdout diagnostic\n", ""),
        ("", "warning: fixture stderr diagnostic\n"),
        ("[diagnostic truncated]\n", ""),
    ] {
        let failure = run(suffix, err, true).unwrap_err();
        assert!(
            failure.to_string().contains("quality gate rejected"),
            "{failure:#}"
        );
    }
    let incomplete = run("", "", false).unwrap_err();
    assert!(
        incomplete.to_string().contains("digest or completion"),
        "{incomplete:#}"
    );
}
