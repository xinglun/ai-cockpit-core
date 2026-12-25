#![cfg(windows)]

use std::{
    fs, io,
    process::Command,
    time::{Duration, Instant},
};

const MODE: &str = "AI_COCKPIT_OWNED_WINDOWS_COMMAND_FIXTURE";
const READY: &str = "AI_COCKPIT_OWNED_WINDOWS_COMMAND_READY";

fn fixture_command(mode: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("test executable"));
    command
        .args(["--exact", "owned_command_fixture", "--nocapture"])
        .env(MODE, mode);
    command
}

#[test]
fn owned_command_fixture() {
    match std::env::var(MODE).as_deref() {
        Ok("leader") => {
            let mut child = fixture_command("holder")
                .spawn()
                .expect("spawn finite descendant with inherited capture pipes");
            assert!(child.wait().expect("wait for descendant").success());
        }
        Ok("holder") => {
            fs::write(std::env::var_os(READY).expect("ready marker"), b"ready").unwrap();
            std::thread::sleep(Duration::from_secs(60));
        }
        Ok("success") => println!("owned command completed"),
        Ok("large") => {
            use std::io::Write;
            std::io::stdout()
                .write_all(&vec![b'x'; 128 * 1024])
                .unwrap();
            std::io::stderr()
                .write_all(&vec![b'y'; 128 * 1024])
                .unwrap();
        }
        _ => {}
    }
}

#[test]
fn interruption_releases_an_owned_descendants_capture_pipes() {
    let fixture = tempfile::tempdir().unwrap();
    let ready = fixture.path().join("ready");
    let start = Instant::now();
    let result = cockpit_verification::output_owned_windows_command(
        fixture_command("leader").env(READY, &ready),
        || ready.is_file() || start.elapsed() >= Duration::from_secs(15),
    );
    assert!(ready.is_file(), "owned descendant did not start");
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert!(
        start.elapsed() < Duration::from_secs(45),
        "owned descendant kept the capture pipes open"
    );
}

#[test]
fn owned_capture_preserves_output_when_not_interrupted() {
    let output =
        cockpit_verification::output_owned_windows_command(&mut fixture_command("success"), || {
            false
        })
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("owned command completed"));
}

#[test]
fn owned_capture_preserves_full_large_streams() {
    let output =
        cockpit_verification::output_owned_windows_command(&mut fixture_command("large"), || false)
            .unwrap();
    assert!(output.status.success());
    assert!(
        output
            .stdout
            .windows(128 * 1024)
            .any(|bytes| bytes.iter().all(|byte| *byte == b'x'))
    );
    assert_eq!(output.stderr, vec![b'y'; 128 * 1024]);
}
