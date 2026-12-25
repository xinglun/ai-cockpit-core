use super::*;

#[test]
#[ignore = "requires AI_COCKPIT_TEST_CLI to name the freshly built CLI"]
fn independent_cli_requests_cleanup_from_real_owner() {
    struct OwnChild(Child);
    impl Drop for OwnChild {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }
    let cli = std::env::var_os("AI_COCKPIT_TEST_CLI").expect("explicit CLI path");
    let root = fixture_root();
    let run = |program: &str, args: &[&str]| {
        let output = Command::new(program)
            .args(args)
            .current_dir(&root)
            .output()
            .expect("fixture command");
        assert!(
            output.status.success(),
            "{program} {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run("git", &["init", "-q"]);
    run("git", &["config", "user.email", "test@example.invalid"]);
    run("git", &["config", "user.name", "Test"]);
    std::fs::write(root.join("README.md"), "owner fixture\n").expect("baseline");
    run("git", &["add", "README.md"]);
    run("git", &["commit", "-qm", "owner fixture"]);
    let cli = cli.to_string_lossy();
    let root_arg = root.to_string_lossy();
    run(&cli, &["attach", "--repo", &root_arg]);
    let wi = "WI-OWNER-CLI";
    run(
        &cli,
        &[
            "start",
            "--repo",
            &root_arg,
            "--id",
            wi,
            "--intent",
            "test owned child cleanup",
            "--goal",
            "reap own child",
            "--deliverable",
            "repository_work",
            "--scope",
            ".ai/**",
            "--authority",
            "authorized",
        ],
    );
    let execution_id = "execution-one";
    let node_id = "node-one";
    let mut child = Command::new("/bin/sleep")
        .arg("20")
        .spawn()
        .expect("owned child");
    let process_id = child.id();
    let mut unrelated = OwnChild(
        Command::new("/bin/sleep")
            .arg("20")
            .spawn()
            .expect("unrelated child"),
    );
    let context = SupervisorCleanupContext {
        repository_root: root.clone(),
        work_item_id: wi.into(),
        execution_id: execution_id.into(),
    };
    prepare_cleanup_mailbox(&context, node_id, process_id).expect("ready owner mailbox");
    let summary_path = root.join(format!(".ai/work-items/active/{wi}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&summary_path).expect("read Summary"))
            .expect("parse Summary");
    summary["processCleanup"] = serde_json::json!({
        "schemaVersion": 1,
        "entries": [{
            "executionId": execution_id,
            "nodeId": node_id,
            "processId": process_id,
            "identityStrength": "numeric_pid_only",
            "state": "unknown",
            "directChildReaped": false
        }]
    });
    std::fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("encode Summary"),
    )
    .expect("record own fixture process");
    let owner = std::thread::spawn(move || {
        mac_register_spawned_child(&child);
        serve_cleanup_mailbox(&context, node_id, &mut child);
        let reaped = child.try_wait().expect("owned child observation").is_some();
        if !reaped {
            child.kill().expect("stop own fixture child");
            child.wait().expect("reap own fixture child");
        }
        reaped
    });
    let report = Command::new(cli.as_ref())
        .args([
            "work-item",
            "process-cleanup",
            "--repo",
            &root_arg,
            "--id",
            wi,
        ])
        .output()
        .expect("independent cleanup CLI");
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).expect("cleanup report");
    let owner_reaped = owner.join().expect("owner completion");
    assert_eq!(report["state"], "direct_children_reaped");
    assert_eq!(report["ownersContacted"], 1);
    assert_eq!(report["descendantClosure"], "unknown");
    assert!(owner_reaped);
    assert!(
        unrelated
            .0
            .try_wait()
            .expect("unrelated observation")
            .is_none()
    );
    std::fs::remove_dir_all(root).expect("remove fixture");
}

fn fixture_root() -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "ai-cockpit-retained-owner-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&root).expect("fixture root");
    root
}

fn context(root: &Path) -> SupervisorCleanupContext {
    SupervisorCleanupContext {
        repository_root: root.to_path_buf(),
        work_item_id: "WI-OWNER-FIXTURE".into(),
        execution_id: "execution-one".into(),
    }
}

#[test]
fn exact_owner_request_reaps_only_its_child() {
    run_exact_owner_cleanup(false);
}

#[test]
fn interrupted_requester_resumes_exact_owner_request() {
    run_exact_owner_cleanup(true);
}

fn run_exact_owner_cleanup(interrupted: bool) {
    let root = fixture_root();
    let context = context(&root);
    let child = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("owned child");
    let child_id = child.id();
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("unrelated child");
    prepare_cleanup_mailbox(&context, "node-one", child_id).expect("ready mailbox");
    let owner = std::thread::spawn({
        let context = context.clone();
        move || {
            let mut child = child;
            mac_register_spawned_child(&child);
            serve_cleanup_mailbox(&context, "node-one", &mut child);
            child
        }
    });
    assert!(
        request_process_cleanup_from_owner(
            &root,
            &context.work_item_id,
            &context.execution_id,
            "node-one",
            unrelated.id(),
            Duration::from_millis(50),
        )
        .is_none(),
        "a different process ID is never sent to the owner"
    );
    let mailbox = cleanup_mailbox(&context, "node-one");
    if interrupted {
        let prepared = mailbox.join("request.json");
        std::fs::write(&prepared, br#"{"schemaVersion":1,"processId":0}"#)
            .expect("write mismatched request");
        assert!(
            request_process_cleanup_from_owner(
                &root,
                &context.work_item_id,
                &context.execution_id,
                "node-one",
                child_id,
                Duration::ZERO,
            )
            .is_none()
        );
        assert!(!mailbox.join("request.ready").exists());
        std::fs::remove_file(&prepared).expect("remove mismatched test fixture");
        std::os::unix::fs::symlink(mailbox.join("ready.json"), &prepared)
            .expect("link to matching but nonregular request");
        assert!(
            request_process_cleanup_from_owner(
                &root,
                &context.work_item_id,
                &context.execution_id,
                "node-one",
                child_id,
                Duration::ZERO,
            )
            .is_none()
        );
        assert!(!mailbox.join("request.ready").exists());
        std::fs::remove_file(&prepared).expect("remove symlinked test fixture");
        let request = serde_json::json!({
            "schemaVersion": 1, "workItemId": context.work_item_id,
            "executionId": context.execution_id, "nodeId": "node-one",
            "processId": child_id,
        });
        let mut file =
            std::fs::File::create(mailbox.join("request.json")).expect("prepare request");
        file.write_all(&serde_json::to_vec(&request).expect("encode request"))
            .expect("write exact request");
        file.sync_all().expect("durable interrupted request");
        assert!(!mailbox.join("request.ready").exists());
    }
    let response = request_process_cleanup_from_owner(
        &root,
        &context.work_item_id,
        &context.execution_id,
        "node-one",
        child_id,
        Duration::from_secs(4),
    );
    if response.is_none() {
        let mut stopped = owner.join().expect("owner exits after its deadline");
        let _ = stopped.kill();
        let _ = stopped.wait();
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        std::fs::remove_dir_all(root).expect("remove failed fixture");
        panic!("owner response missing after cleanup request");
    }
    let response = response.expect("owner response");
    assert_eq!(response["state"], "direct_child_reaped");
    assert_eq!(response["descendantClosure"], "unknown");
    assert!(
        unrelated
            .try_wait()
            .expect("unrelated observation")
            .is_none()
    );
    let mut reaped = owner.join().expect("owner completion");
    assert!(
        reaped
            .try_wait()
            .expect("owned child observation")
            .is_some()
    );
    let marker = mailbox.join("request.ready");
    std::fs::remove_file(&marker).expect("remove completed test publication marker");
    let replay = request_process_cleanup_from_owner(
        &root,
        &context.work_item_id,
        &context.execution_id,
        "node-one",
        child_id,
        Duration::ZERO,
    )
    .expect("read existing owner completion on replay");
    assert_eq!(replay, response);
    assert!(
        !marker.exists(),
        "finished response must not republish the request"
    );
    unrelated.kill().expect("stop own unrelated fixture");
    unrelated.wait().expect("reap own unrelated fixture");
    std::fs::remove_dir_all(root).expect("remove fixture");
}

#[test]
fn missing_or_unresponsive_owner_is_unknown_and_does_not_signal() {
    let root = fixture_root();
    let context = context(&root);
    let mut child = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("owned fixture child");
    let started = Instant::now();
    assert!(
        request_process_cleanup_from_owner(
            &root,
            &context.work_item_id,
            &context.execution_id,
            "node-one",
            child.id(),
            Duration::from_secs(4),
        )
        .is_none()
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    prepare_cleanup_mailbox(&context, "node-one", child.id()).expect("stale ready mailbox");
    assert!(
        request_process_cleanup_from_owner(
            &root,
            &context.work_item_id,
            &context.execution_id,
            "node-one",
            child.id(),
            Duration::from_millis(50),
        )
        .is_none()
    );
    assert!(child.try_wait().expect("fixture observation").is_none());
    child.kill().expect("stop own fixture");
    child.wait().expect("reap own fixture");
    std::fs::remove_dir_all(root).expect("remove fixture");
}

#[test]
fn unregistered_birth_identity_stays_unknown_without_signal() {
    let root = fixture_root();
    let context = context(&root);
    let child = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("owned fixture child");
    let process_id = child.id();
    prepare_cleanup_mailbox(&context, "node-one", process_id).expect("ready mailbox");
    let owner = std::thread::spawn({
        let context = context.clone();
        move || {
            let mut child = child;
            serve_cleanup_mailbox(&context, "node-one", &mut child);
            child
        }
    });
    let response = request_process_cleanup_from_owner(
        &root,
        &context.work_item_id,
        &context.execution_id,
        "node-one",
        process_id,
        Duration::from_secs(4),
    )
    .expect("owner response");
    assert_eq!(response["state"], "unknown");
    let mut child = owner.join().expect("owner returns exact handle");
    assert!(child.try_wait().expect("fixture observation").is_none());
    child.kill().expect("stop own fixture");
    child.wait().expect("reap own fixture");
    std::fs::remove_dir_all(root).expect("remove fixture");
}
