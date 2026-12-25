#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

#[test]
fn doctor_reports_protocol_and_runtime_thin_repository_checks() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-doctor-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    let output = Command::new(binary)
        .args(["doctor", "--repo"])
        .arg(&directory)
        .arg("--json")
        .output()
        .expect("doctor");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["protocolVersion"], 1);
    assert_eq!(json["runtimeCodeInRepository"], false);
    assert_eq!(json["state"], "ok");
    assert_eq!(json["runtimeVersion"], env!("CARGO_PKG_VERSION"));
    let expected_digest = cockpit_core::Digest::sha256_bytes(
        &fs::read(binary).expect("read exact executable under test"),
    )
    .to_string();
    assert_eq!(json["runtimeDigest"], expected_digest);
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn status_rejects_unsupported_repository_protocol() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-status-protocol-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    fs::write(
        directory.join(".ai/cockpit.toml"),
        "protocol_version = 2\nrepository_id = \"invalid\"\n",
    )
    .expect("mutate protocol");
    let status = Command::new(binary)
        .args(["status", "--repo"])
        .arg(&directory)
        .output()
        .expect("status");
    assert!(!status.status.success());
    let doctor = Command::new(binary)
        .args(["doctor", "--repo"])
        .arg(&directory)
        .output()
        .expect("doctor");
    assert!(doctor.status.success());
    let doctor_json: serde_json::Value = serde_json::from_slice(&doctor.stdout).expect("JSON");
    assert_eq!(doctor_json["state"], "red");
    let reattach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("reattach");
    assert!(!reattach.status.success());
    fs::remove_dir_all(directory).expect("cleanup");
}
