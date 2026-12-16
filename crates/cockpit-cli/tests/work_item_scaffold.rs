use std::{
    fs,
    process::Command,
    sync::{
        Arc, Barrier,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn linked_attachment_git(root: &std::path::Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fresh_linked_attach_inherits_the_primary_and_starts_without_base_reselection() {
    let fixture = tempfile::tempdir().unwrap();
    let primary = fixture.path().join("primary");
    let linked = fixture.path().join("linked");
    fs::create_dir(&primary).unwrap();
    linked_attachment_git(&primary, &["init", "-q", "-b", "main"]);
    fs::write(primary.join("README.md"), "local attachment fixture\n").unwrap();
    linked_attachment_git(&primary, &["add", "README.md"]);
    linked_attachment_git(
        &primary,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "synthetic baseline",
        ],
    );
    linked_attachment_git(
        &primary,
        &[
            "remote",
            "add",
            "fixture",
            "https://example.invalid/project.git",
        ],
    );
    for branch in ["develop", "main"] {
        linked_attachment_git(
            &primary,
            &[
                "update-ref",
                &format!("refs/remotes/fixture/{branch}"),
                "HEAD",
            ],
        );
    }
    linked_attachment_git(
        &primary,
        &[
            "symbolic-ref",
            "refs/remotes/fixture/HEAD",
            "refs/remotes/fixture/main",
        ],
    );
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = |path: &std::path::Path, extra: &[&str]| {
        Command::new(binary)
            .args(["attach", "--repo"])
            .arg(path)
            .args(["--non-interactive"])
            .args(extra)
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    };
    let initial = attach(&primary, &["--development-base", "fixture:develop"]);
    assert!(
        initial.status.success(),
        "{}",
        String::from_utf8_lossy(&initial.stderr)
    );
    let protected = [
        ".ai/cockpit.toml",
        ".ai/project.json",
        ".ai/agent-interface.json",
        ".ai/decisions/profile-v1.json",
    ];
    let expected = protected.map(|name| fs::read(primary.join(name)).unwrap());
    fs::write(
        primary.join(".ai/decisions/owner-fixture.json"),
        b"primary-only decision",
    )
    .unwrap();
    fs::write(
        primary.join(".ai/evidence/primary-fixture.json"),
        b"primary-only evidence",
    )
    .unwrap();
    fs::write(
        primary.join(".ai/work-items/archive/primary-fixture.json"),
        b"primary-only archive",
    )
    .unwrap();
    linked_attachment_git(
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            linked.to_str().unwrap(),
        ],
    );
    assert!(!linked.join(".ai/cockpit.toml").exists());
    let result = attach(&linked, &[]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let attached: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let primary_profile: serde_json::Value = serde_json::from_slice(&expected[1]).unwrap();
    assert_eq!(attached["repositoryId"], primary_profile["repositoryId"]);
    assert_eq!(fs::read(linked.join(protected[0])).unwrap(), expected[0]);
    for (member, expected) in protected.into_iter().zip(expected) {
        assert_eq!(fs::read(primary.join(member)).unwrap(), expected);
    }
    for local in [
        ".ai/decisions/owner-fixture.json",
        ".ai/evidence/primary-fixture.json",
        ".ai/work-items/archive/primary-fixture.json",
    ] {
        assert!(!linked.join(local).exists(), "{local} was copied");
    }
    let start = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&linked)
        .args(["--id", "WI-LINKED-ATTACH-FIXTURE", "--mode", "code"])
        .output()
        .unwrap();
    assert!(
        start.status.success(),
        "{}",
        String::from_utf8_lossy(&start.stderr)
    );
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(linked.join(".ai/work-items/active/WI-LINKED-ATTACH-FIXTURE.contract.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(contract["repositoryId"], primary_profile["repositoryId"]);
    assert!(
        !primary
            .join(".ai/work-items/active/WI-LINKED-ATTACH-FIXTURE.contract.json")
            .exists()
    );
    let generated = protected.map(|name| fs::read(linked.join(name)).unwrap());
    let again = attach(&linked, &[]);
    assert!(
        again.status.success(),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
    assert_eq!(
        protected.map(|name| fs::read(linked.join(name)).unwrap()),
        generated
    );

    let override_base = attach(&linked, &["--development-base", "fixture:main"]);
    assert!(!override_base.status.success());
    assert!(String::from_utf8_lossy(&override_base.stderr).contains("primary Git checkout"));
    assert_eq!(fs::read(linked.join(protected[0])).unwrap(), generated[0]);

    let profile_path = linked.join(protected[1]);
    let mut foreign = attached;
    foreign["repositoryId"] = serde_json::json!(
        "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    );
    let foreign = serde_json::to_vec(&foreign).unwrap();
    fs::write(&profile_path, &foreign).unwrap();
    let conflict = attach(&linked, &[]);
    let error = String::from_utf8_lossy(&conflict.stderr);
    assert!(
        !conflict.status.success() && error.contains("identity or schema conflicts"),
        "{error}"
    );
    assert!(error.contains("use a fresh linked worktree"), "{error}");
    assert_eq!(fs::read(&profile_path).unwrap(), foreign);
    fs::remove_file(&profile_path).unwrap();
    let partial = attach(&linked, &[]);
    let error = String::from_utf8_lossy(&partial.stderr);
    assert!(
        !partial.status.success() && error.contains("artifacts are partial"),
        "{error}"
    );
    assert!(error.contains("use a fresh linked worktree"), "{error}");
    assert!(!profile_path.exists());
    assert_eq!(fs::read(linked.join(protected[0])).unwrap(), generated[0]);

    let fresh = |name: &str| {
        let worktree = fixture.path().join(name);
        linked_attachment_git(
            &primary,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                name,
                worktree.to_str().unwrap(),
            ],
        );
        worktree
    };
    let pending = fresh("interrupted");
    fs::create_dir(pending.join(".ai")).unwrap();
    fs::write(pending.join(protected[1]), &generated[1]).unwrap();
    let continued = attach(&pending, &[]);
    assert!(
        continued.status.success(),
        "{}",
        String::from_utf8_lossy(&continued.stderr)
    );
    assert_eq!(
        protected.map(|name| fs::read(pending.join(name)).unwrap()),
        generated
    );

    let unexpected = fresh("conflicting-proposal");
    fs::create_dir_all(unexpected.join(".ai/decisions")).unwrap();
    let foreign_proposal = unexpected.join(protected[3]);
    fs::write(&foreign_proposal, b"foreign fixture proposal").unwrap();
    let result = attach(&unexpected, &[]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success() && error.contains("attachment artifact conflicts"),
        "{error}"
    );
    assert_eq!(
        fs::read(&foreign_proposal).unwrap(),
        b"foreign fixture proposal"
    );
    assert_eq!(fs::read_dir(unexpected.join(".ai")).unwrap().count(), 1);

    let concurrent = fresh("concurrent");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| attach(&concurrent, &[]));
        let second = scope.spawn(|| attach(&concurrent, &[]));
        let first = first.join().unwrap();
        let second = second.join().unwrap();
        assert!(
            first.status.success() || second.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&first.stderr),
            String::from_utf8_lossy(&second.stderr)
        );
    });
    let retried = attach(&concurrent, &[]);
    assert!(
        retried.status.success(),
        "{}",
        String::from_utf8_lossy(&retried.stderr)
    );
    assert_eq!(
        protected.map(|name| fs::read(concurrent.join(name)).unwrap()),
        generated
    );

    #[cfg(unix)]
    {
        let symlinked = fixture.path().join("symlinked");
        linked_attachment_git(
            &primary,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "symlinked",
                symlinked.to_str().unwrap(),
            ],
        );
        std::os::unix::fs::symlink(primary.join(".ai"), symlinked.join(".ai")).unwrap();
        let result = attach(&symlinked, &[]);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(".ai must be a regular directory"),
            "{error}"
        );
        assert!(error.contains("use a fresh linked worktree"), "{error}");
        assert!(
            !error.contains("receipt store directory rejected"),
            "{error}"
        );
        assert!(
            fs::symlink_metadata(symlinked.join(".ai"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read(primary.join(".ai/decisions/owner-fixture.json")).unwrap(),
            b"primary-only decision"
        );

        let ai = symlinked.join(".ai");
        fs::remove_file(&ai).unwrap();
        let absent = fixture.path().join("absent");
        std::os::unix::fs::symlink(&absent, &ai).unwrap();
        let result = attach(&symlinked, &[]);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "{error}");
        assert!(error.contains(".ai must be a regular directory"), "{error}");
        assert!(error.contains("use a fresh linked worktree"), "{error}");
        assert_eq!(fs::read_link(ai).unwrap(), absent);
        assert!(!absent.exists());
    }
}

