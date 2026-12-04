#![cfg(target_os = "linux")]

use serde_json::json;
use std::{fs, io, process::Command, thread, time::Duration};

use super::{fixture, gate_receipts, run_rust_local_gates_with_tools};

const OWNER_MODE: &str = "COCKPIT_TEST_NATIVE_TIMEOUT_REAP_OWNER";
const TEST_NAME: &str = "rust_local_entry_reaps_manifest_timeout_child";

#[derive(Debug)]
struct Identity {
    pid: u32,
    parent: u32,
    group: u32,
    session: u32,
    start_ticks: u64,
}

fn identity(stat: &str) -> Identity {
    let (head, tail) = stat.rsplit_once(") ").expect("complete proc stat");
    let fields: Vec<_> = tail.split_whitespace().collect();
    Identity {
        pid: head
            .split_once(" (")
            .expect("proc stat PID")
            .0
            .parse()
            .unwrap(),
        parent: fields[1].parse().expect("proc stat parent"),
        group: fields[2].parse().expect("proc stat process group"),
        session: fields[3].parse().expect("proc stat session"),
        start_ticks: fields[19].parse().expect("proc stat start time"),
    }
}

fn assert_no_waitable_child(kind: libc::idtype_t, pid: libc::id_t) {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
    let result = unsafe {
        libc::waitid(
            kind,
            pid,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    assert_eq!(
        result, -1,
        "fixture owner still has the requested child: {pid}"
    );
    assert_eq!(
        io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

struct Subreaper(libc::c_int);

impl Subreaper {
    fn enable() -> Self {
        let mut original = 0;
        let get = unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut original) };
        assert_eq!(get, 0, "read fixture subreaper state");
        Self::set(1);
        Self(original)
    }

    fn set(state: libc::c_int) {
        assert_eq!(
            unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, state) },
            0,
            "set fixture subreaper state"
        );
    }
}

impl Drop for Subreaper {
    fn drop(&mut self) {
        Self::set(self.0);
    }
}

#[test]
fn rust_local_entry_reaps_manifest_timeout_child() {
    if std::env::var_os(OWNER_MODE).is_none() {
        let module_name = module_path!().split_once("::").expect("test module path").1;
        let name = format!("{module_name}::{TEST_NAME}");
        let output = Command::new(std::env::current_exe().expect("current test binary"))
            .args(["--exact", &name, "--nocapture"])
            .env(OWNER_MODE, "1")
            .output()
            .expect("run isolated timeout fixture owner");
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "isolated fixture owner: {output:?}"
        );
        return;
    }

    let root = fixture(
        r#"set -eu
(sleep 2; : > target/timeout-child-too-late) &
child=$!
{
    IFS= read -r parent_stat < "/proc/$$/stat"
    IFS= read -r child_stat < "/proc/$child/stat"
    printf '%s\n%s\n%s\n' "$child" "$parent_stat" "$child_stat"
} > target/timeout-process-identities
wait "$child""#,
        "printf unexpected > target/dependent-started",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    assert_no_waitable_child(libc::P_ALL, 0);
    let _owner = Subreaper::enable();
    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "timeout-reap",
        "HEAD~1",
        &manifest,
        1,
        &["sleep"],
        None,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    assert_eq!(report["gates"][0]["timedOut"], true);
    assert_eq!(report["gates"][0]["failureCode"], "gate_timeout");
    assert_eq!(report["gates"][1]["state"], "blocked");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    let receipts = gate_receipts(&root, "timeout-reap", &report);
    assert_eq!(receipts[0]["state"], "failed");
    assert_eq!(
        receipts[0]["route"]["receiptDigest"],
        report["route"]["receiptDigest"]
    );

    let identities = fs::read_to_string(root.path().join("target/timeout-process-identities"))
        .expect("fixture gate published its own live child identity");
    let lines: Vec<_> = identities.lines().collect();
    assert_eq!(lines.len(), 3);
    let child_id: u32 = lines[0].parse().expect("fixture shell child PID");
    let gate = identity(lines[1]);
    let child = identity(lines[2]);
    assert_eq!(child.pid, child_id);
    assert_ne!(child.pid, gate.pid);
    assert_ne!(child.pid, std::process::id());
    assert_eq!(child.parent, gate.pid);
    assert_eq!(child.group, gate.pid);
    assert_eq!(child.session, gate.session);

    match fs::read_to_string(format!("/proc/{}/stat", child.pid)) {
        Ok(current) => assert_ne!(
            identity(&current).start_ticks,
            child.start_ticks,
            "fixture child still exists after native timeout cleanup"
        ),
        Err(error) => assert_eq!(error.kind(), io::ErrorKind::NotFound),
    }
    thread::sleep(Duration::from_millis(2200));
    assert!(!root.path().join("target/timeout-child-too-late").exists());
    assert!(!root.path().join("target/dependent-started").exists());
    assert_no_waitable_child(libc::P_PID, child.pid);
}
