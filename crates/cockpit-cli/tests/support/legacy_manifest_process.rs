use super::{Fixture, read_json};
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
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        return;
    }
    let mut fixture = Fixture::new();
    let marker = fixture.path("timeout-child-too-late");
    #[cfg(target_os = "linux")]
    let published = fixture.path("child.json");
    let python = fixture.python.to_str().unwrap();
    #[cfg(not(target_os = "linux"))]
    let command = json!([
        python,
        "-c",
        r#"
import subprocess, sys, time
subprocess.Popen([sys.executable, "-c",
    "import pathlib,sys,time; time.sleep(2); pathlib.Path(sys.argv[1]).touch()", sys.argv[1]])
time.sleep(10)
"#,
        marker
    ]);
    #[cfg(target_os = "linux")]
    let command = json!([
        python,
        "-c",
        r#"
import json, os, pathlib, subprocess, sys, time
child = subprocess.Popen([sys.executable, "-c",
    "import pathlib,sys,time; time.sleep(2); pathlib.Path(sys.argv[1]).touch()", sys.argv[1]])
raw = pathlib.Path(f"/proc/{child.pid}/stat").read_text()
fields = raw.rsplit(") ", 1)[1].split()
assert int(fields[1]) == os.getpid()
path = pathlib.Path(sys.argv[2])
pending = path.with_suffix(".pending")
with pending.open("x", encoding="utf-8") as stream:
    json.dump({"pid": child.pid, "parent": os.getpid(), "group": int(fields[2]),
        "session": int(fields[3]), "parentSession": os.getsid(0), "start": fields[19]}, stream)
    stream.flush()
    os.fsync(stream.fileno())
os.replace(pending, path)
time.sleep(10)
"#,
        marker,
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
    let output = fixture
        .local_merge_runner(&manifest, &route, &path)
        .args(["--timeout-seconds", "0.2"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = read_json(&path);
    assert_eq!(report["gates"][0]["timedOut"], true);
    assert_eq!(report["gates"][0]["failureCode"], "gate_timeout");
    #[cfg(target_os = "linux")]
    assert_fixture_child_reaped(&published);
    thread::sleep(Duration::from_millis(2200));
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

#[cfg(not(unix))]
#[test]
fn legacy_sigterm_records_interruption() {
    let mut fixture = Fixture::new();
    let marker = fixture.path("interruption-started");
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([{
            "category": "fixture", "id": "fixture_interrupt", "minimumProfile": "light",
            "command": [fixture.python.to_str().unwrap(), "-c",
                "import pathlib,sys,time; pathlib.Path(sys.argv[1]).touch(); time.sleep(10)", marker],
        }]),
    );
    fixture.register_ordinary_pr_manifest(&manifest);
    let route = fixture.plan_stage(&manifest, "interrupt-route.json", "merge", None);
    let path = fixture.repository.join("target/interrupt-report.json");
    let runner = fixture.local_merge_runner(&manifest, &route, &path);
    let output = std::process::Command::new(&fixture.python)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .envs(
            runner
                .get_envs()
                .filter_map(|(name, value)| value.map(|value| (name, value))),
        )
        .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
        .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
        .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
        .args([
            "-c",
            r#"
import pathlib, signal, subprocess, sys, time

marker = pathlib.Path(sys.argv[1])
with subprocess.Popen(sys.argv[2:], stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
    for _ in range(30):
        if marker.exists():
            break
        time.sleep(0.1)
    assert marker.exists(), "interrupt fixture did not start"
    child.send_signal(signal.SIGTERM)
    out, err = child.communicate(timeout=5)
    assert child.returncode == 130, (out, err)
"#,
        ])
        .arg(&marker)
        .arg(runner.get_program())
        .args(runner.get_args())
        .output()
        .expect("run the legacy platform signal fixture");
    assert!(output.status.success(), "{output:?}");
    let report = read_json(&path);
    assert_eq!(report["state"], "interrupted");
    assert_eq!(report["gates"][0]["state"], "interrupted");
    assert_eq!(report["gates"][0]["failureCode"], "gate_interrupted");
}
