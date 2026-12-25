#[cfg(windows)]
#[path = "gate_cleanup_assertions.rs"]
mod gate_cleanup_assertions;
use super::{Fixture, read_json};
#[cfg(windows)]
use gate_cleanup_assertions::assert_unconfirmed_windows_cleanup;
use serde_json::json;
#[cfg(target_os = "linux")]
use std::{fs, path::Path, time::Instant};
use std::{thread, time::Duration};

#[cfg(target_os = "linux")]
use std::process::Command;

#[test]
fn legacy_timeout_reaps_fixture_grandchild() {
    #[cfg(target_os = "linux")]
    const OWNER: &str = "COCKPIT_TEST_LEGACY_TIMEOUT_OWNER";
    #[cfg(target_os = "linux")]
    if std::env::var_os(OWNER).is_none() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "legacy_manifest_process::legacy_timeout_reaps_fixture_grandchild",
                "--nocapture",
            ])
            .env(OWNER, "1")
            .output()
            .unwrap();
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        return;
    }
    const CLEANUP_TIMEOUT_SECONDS: u64 = 5;
    const LATE_MARKER_SECONDS: u64 = 7;
    let mut fixture = Fixture::new();
    let marker = fixture.path("timeout-child-too-late");
    #[cfg(target_os = "linux")]
    let published = fixture.path("child.json");
    let child = fixture.gate_process();
    #[cfg(not(target_os = "linux"))]
    let command = json!([
        child,
        "timeout-parent",
        marker,
        LATE_MARKER_SECONDS.to_string()
    ]);
    #[cfg(target_os = "linux")]
    let command = json!([
        child,
        "timeout-parent",
        marker,
        LATE_MARKER_SECONDS.to_string(),
        published
    ]);
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([{
            "category": "fixture", "id": "fixture_timeout", "minimumProfile": "light",
            "command": command,
        }]),
    );
    fixture.register_ordinary_pr_manifest(&manifest);
    let route = fixture.plan_stage(&manifest, "timeout-route.json", "merge", None);
    let path = fixture.repository.join("target/timeout-report.json");
    #[cfg(target_os = "linux")]
    assert!(owned_children().is_empty());
    #[cfg(target_os = "linux")]
    let _owner = Subreaper::enable();
    #[cfg(target_os = "linux")]
    let started = Instant::now();
    #[cfg(target_os = "linux")]
    eprintln!("local_gate.in deadline_seconds={CLEANUP_TIMEOUT_SECONDS}");
    let output = fixture
        .local_merge_runner(&manifest, &route, &path)
        .args(["--timeout-seconds", &CLEANUP_TIMEOUT_SECONDS.to_string()])
        .output()
        .unwrap();
    #[cfg(target_os = "linux")]
    {
        let trace = fs::read_to_string(published.with_extension("trace"));
        eprintln!(
            "local_gate.out elapsed_us={} status={:?} identity={} pending={} trace={trace:?}",
            started.elapsed().as_micros(),
            output.status.code(),
            published.exists(),
            published.with_extension("pending").exists(),
        );
        eprintln!("local_gate.output: {output:?}");
    }
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = read_json(&path);
    #[cfg(target_os = "linux")]
    eprintln!(
        "local_gate.report timeout={} failure={} exit={} cleanup_uncertain={}",
        report["gates"][0]["timedOut"],
        report["gates"][0]["failureCode"],
        report["gates"][0]["exitCode"],
        report["gates"][0]["cleanupUncertain"],
    );
    assert_eq!(report["gates"][0]["timedOut"], true);
    #[cfg(windows)]
    assert_unconfirmed_windows_cleanup(&report, "failed");
    #[cfg(not(windows))]
    assert_eq!(report["gates"][0]["failureCode"], "gate_timeout");
    #[cfg(target_os = "linux")]
    assert_fixture_child_reaped(&published);
    thread::sleep(Duration::from_secs(LATE_MARKER_SECONDS) + Duration::from_millis(200));
    assert!(!marker.exists(), "timed-out gate leaked a child process");
    #[cfg(target_os = "linux")]
    assert!(
        owned_children().is_empty(),
        "fixture owner still has a child"
    );
}

