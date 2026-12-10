use super::*;
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

fn checkpoint_fixture() -> (tempfile::TempDir, VerificationExecutionCheckpoint) {
    let directory = tempfile::Builder::new()
        .prefix("checkpoint publication with spaces ")
        .tempdir()
        .expect("fixture");
    let root = fs::canonicalize(directory.path()).expect("canonical fixture root");
    fs::create_dir_all(root.join(".ai/evidence")).expect("evidence directory");
    let pinned_root =
        super::super::legacy_closeout_source::PinnedRoot::open(&root).expect("pin root");
    let evidence = pinned_root
        .directory()
        .expect("root capability")
        .open_dir(".ai/evidence")
        .expect("evidence capability");
    let checkpoint = VerificationExecutionCheckpoint {
        root,
        pinned_root,
        evidence,
        binding: serde_json::json!({"workItemId": "WI-CHECKPOINT-IO-FIXTURE"}),
    };
    (directory, checkpoint)
}

#[cfg(unix)]
#[test]
fn replaced_evidence_during_publish_is_not_a_success() {
    let (_directory, checkpoint) = checkpoint_fixture();
    let evidence = checkpoint.root.join(".ai/evidence");
    let retained = checkpoint.root.join(".ai/evidence-retained");
    let replace = evidence.clone();
    let destination = retained.clone();
    BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
        *pending = Some(Box::new(move |_| {
            fs::rename(&replace, &destination).expect("replace after the precheck");
            fs::create_dir(&replace).expect("new evidence directory");
        }));
    });
    let result = checkpoint.persist("execution_prepared", None, None);
    assert!(
        result.is_err(),
        "publication into a detached directory cannot report success"
    );
    assert!(
        result
            .expect_err("must fail")
            .to_string()
            .contains("execution checkpoint evidence directory changed")
    );
    assert_eq!(fs::read_dir(evidence).expect("current evidence").count(), 0);
    assert_eq!(
        fs::read_dir(retained)
            .expect("retained actual facts")
            .count(),
        1
    );
}
#[test]
fn an_observed_node_slot_conflict_is_local_only_when_activity_is_excluded() {
    for replace_folder in [false, true] {
        let (_directory, mut checkpoint) = checkpoint_fixture();
        let command = cockpit_verification::VerificationCommand::new(
            "failed-before-launch",
            checkpoint.root.join("absent-executable").to_str().unwrap(),
            Vec::new(),
            cockpit_verification::VerificationReusePolicy::NeverReuse,
        );
        checkpoint.binding["commands"] = serde_json::json!([{
            "nodeId": "failed-before-launch",
            "commandDigest": command.command_digest()
        }]);
        let actual = cockpit_verification::execute_bounded(vec![command], 1);
        let receipt = actual
            .as_ref()
            .expect("observe failed spawn as a node report");
        assert_eq!(receipt.processes_spawned, 0);
        assert_eq!(receipt.execution_records.len(), 1);
        assert!(!receipt.execution_records[0].spawned);
        assert!(!receipt.passed);

        let evidence = checkpoint.root.join(".ai/evidence");
        let target = evidence.clone();
        BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
            *pending = Some(Box::new(move |name| {
                if replace_folder {
                    fs::rename(&target, target.with_file_name("evidence-retained")).unwrap();
                    fs::create_dir(&target).unwrap();
                } else {
                    fs::write(target.join(name), b"retained conflicting bytes").unwrap();
                }
            }));
        });
        let error = checkpoint
            .observe(&actual)
            .expect_err("real checkpoint fault");
        assert_eq!(
            error.is_node_only_verification_checkpoint_failure(),
            !replace_folder
        );
        if !replace_folder {
            let mut entries = fs::read_dir(evidence).unwrap();
            let conflict = entries.next().unwrap().unwrap();
            assert_eq!(
                fs::read(conflict.path()).unwrap(),
                b"retained conflicting bytes"
            );
            assert!(entries.next().is_none());
        }
    }
}

#[test]
fn publication_conflict_keeps_existing_bytes_and_fails() {
    let (_directory, checkpoint) = checkpoint_fixture();
    let evidence = checkpoint.root.join(".ai/evidence");
    let target = evidence.clone();
    BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
        *pending = Some(Box::new(move |name| {
            fs::write(target.join(name), b"retained conflicting bytes").expect("conflict");
        }));
    });
    let result = checkpoint.persist("execution_prepared", None, None);
    assert!(
        result
            .expect_err("must not overwrite")
            .to_string()
            .contains("immutable receipt already exists")
    );
    let entries = fs::read_dir(evidence)
        .expect("retained evidence")
        .collect::<Result<Vec<_>, _>>()
        .expect("entries");
    assert_eq!(
        entries.len(),
        1,
        "temporary publication data must be removed"
    );
    assert_eq!(
        fs::read(entries[0].path()).expect("conflict bytes"),
        b"retained conflicting bytes"
    );
}

