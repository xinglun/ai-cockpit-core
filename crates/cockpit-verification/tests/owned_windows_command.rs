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
        Ok("stderr") => eprintln!("owned diagnostic stderr exceeds the fixture ceiling"),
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
fn one_absolute_cutoff_stops_owned_child_and_prevents_next_launch() {
    use cockpit_verification::windows_owned_process::{
        output_windows_command_until, wait_windows_command_until,
    };
    let fixture = tempfile::tempdir().unwrap();
    let ready = fixture.path().join("ready");
    let start = Instant::now();
    let cutoff = start + Duration::from_secs(8);
    let bound = std::num::NonZeroUsize::new(4096).unwrap();
    let mut spinning = fixture_command("leader");
    spinning.env(READY, &ready);
    let error = output_windows_command_until(&mut spinning, cutoff, bound).unwrap_err();
    assert!(
        ready.is_file(),
        "owned descendant did not reach its actual fixture wait"
    );
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "cutoff only returned after the fixture's natural exit"
    );
    let late = fixture.path().join("late");
    let mut next = fixture_command("holder");
    next.env(READY, &late);
    assert_eq!(
        wait_windows_command_until(&mut next, cutoff)
            .unwrap_err()
            .kind(),
        io::ErrorKind::TimedOut
    );
    assert!(
        !late.exists(),
        "expired suite launched another Windows child"
    );
}

#[test]
fn native_git_probe_style_capture_refuses_a_truncated_stream() {
    use cockpit_verification::windows_owned_process::output_windows_command_until;
    let mut command = fixture_command("success");
    let result = output_windows_command_until(
        &mut command,
        Instant::now() + Duration::from_secs(10),
        std::num::NonZeroUsize::MIN,
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);

    use cockpit_verification::windows_owned_process::output_windows_command_until_with_limits;
    let cap = std::num::NonZeroUsize::new(4096).unwrap();
    let stdout_only = output_windows_command_until_with_limits(
        &mut fixture_command("success"),
        Instant::now() + Duration::from_secs(10),
        cap,
        std::num::NonZeroUsize::MIN,
    )
    .unwrap();
    assert!(stdout_only.status.success() && stdout_only.stderr.is_empty());
    let over_stderr = output_windows_command_until_with_limits(
        &mut fixture_command("stderr"),
        Instant::now() + Duration::from_secs(10),
        cap,
        std::num::NonZeroUsize::MIN,
    );
    assert_eq!(over_stderr.unwrap_err().kind(), io::ErrorKind::InvalidData);
}