#[cfg(target_os = "linux")]
fn assert_fixture_child_reaped(published: &Path) {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(published)
        .expect("read isolated fixture identity");
    let metadata = file.metadata().unwrap();
    assert!(metadata.is_file() && (1..=4096).contains(&metadata.len()));
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes.len() as u64, metadata.len());
    let identity: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(identity.as_object().unwrap().len(), 6);
    let pid: libc::pid_t = identity["pid"].as_u64().unwrap().try_into().unwrap();
    let parent = identity["parent"].as_u64().unwrap();
    assert!(pid > 0 && parent > 0);
    assert_ne!(pid as u64, parent);
    assert_ne!(pid as u32, std::process::id());
    assert_eq!(identity["group"], parent);
    assert_eq!(identity["session"], identity["parentSession"]);
    let session = identity["session"].as_u64().unwrap();
    assert!(session > 0);

    let process = std::path::PathBuf::from(format!("/proc/{pid}"));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs::read_to_string(process.join("stat")) {
            Ok(stat) => {
                let fields: Vec<_> = stat
                    .rsplit_once(") ")
                    .unwrap()
                    .1
                    .split_whitespace()
                    .collect();
                assert_eq!(fields[19], identity["start"].as_str().unwrap());
                assert_eq!(fields[1], std::process::id().to_string());
                assert_eq!(fields[2], parent.to_string());
                assert_eq!(fields[3], session.to_string());
                if fields[0] == "Z" {
                    assert_eq!(owned_children(), [pid]);
                    let mut status = 0;
                    assert_eq!(
                        unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) },
                        pid
                    );
                    assert!(libc::WIFSIGNALED(status));
                    assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !process.exists() => {
                assert!(owned_children().is_empty());
                break;
            }
            Err(error) => panic!("read fixture child identity: {error}"),
        }
        assert!(
            Instant::now() < deadline,
            "timed-out fixture child was not terminated and reaped"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
fn owned_children() -> Vec<libc::pid_t> {
    let owner = std::process::id().to_string();
    let mut children = Vec::new();
    for entry in fs::read_dir("/proc").unwrap() {
        let entry = entry.unwrap();
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        let stat = match fs::read_to_string(entry.path().join("stat")) {
            Ok(stat) => stat,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && !entry.path().exists() =>
            {
                continue;
            }
            Err(error) => panic!("read active process identity: {error}"),
        };
        let (_, fields) = stat.rsplit_once(") ").expect("complete process stat");
        if fields.split_whitespace().nth(1) == Some(owner.as_str()) {
            children.push(pid);
        }
    }
    children
}

#[cfg(target_os = "linux")]
struct Subreaper(libc::c_int);

#[cfg(target_os = "linux")]
impl Subreaper {
    fn enable() -> Self {
        let mut original = 0;
        assert_eq!(
            unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut original) },
            0
        );
        assert_eq!(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) }, 0);
        Self(original)
    }
}

#[cfg(target_os = "linux")]
impl Drop for Subreaper {
    fn drop(&mut self) {
        assert_eq!(
            unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, self.0) },
            0
        );
    }
}

#[cfg(windows)]
#[test]
fn legacy_console_interrupt_records_interruption() {
    use std::{
        fs::File,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::Instant,
    };
    use windows_sys::Win32::System::{
        Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent},
        Threading::{CREATE_NEW_CONSOLE, CREATE_NEW_PROCESS_GROUP},
    };

    const CONTROLLER: &str = "COCKPIT_TEST_LEGACY_CONSOLE_CONTROLLER";
    if std::env::var_os(CONTROLLER).is_none() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "legacy_manifest_process::legacy_console_interrupt_records_interruption",
                "--nocapture",
            ])
            .env(CONTROLLER, "1")
            .creation_flags(CREATE_NEW_CONSOLE)
            .output()
            .expect("start isolated Windows test console");
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        return;
    }
    let mut fixture = Fixture::new();
    let marker = fixture.path("interruption-started");
    let process = fixture.gate_process();
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([{
            "category": "fixture", "id": "fixture_interrupt", "minimumProfile": "light",
            "command": [process, "mark-and-wait", marker],
        }]),
    );
    fixture.register_ordinary_pr_manifest(&manifest);
    let route = fixture.plan_stage(&manifest, "interrupt-route.json", "merge", None);
    let report_path = fixture.repository.join("target/interrupt-report.json");
    let stderr_path = fixture.path("interrupt-stderr");
    let mut child = fixture
        .local_merge_runner(&manifest, &route, &report_path)
        .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
        .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
        .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
        .creation_flags(CREATE_NEW_PROCESS_GROUP)
        .stdout(Stdio::null())
        .stderr(File::create(&stderr_path).unwrap())
        .spawn()
        .expect("start native Windows interruption fixture");
    let send_deadline = Instant::now() + Duration::from_secs(3);
    while !marker.exists() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("interrupt fixture exited before its gate started: {status}");
        }
        if Instant::now() >= send_deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("interrupt fixture did not start");
        }
        thread::sleep(Duration::from_millis(10));
    }
    if unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) } == 0 {
        let error = std::io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        panic!("could not signal the isolated Windows child group: {error}");
    }
    let completion_deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= completion_deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("interrupted Windows gate did not exit");
        }
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(
        status.code(),
        Some(130),
        "{}",
        std::fs::read_to_string(stderr_path).unwrap()
    );
    let report = read_json(&report_path);
    assert_eq!(report["state"], "interrupted");
    assert_eq!(report["gates"][0]["state"], "interrupted");
    assert_unconfirmed_windows_cleanup(&report, "interrupted");
}