fn repository() -> std::path::PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "cockpit-work-item-scaffold-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&root).expect("repository");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .expect("git init")
            .success()
    );
    root
}

fn downgrade_to_schema_one(root: &std::path::Path) {
    for name in ["project.json", "agent-interface.json"] {
        let path = root.join(".ai").join(name);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("protocol JSON")).expect("JSON");
        value
            .as_object_mut()
            .expect("object")
            .remove("repositorySchemaVersion");
        fs::write(&path, serde_json::to_vec_pretty(&value).expect("JSON")).expect("write JSON");
    }
    let config = root.join(".ai/cockpit.toml");
    let text = fs::read_to_string(&config).expect("config");
    fs::write(
        config,
        text.lines()
            .filter(|line| !line.starts_with("repository_schema_version"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .expect("write config");
}

fn set_schema_version(root: &std::path::Path, version: u64) {
    for name in ["project.json", "agent-interface.json"] {
        let path = root.join(".ai").join(name);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("protocol JSON")).expect("JSON");
        value
            .as_object_mut()
            .expect("object")
            .insert("repositorySchemaVersion".into(), version.into());
        fs::write(&path, serde_json::to_vec_pretty(&value).expect("JSON")).expect("write JSON");
    }
    let config = root.join(".ai/cockpit.toml");
    let text = fs::read_to_string(&config).expect("config");
    fs::write(
        config,
        text.lines()
            .map(|line| {
                if line.starts_with("repository_schema_version") {
                    format!("repository_schema_version = {version}")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .expect("write config");
}

#[test]
fn new_work_item_reports_facts_and_keeps_human_decisions_empty() {
    let root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "payment-refund-guard", "--mode", "code"])
        .output()
        .expect("work item scaffold");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "Work Item scaffold created.",
        "repositoryId              resolved",
        "baseRevision              resolved",
        "projectProfileDigest      resolved",
        "repositorySnapshotDigest resolved",
        "intent",
        "scope",
        "acceptanceCriteria",
        "authority",
        "State: not_ready",
    ] {
        assert!(stdout.contains(expected), "missing {expected}: {stdout}");
    }

    let contract_path = root.join(".ai/work-items/active/payment-refund-guard.contract.json");
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    assert_eq!(contract["repositoryId"].as_str().unwrap().len(), 71);
    assert_eq!(contract["mode"], "code");
    assert_eq!(contract["state"], "not_ready");
    assert_eq!(contract["intent"], "");
    assert_eq!(contract["scope"], serde_json::json!([]));
    assert_eq!(contract["acceptanceCriteria"], serde_json::json!([]));
    assert_eq!(contract["authority"], "unknown");
    for forbidden in ["passed", "approved", "verified", "completed"] {
        assert_ne!(contract["state"], forbidden);
    }

    let item_status = Command::new(binary)
        .args(["work-item", "status", "--repo"])
        .arg(&root)
        .args(["--id", "payment-refund-guard", "--json"])
        .output()
        .expect("Work Item status");
    assert!(
        item_status.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&item_status.stderr)
    );
    let item_status: serde_json::Value =
        serde_json::from_slice(&item_status.stdout).expect("Work Item status JSON");
    assert_eq!(item_status["lifecyclePhase"], "not_ready");
    assert!(item_status["humanDecisions"].as_array().unwrap().is_empty());
    let status = Command::new(binary)
        .args(["status", "--repo"])
        .arg(&root)
        .output()
        .expect("status");
    assert!(status.status.success());
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert_eq!(status["readiness"]["readyOnBase"], false);
    assert!(
        status["readiness"]["blockers"]
            .as_array()
            .expect("readiness blockers")
            .iter()
            .any(|item| item == "active_work_items_present")
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn new_work_item_keeps_unscoped_pending_close_visible_without_blocking_scaffold() {
    let root = repository();
    let archive = root.join(".ai/work-items/archive");
    fs::create_dir_all(&archive).expect("archive directory");
    fs::write(
        archive.join("WI-ARCHIVED-PENDING.archive.json"),
        br#"{"schemaVersion":1,"workItemId":"WI-ARCHIVED-PENDING","state":"archived","closeRequired":true}"#,
    )
    .expect("archive marker");

    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "WI-NEW-BLOCKED", "--mode", "code"])
        .output()
        .expect("work item scaffold");
    assert!(
        output.status.success(),
        "unscoped historical debt cannot block a new scaffold: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        root.join(".ai/work-items/active/WI-NEW-BLOCKED.contract.json")
            .is_file()
    );
    let status = Command::new(binary)
        .args(["status", "--repo"])
        .arg(&root)
        .output()
        .expect("status");
    assert!(status.status.success());
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert!(
        status["readiness"]["unclosedArchivedWorkItems"]
            .as_array()
            .expect("pending close list")
            .iter()
            .any(|item| item == "WI-ARCHIVED-PENDING"),
        "pending historical close remains visible: {status}"
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn concurrent_work_item_new_same_id_has_exactly_one_creation() {
    let root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&root)
        .output()
        .expect("attach");
    assert!(
        attach.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&attach.stderr)
    );

    for attempt in 0..32 {
        let id = format!("duplicate-race-{attempt}");
        let barrier = Arc::new(Barrier::new(2));
        let first_id = id.clone();
        let first_root = root.clone();
        let first_barrier = Arc::clone(&barrier);
        let first = std::thread::spawn(move || {
            first_barrier.wait();
            Command::new(binary)
                .args(["work-item", "new", "--repo"])
                .arg(first_root)
                .args(["--id", first_id.as_str(), "--mode", "code"])
                .output()
                .expect("first scaffold process")
        });
        let second_id = id.clone();
        let second_root = root.clone();
        let second_barrier = Arc::clone(&barrier);
        let second = std::thread::spawn(move || {
            second_barrier.wait();
            Command::new(binary)
                .args(["work-item", "new", "--repo"])
                .arg(second_root)
                .args(["--id", second_id.as_str(), "--mode", "code"])
                .output()
                .expect("second scaffold process")
        });

        let first = first.join().expect("first scaffold thread");
        let second = second.join().expect("second scaffold thread");
        for output in [&first, &second] {
            assert!(output.status.success(), "{output:?}");
        }
        let reports = [
            String::from_utf8_lossy(&first.stdout),
            String::from_utf8_lossy(&second.stdout),
        ];
        assert_eq!(
            reports
                .iter()
                .filter(|text| text.contains("scaffold created"))
                .count(),
            1
        );
        assert_eq!(
            reports
                .iter()
                .filter(|text| text.contains("scaffold already complete"))
                .count(),
            1
        );

        let active = root.join(".ai/work-items/active");
        assert!(active.join(format!("{id}.contract.json")).is_file());
        assert!(active.join(format!("{id}.summary.json")).is_file());
        assert!(!active.join(format!(".{id}.scaffold.reserve")).exists());
    }

    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn concurrent_work_item_new_same_id_isolated_between_repositories() {
    let first_root = repository();
    let second_root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    for root in [&first_root, &second_root] {
        let attach = Command::new(binary)
            .args(["attach", "--repo"])
            .arg(root)
            .output()
            .expect("attach");
        assert!(
            attach.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&attach.stderr)
        );
    }

    let barrier = Arc::new(Barrier::new(2));
    let first_root_for_thread = first_root.clone();
    let first_barrier = Arc::clone(&barrier);
    let first = std::thread::spawn(move || {
        first_barrier.wait();
        Command::new(binary)
            .args(["work-item", "new", "--repo"])
            .arg(first_root_for_thread)
            .args(["--id", "same-id", "--mode", "code"])
            .output()
            .expect("first repository scaffold")
    });
    let second_root_for_thread = second_root.clone();
    let second_barrier = Arc::clone(&barrier);
    let second = std::thread::spawn(move || {
        second_barrier.wait();
        Command::new(binary)
            .args(["work-item", "new", "--repo"])
            .arg(second_root_for_thread)
            .args(["--id", "same-id", "--mode", "code"])
            .output()
            .expect("second repository scaffold")
    });

    let first = first.join().expect("first repository thread");
    let second = second.join().expect("second repository thread");
    assert!(
        first.status.success(),
        "first stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(
        second.status.success(),
        "second stderr: {}",
        String::from_utf8_lossy(&second.stderr)
    );

    for root in [first_root.as_path(), second_root.as_path()] {
        let active = root.join(".ai/work-items/active");
        assert!(active.join("same-id.contract.json").is_file());
        assert!(active.join("same-id.summary.json").is_file());
        assert!(!active.join(".same-id.scaffold.reserve").exists());
        fs::remove_dir_all(root).expect("cleanup");
    }
}

#[test]
fn an_exact_scaffold_replay_reports_no_new_write_and_preserves_the_existing_records() {
    let root = repository();
    let request = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["work-item", "new", "--repo"])
            .arg(&root)
            .args(["--id", "exact-replay", "--mode", "code"])
            .output()
            .expect("scaffold process")
    };
    let created = request();
    assert!(created.status.success(), "{created:?}");
    assert!(String::from_utf8_lossy(&created.stdout).contains("scaffold created"));
    let contract = root.join(".ai/work-items/active/exact-replay.contract.json");
    let summary = root.join(".ai/work-items/active/exact-replay.summary.json");
    let before = [fs::read(&contract).unwrap(), fs::read(&summary).unwrap()];

    let replay = request();
    assert!(replay.status.success(), "{replay:?}");
    let output = String::from_utf8_lossy(&replay.stdout);
    assert!(output.contains("scaffold already complete"), "{output}");
    assert!(!output.contains("scaffold created"), "{output}");
    assert_eq!(
        [fs::read(contract).unwrap(), fs::read(summary).unwrap()],
        before
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn work_item_new_existing_id_fails_closed_without_reservation_left_behind() {
    let root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let first = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "existing-id", "--mode", "code"])
        .output()
        .expect("first scaffold");
    assert!(
        first.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "existing-id", "--mode", "research"])
        .output()
        .expect("duplicate scaffold");
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("scaffold_intent_conflict"));
    assert!(
        !root
            .join(".ai/work-items/active/.existing-id.scaffold.reserve")
            .exists()
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn hci_start_replays_incomplete_scaffold_without_replacing_a_foreign_request() {
    let root = repository();
    let root = root.canonicalize().expect("fixture checkout");
    let git = |checkout: &std::path::Path, args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(checkout)
            .output()
            .expect("fixture Git");
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "fixture",
        ],
    );
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let start = |mode| {
        Command::new(binary)
            .args(["work-item", "new", "--repo"])
            .arg(&root)
            .args(["--id", "hci-interrupted", "--mode", mode])
            .output()
            .expect("native scaffold")
    };
    let initial = start("code");
    assert!(initial.status.success(), "{initial:?}");
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join("hci-interrupted.contract.json");
    let summary_path = active.join("hci-interrupted.summary.json");
    let admin = std::path::PathBuf::from(git(&root, &["rev-parse", "--absolute-git-dir"]));
    let journal_name = "cockpit-scaffold-finish-hci-interrupted.json";
    let reservation = admin.join(journal_name);
    let contract_bytes = fs::read(&contract_path).unwrap();
    let summary_bytes = fs::read(&summary_path).unwrap();
    let reservation_bytes = fs::read(&reservation).expect("real shared recovery record");

    for (keep_contract, keep_summary) in [(false, false), (true, false), (true, true)] {
        fs::write(&reservation, &reservation_bytes).unwrap();
        if !keep_contract {
            fs::remove_file(&contract_path).unwrap();
        }
        if !keep_summary {
            fs::remove_file(&summary_path).unwrap();
        }
        let conflicting = start("research");
        assert!(!conflicting.status.success(), "{conflicting:?}");
        assert_eq!(fs::read(&reservation).unwrap(), reservation_bytes);
        assert_eq!(contract_path.exists(), keep_contract);
        assert_eq!(summary_path.exists(), keep_summary);

        let recovered = start("code");
        assert!(recovered.status.success(), "{recovered:?}");
        assert_eq!(fs::read(&contract_path).unwrap(), contract_bytes);
        assert_eq!(fs::read(&summary_path).unwrap(), summary_bytes);
        assert_eq!(fs::read(&reservation).unwrap(), reservation_bytes);
        let expected = if keep_contract && keep_summary {
            "scaffold already complete"
        } else {
            "scaffold recovered"
        };
        assert!(
            String::from_utf8_lossy(&recovered.stdout).contains(expected),
            "{recovered:?}"
        );
    }
    let duplicate = start("code");
    assert!(duplicate.status.success(), "{duplicate:?}");
    assert!(String::from_utf8_lossy(&duplicate.stdout).contains("scaffold already complete"));
    let legacy = active.join(".hci-legacy.scaffold.reserve");
    let legacy_bytes = b"ai-cockpit work-item scaffold reservation\n";
    fs::write(&legacy, legacy_bytes).unwrap();
    let held = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "hci-legacy", "--mode", "code"])
        .output()
        .expect("inspect legacy scaffold");
    assert!(!held.status.success());
    assert!(String::from_utf8_lossy(&held.stderr).contains("legacy_scaffold_identity_unknown"));
    assert_eq!(fs::read(&legacy).unwrap(), legacy_bytes);

    fs::write(&reservation, &reservation_bytes).unwrap();
    git(&root, &["add", "-A"]);
    let staged = git(&root, &["diff", "--cached", "--name-only"]);
    assert!(!staged.contains(journal_name), "{staged}");
    assert_eq!(fs::read(&reservation).unwrap(), reservation_bytes);
    let peer_parent = tempfile::tempdir().expect("peer fixture");
    let peer = peer_parent.path().join("linked-checkout");
    git(
        &root,
        &["worktree", "add", "-qb", "peer", peer.to_str().unwrap()],
    );
    let peer_admin = std::path::PathBuf::from(git(&peer, &["rev-parse", "--absolute-git-dir"]));
    assert_ne!(peer_admin, admin);
    assert!(!peer_admin.join(journal_name).exists());
    git(&root, &["worktree", "remove", "--", peer.to_str().unwrap()]);
    fs::remove_dir_all(root).expect("cleanup disposable fixture");
}