fn run_fault_child(mode: &str) {
    let executable = std::env::current_exe().expect("test executable");
    let command = cockpit_verification::VerificationCommand::new(
        "owned-checkpoint-io-fault",
        executable.to_str().expect("UTF-8 fixture executable"),
        vec![
            "--exact".into(),
            "lifecycle::execution_checkpoint_publication_tests::execution_checkpoint_fault_child"
                .into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ],
        cockpit_verification::VerificationReusePolicy::NeverReuse,
    )
    .with_environment(vec![(
        "AI_COCKPIT_WI1114_IO_FAULT_CHILD".into(),
        mode.into(),
    )])
    .with_timeout_seconds(5);
    let receipt = cockpit_verification::execute_bounded(vec![command], 1)
        .expect("bounded owned fixture execution");
    assert_eq!(receipt.processes_spawned, 1);
    assert_eq!(receipt.nodes_executed, 1);
    assert_eq!(receipt.execution_records.len(), 1);
    let record = &receipt.execution_records[0];
    let stdout = hex::decode(&record.stdout_hex).expect("stdout");
    let stderr = hex::decode(&record.stderr_hex).expect("stderr");
    assert!(
        receipt.passed,
        "{mode} fixture failed: {}\n{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    assert!(!record.timed_out && !record.stdout_truncated && !record.stderr_truncated);
    assert!(
        String::from_utf8_lossy(&stdout).contains(&format!("checkpoint fault observed: {mode}")),
        "a real child case must have executed"
    );
}

#[test]
fn actual_write_failure_cleans_temporary_data_and_fails() {
    run_fault_child("write");
}

#[test]
fn fifo_publication_conflict_is_bounded_and_cleans_temporary_data() {
    run_fault_child("fifo");
}

#[test]
fn actual_sync_setup_failure_is_not_reported_as_success() {
    run_fault_child("sync");
}

#[test]
fn execution_checkpoint_fault_child() {
    let Ok(mode) = std::env::var("AI_COCKPIT_WI1114_IO_FAULT_CHILD") else {
        return;
    };
    assert!(
        std::env::args().any(|argument| argument == "--exact"),
        "fault injection requires the isolated exact child case"
    );
    let (_directory, checkpoint) = checkpoint_fixture();
    let evidence = checkpoint.root.join(".ai/evidence");
    match mode.as_str() {
        "write" => {
            let mut limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            let (signal, result) = unsafe {
                assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit), 0);
                let signal = libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                assert_ne!(signal, libc::SIG_ERR);
                let reduced = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: limit.rlim_max,
                };
                assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &reduced), 0);
                let result = checkpoint.persist("execution_prepared", None, None);
                assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
                (signal, result)
            };
            unsafe {
                libc::signal(libc::SIGXFSZ, signal);
            }
            match result.expect_err("the real file write must fail") {
                ObserverError::Read { source, .. } => {
                    assert_eq!(source.raw_os_error(), Some(libc::EFBIG))
                }
                error => panic!("expected real EFBIG, got {error}"),
            }
            assert_eq!(fs::read_dir(&evidence).expect("evidence").count(), 0);
        }
        "fifo" => {
            let target = evidence.clone();
            BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
                *pending = Some(Box::new(move |name| {
                    let path = std::ffi::CString::new(target.join(name).as_os_str().as_bytes())
                        .expect("path");
                    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
                }));
            });
            assert!(
                checkpoint
                    .persist("execution_prepared", None, None)
                    .is_err()
            );
            let entries = fs::read_dir(&evidence)
                .expect("evidence")
                .collect::<Result<Vec<_>, _>>()
                .expect("entries");
            assert_eq!(
                entries.len(),
                1,
                "failed FIFO comparison must clean its temporary file"
            );
            assert!(!entries[0].file_type().expect("FIFO type").is_file());
        }
        "sync" => {
            assert_ne!(
                unsafe { libc::geteuid() },
                0,
                "permission fault needs an unprivileged fixture"
            );
            let original = fs::metadata(&evidence).expect("permissions").permissions();
            let target = evidence.clone();
            super::super::evidence_store::BEFORE_IMMUTABLE_DIRECTORY_SYNC.with_borrow_mut(
                |pending| {
                    *pending = Some(Box::new(move || {
                        fs::set_permissions(target, fs::Permissions::from_mode(0o0))
                            .expect("deny sync setup")
                    }));
                },
            );
            let result = checkpoint.persist("execution_prepared", None, None);
            fs::set_permissions(&evidence, original).expect("restore owned fixture permissions");
            match result.expect_err("real sync setup must fail") {
                ObserverError::Read { source, .. } => {
                    assert_eq!(source.raw_os_error(), Some(libc::EACCES))
                }
                error => panic!("expected real sync-setup EACCES, got {error}"),
            }
            assert_eq!(
                fs::read_dir(&evidence)
                    .expect("published fact retained")
                    .count(),
                1
            );
        }
        _ => panic!("unsupported private fault mode"),
    }
    println!("checkpoint fault observed: {mode}");
}
