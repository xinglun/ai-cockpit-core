use super::{
    acquire_lifecycle_lock, record_resource_finalization, record_resource_finalization_locked,
};
use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use std::process::Command;

#[test]
fn different_work_item_locks_do_not_block_each_other() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&root)
        .output()
        .unwrap();
    crate::attach(&root).unwrap();
    let held = acquire_lifecycle_lock(&root, "WI-LOCK-A").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let other = acquire_lifecycle_lock(&root, "WI-LOCK-B");
        tx.send(other.is_ok()).unwrap();
    });
    let result = rx.recv_timeout(std::time::Duration::from_secs(5));
    drop(held);
    worker.join().unwrap();
    assert!(result.unwrap());
}
#[test]
fn public_finalization_waits_for_the_same_work_item_lifecycle_lock() {
    let directory = tempfile::tempdir().unwrap();
    Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(directory.path())
        .output()
        .unwrap();
    crate::attach(directory.path()).unwrap();
    let root = directory.path().canonicalize().unwrap();
    let id = "WI-LEGACY-LOCK";
    let held = acquire_lifecycle_lock(&root, id).unwrap();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        let runtime = RuntimeContext {
            runtime_version: "fixture".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"fixture"),
        };
        let result =
            record_resource_finalization(&root, id, &root.join("missing-input.json"), &runtime);
        done_tx.send(result.is_err()).unwrap();
    });
    started_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let returned_while_locked = done_rx
        .recv_timeout(std::time::Duration::from_millis(100))
        .is_ok();
    drop(held);
    if !returned_while_locked {
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        );
    }
    worker.join().unwrap();
    assert!(
        !returned_while_locked,
        "public finalization must acquire the same lifecycle lock before observing or publishing"
    );
}
#[test]
fn held_finalization_core_rejects_a_different_work_item_guard() {
    let directory = tempfile::tempdir().unwrap();
    Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(directory.path())
        .output()
        .unwrap();
    crate::attach(directory.path()).unwrap();
    let canonical_root = directory.path().canonicalize().unwrap();
    let guard = acquire_lifecycle_lock(&canonical_root, "WI-LOCK-OWNER").unwrap();
    let runtime = RuntimeContext {
        runtime_version: "fixture".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"fixture"),
    };
    let error = record_resource_finalization_locked(
        directory.path(),
        "WI-OTHER",
        &directory.path().join("missing.json"),
        &runtime,
        &guard,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("lifecycle_lock_subject_mismatch")
    );
}