#[test]
fn work_item_new_recreates_active_directory_after_archival() {
    let root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&root)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    let active = root.join(".ai/work-items/active");
    fs::remove_dir_all(&active).expect("remove empty active directory");
    assert!(!active.exists());

    let output = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "after-archive", "--mode", "code"])
        .output()
        .expect("work item scaffold");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(active.is_dir());
    assert!(active.join("after-archive.contract.json").is_file());
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join("after-archive.contract.json")).expect("contract"),
    )
    .expect("contract JSON");
    assert_eq!(contract["state"], "not_ready");
    assert_eq!(contract["intent"], "");
    assert_eq!(contract["scope"], serde_json::json!([]));
    assert_eq!(contract["acceptanceCriteria"], serde_json::json!([]));
    assert_eq!(contract["authority"], "unknown");
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn work_item_new_requires_an_explicit_repository() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .args(["work-item", "new", "--id", "missing-repo", "--mode", "code"])
        .output()
        .expect("command");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--repo"));
}

#[test]
fn work_item_new_rejects_a_repository_that_requires_migration() {
    let root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&root)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    downgrade_to_schema_one(&root);

    let output = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "legacy", "--mode", "code"])
        .output()
        .expect("work-item scaffold");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("MIGRATION_REQUIRED"));
    assert!(
        !root
            .join(".ai/work-items/active/legacy.contract.json")
            .exists()
    );
    assert!(
        !root
            .join(".ai/work-items/active/legacy.summary.json")
            .exists()
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn work_item_new_rejects_a_repository_with_an_unsupported_future_schema() {
    let root = repository();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&root)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    set_schema_version(&root, 999);
    let output = Command::new(binary)
        .args(["work-item", "new", "--repo"])
        .arg(&root)
        .args(["--id", "future", "--mode", "code"])
        .output()
        .expect("work-item scaffold");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("INCOMPATIBLE"));
    assert!(
        !root
            .join(".ai/work-items/active/future.contract.json")
            .exists()
    );
    fs::remove_dir_all(root).expect("cleanup");
}
