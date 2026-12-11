use super::{ReadMode, WriterPurpose, acquire_for, file_identity, shared_subject};
use crate::{ObserverError, WorkItemStartOptions, attach, start_work_item_with_options};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

const TARGET: &str = "WI-WRITER-BOUNDED";
const DISJOINT: &str = "WI-WRITER-DISJOINT";

thread_local! {
    pub(super) static WRITER_WAIT_LIMIT: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

thread_local! {
    static ON_OCCUPIED: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn notify_occupied() {
    if let Some(notify) = ON_OCCUPIED.take() {
        notify();
    }
}

fn repo() -> tempfile::TempDir {
    repo_with_baseline(false)
}

fn repo_with_baseline(commit_baseline: bool) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .unwrap();
    assert!(status.success());
    if commit_baseline {
        let hooks = root.join(".git/fixture-hooks");
        fs::create_dir(&hooks).unwrap();
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Synthetic Test",
                "-c",
                "user.email=synthetic@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "-c",
            ])
            .arg(format!("core.hooksPath={}", hooks.display()))
            .args(["commit", "--allow-empty", "-qm", "synthetic lock baseline"])
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    attach(root).unwrap();
    for (wi, target) in [(TARGET, "target.md"), (DISJOINT, "other.md")] {
        start_work_item_with_options(
            root,
            wi,
            "Bounded writer fixture",
            "One durable start",
            &[target.into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    temp
}

fn lock_path(root: &Path, id: &str) -> PathBuf {
    root.join(".ai/locks").join(format!("{id}.lifecycle.lock"))
}

fn open_existing_lock(path: &Path) -> File {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap()
}

fn records(root: &Path, held: Option<(&Path, &File)>) -> BTreeMap<PathBuf, Vec<u8>> {
    fn scan(
        relative: &Path,
        root: &Path,
        held: Option<(&Path, &File)>,
        output: &mut BTreeMap<PathBuf, Vec<u8>>,
    ) {
        for entry in fs::read_dir(root.join(relative)).unwrap() {
            let entry = entry.unwrap();
            let key = relative.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                scan(&key, root, held, output);
            } else if entry.file_type().unwrap().is_file() {
                let path = entry.path();
                let bytes = match held {
                    Some((held_path, mut owner)) if path == held_path => {
                        assert_eq!(
                            file_identity(&path, owner).unwrap(),
                            file_identity(&path, &open_existing_lock(&path)).unwrap()
                        );
                        owner.rewind().unwrap();
                        let mut bytes = Vec::new();
                        owner.read_to_end(&mut bytes).unwrap();
                        bytes
                    }
                    _ => fs::read(&path).unwrap(),
                };
                output.insert(key, bytes);
            }
        }
    }
    let mut output = BTreeMap::new();
    scan(Path::new(".ai"), root, held, &mut output);
    output
}

#[test]
fn occupied_writer_returns_a_scoped_retry_without_touching_the_held_work_item() {
    let directory = repo();
    let root = directory.path().canonicalize().unwrap();
    let lock_file = lock_path(&root, TARGET);
    let owner = open_existing_lock(&lock_file);
    owner.lock().unwrap();
    let expected_identity = file_identity(&lock_file, &owner).unwrap();
    let before = records(&root, Some((&lock_file, &owner)));

    let (disjoint, observed_other) = mpsc::channel();
    let other_root = root.clone();
    let sibling = std::thread::spawn(move || {
        let acquired = acquire_for(&other_root, DISJOINT, WriterPurpose::Competing).is_ok();
        disjoint.send(acquired).unwrap();
    });
    let (started, observe_start) = mpsc::channel();
    let (reported, refused) = mpsc::channel();
    let contested_root = root.clone();
    let contender = std::thread::spawn(move || {
        WRITER_WAIT_LIMIT.set(Some(Duration::from_millis(35)));
        started.send(()).unwrap();
        for purpose in [
            WriterPurpose::Competing,
            WriterPurpose::ExactFinish,
            WriterPurpose::TerminateAuthority,
        ] {
            let status = match acquire_for(&contested_root, TARGET, purpose) {
                Err(ObserverError::State { path, message }) => Some((path, message)),
                _ => None,
            };
            if reported.send(status).is_err() {
                return;
            }
        }
    });
    observe_start.recv_timeout(Duration::from_secs(2)).unwrap();
    let other_ok = observed_other.recv_timeout(Duration::from_secs(2));
    let observations = (0..3)
        .map_while(|_| refused.recv_timeout(Duration::from_millis(650)).ok())
        .collect::<Vec<_>>();
    let busy_status = shared_subject(&root, TARGET, ReadMode::PublicStatus).err();
    let during = records(&root, Some((&lock_file, &owner)));
    let while_held = open_existing_lock(&lock_file).try_lock();
    owner.unlock().unwrap();
    drop(refused);
    contender.join().unwrap();
    sibling.join().unwrap();

    assert_eq!(
        observations.len(),
        3,
        "the ordinary, exact-finish and termination writers must each return before the existing owner releases"
    );
    assert!(other_ok.unwrap());
    assert!(matches!(
        busy_status,
        Some(ObserverError::State { message, .. }) if message == "verification_publication_busy"
    ));
    assert!(matches!(while_held, Err(std::fs::TryLockError::WouldBlock)));
    assert_eq!(during, before);
    for refusal in observations {
        let (path, message) = refusal.expect("typed busy refusal");
        assert!(!path.is_absolute());
        assert!(message.contains("lifecycle_writer_busy"));
        assert!(message.contains("work-item status"));
        assert!(message.contains("retry the same"));
    }
    let recovered = acquire_for(&root, TARGET, WriterPurpose::ExactFinish)
        .expect("same exact operation can reacquire after the legitimate owner releases");
    recovered.0.require_subject(&root, TARGET).unwrap();
    assert_eq!(
        file_identity(&lock_file, &open_existing_lock(&lock_file)).unwrap(),
        expected_identity
    );
    drop(recovered);
    assert_eq!(records(&root, None), before);
}

fn assert_runtime_admission_rechecked_in_the_same_contended_call(action: &str) {
    let directory = repo_with_baseline(true);
    let root = directory.path().canonicalize().unwrap();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "9.8.7-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"same-contended-call-fixture"),
    };
    let contract = root.join(format!(".ai/work-items/active/{TARGET}.contract.json"));
    crate::preflight_work_item_with_runtime_report(&root, &contract, &runtime).unwrap();
    let summary_path = root.join(format!(".ai/work-items/active/{TARGET}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    let contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
    let controls = serde_json::json!({
        "decisionEvidence": {
            "schemaVersion": 1,
            "decisionId": "same-contended-call-review",
            "decision": "confirm_review",
            "workItemId": TARGET,
            "repositoryId": crate::repository_id(&root),
            "contractDigest": cockpit_protocol::digest_json(&contract_value).unwrap(),
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": "2026-09-27T00:00:00Z",
            "recordedBy": "human:owner",
            "reason": "same contended call must not write after closure"
        }
    });

    let lock_file = lock_path(&root, TARGET);
    let owner = open_existing_lock(&lock_file);
    owner.lock().unwrap();
    let before = records(&root, Some((&lock_file, &owner)));
    let (occupied, observe_occupied) = mpsc::channel();
    let (continue_call, resume_call) = mpsc::channel();
    let worker_root = root.clone();
    let operation = action.to_owned();
    let worker = std::thread::spawn(move || {
        ON_OCCUPIED.set(Some(Box::new(move || {
            occupied.send(()).unwrap();
            resume_call.recv_timeout(Duration::from_secs(6)).unwrap();
        })));
        match operation.as_str() {
            "run_preflight" => {
                crate::preflight_work_item_with_runtime_report(&worker_root, &contract, &runtime)
                    .map(|_| ())
            }
            "record_governance_controls" => {
                crate::record_work_item_governance_controls_with_runtime(
                    &worker_root,
                    TARGET,
                    &controls,
                    &runtime,
                )
                .map(|_| ())
            }
            _ => unreachable!("unexpected operation {operation}"),
        }
    });
    if let Err(error) = observe_occupied.recv_timeout(Duration::from_secs(4)) {
        drop(owner);
        drop(continue_call);
        let result = worker.join();
        panic!("the original call did not observe a real held lock: {error}; {result:?}");
    }
    let unchanged_while_contended = records(&root, Some((&lock_file, &owner))) == before;
    summary["state"] = "closed".into();
    summary["preflightState"] = "closed-sentinel".into();
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    let exact_terminal_records = records(&root, Some((&lock_file, &owner)));
    drop(owner);
    continue_call.send(()).unwrap();
    let refused = worker
        .join()
        .unwrap()
        .expect_err("the original now-stale call must refuse");
    assert!(unchanged_while_contended);
    assert!(
        refused.to_string().contains(&format!(
            "action admission rejected requested action \"{action}\""
        )),
        "{refused}"
    );
    assert_eq!(records(&root, None), exact_terminal_records);
}

#[test]
fn preflight_rechecks_current_admission_in_the_same_contended_call() {
    assert_runtime_admission_rechecked_in_the_same_contended_call("run_preflight");
}

#[test]
fn governance_controls_rechecks_current_admission_in_the_same_contended_call() {
    assert_runtime_admission_rechecked_in_the_same_contended_call("record_governance_controls");
}
