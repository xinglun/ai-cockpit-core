use cockpit_protocol::ConcurrencyBoundary;
use cockpit_repository::{
    WorkItemStartOptions, acquire_parallel_slot, attach, list_parallel_slots, preflight_work_item,
    release_parallel_slot, set_work_item_concurrency_boundary, set_work_item_intelligence,
    start_work_item_with_options, work_item_compatibility,
};
use std::process::Command;
use std::sync::Arc;
use std::thread;

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    attach(directory.path()).expect("attach");
    directory
}

fn start_item(root: &std::path::Path, id: &str, scope: &str) {
    start_work_item_with_options(
        root,
        id,
        id,
        "parallel boundary",
        &[scope.into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    set_work_item_intelligence(root, id, Vec::new(), Vec::new(), true)
        .expect("declare parallel Work Item");
}

fn boundary(path: &str, max_workers: u32) -> ConcurrencyBoundary {
    ConcurrencyBoundary {
        schema_version: 1,
        implementation_paths: vec![path.into()],
        generated_evidence_paths: vec![format!(".ai/evidence/{path}")],
        verification_output_paths: vec![format!("target/{path}")],
        serialized_projection_paths: vec![format!(".ai/work-items/{path}")],
        max_workers,
        reason: "explicit test boundary".into(),
    }
}

#[test]
fn contract_boundary_overlap_is_conservative_and_windows_safe() {
    let directory = repository();
    start_item(directory.path(), "WI-PARENT", "legacy-parent");
    start_item(directory.path(), "WI-CHILD", "legacy-child");
    set_work_item_concurrency_boundary(directory.path(), "WI-PARENT", boundary(r"src\**", 2))
        .expect("parent boundary");
    set_work_item_concurrency_boundary(directory.path(), "WI-CHILD", boundary("src/main.rs", 2))
        .expect("child boundary");

    let compatibility =
        work_item_compatibility(directory.path(), "WI-PARENT").expect("compatibility");
    assert!(!compatibility.compatible);
    assert_eq!(compatibility.conflicts, vec!["WI-CHILD"]);
    assert!(
        compatibility
            .reasons
            .iter()
            .any(|reason| reason.starts_with("concurrency_boundary_overlap:WI-CHILD:"))
    );
}

#[test]
fn binding_boundary_preserves_contract_readability_for_preflight_and_lifecycle() {
    let directory = repository();
    for args in [
        &["add", "."][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "attached baseline",
        ][..],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(directory.path())
                .status()
                .unwrap()
                .success()
        );
    }
    start_item(directory.path(), "WI-CONTRACT-BOUNDARY", "src/main.rs");
    set_work_item_concurrency_boundary(
        directory.path(),
        "WI-CONTRACT-BOUNDARY",
        boundary("src/main.rs", 1),
    )
    .expect("boundary");
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-CONTRACT-BOUNDARY.contract.json");
    let decision = preflight_work_item(directory.path(), &contract_path).expect("preflight");
    assert_ne!(decision.state, cockpit_core::DecisionState::Red);
}

#[test]
fn malformed_or_missing_boundary_fails_closed_for_slot_acquisition() {
    let directory = repository();
    start_item(directory.path(), "WI-NO-BOUNDARY", "src/**");
    assert!(acquire_parallel_slot(directory.path(), "WI-NO-BOUNDARY").is_err());
    assert!(list_parallel_slots(directory.path()).unwrap().is_empty());
}

#[test]
fn slot_capacity_and_duplicate_work_item_are_race_safe() {
    let directory = repository();
    for (id, path) in [
        ("WI-A", "src/a.rs"),
        ("WI-B", "src/b.rs"),
        ("WI-C", "src/c.rs"),
    ] {
        start_item(directory.path(), id, path);
        set_work_item_concurrency_boundary(directory.path(), id, boundary(path, 2))
            .expect("boundary");
    }
    let first = acquire_parallel_slot(directory.path(), "WI-A").expect("first slot");
    let second = acquire_parallel_slot(directory.path(), "WI-B").expect("second slot");
    assert_ne!(first.slot_id, second.slot_id);
    assert!(acquire_parallel_slot(directory.path(), "WI-C").is_err());
    assert!(acquire_parallel_slot(directory.path(), "WI-A").is_err());
    release_parallel_slot(directory.path(), "WI-A", &first.lease_id).expect("release first");
    release_parallel_slot(directory.path(), "WI-B", &second.lease_id).expect("release second");

    let concurrent = Arc::new(directory);
    let mut handles = Vec::new();
    for _ in 0..8 {
        let root = Arc::clone(&concurrent);
        handles.push(thread::spawn(move || {
            acquire_parallel_slot(root.path(), "WI-C")
        }));
    }
    let successes = handles
        .into_iter()
        .filter_map(|handle| handle.join().expect("thread join").ok())
        .collect::<Vec<_>>();
    assert_eq!(
        successes.len(),
        1,
        "duplicate Work Item must reserve one slot"
    );
    let lease = &successes[0];
    release_parallel_slot(concurrent.path(), "WI-C", &lease.lease_id).expect("release race lease");
    assert!(list_parallel_slots(concurrent.path()).unwrap().is_empty());
}

#[test]
fn exact_healthy_slot_can_release_without_freeing_an_unreadable_sibling() {
    let directory = repository();
    let root = directory.path();
    for (id, path) in [
        ("WI-BAD-SLOT", "src/a.rs"),
        ("WI-HEALTHY-SLOT", "src/b.rs"),
        ("WI-NEXT-SLOT", "src/c.rs"),
    ] {
        start_item(root, id, path);
        set_work_item_concurrency_boundary(root, id, boundary(path, 2)).expect("boundary");
    }
    let bad = acquire_parallel_slot(root, "WI-BAD-SLOT").expect("original slot");
    let exact = acquire_parallel_slot(root, "WI-HEALTHY-SLOT").expect("healthy slot");
    let leases = root.join(".git/.ai-cockpit/parallel-slots/v1/leases");
    let bad_path = leases.join(format!("slot-{}.json", bad.slot_id));
    let exact_path = leases.join(format!("slot-{}.json", exact.slot_id));
    let original_bad = std::fs::read(&bad_path).unwrap();
    let original_exact = std::fs::read(&exact_path).unwrap();
    let mut duplicate: serde_json::Value = serde_json::from_slice(&original_exact).unwrap();
    duplicate["lease"]["slotId"] = serde_json::json!(bad.slot_id);
    let duplicated = serde_json::to_vec(&duplicate).unwrap();
    std::fs::write(&bad_path, &duplicated).unwrap();
    let error = release_parallel_slot(root, "WI-HEALTHY-SLOT", &exact.lease_id)
        .expect_err("two independently valid records for one exact key are ambiguous");
    assert!(
        error
            .to_string()
            .contains("parallel_slot_release_ambiguous")
    );
    assert_eq!(std::fs::read(&bad_path).unwrap(), duplicated);
    assert_eq!(std::fs::read(&exact_path).unwrap(), original_exact);

    let damaged = b"unreadable synthetic lease";
    std::fs::write(&bad_path, damaged).unwrap();

    assert!(list_parallel_slots(root).is_err());
    assert!(release_parallel_slot(root, "WI-BAD-SLOT", &bad.lease_id).is_err());
    assert!(release_parallel_slot(root, "WI-NEXT-SLOT", &exact.lease_id).is_err());
    assert_eq!(std::fs::read(&exact_path).unwrap(), original_exact);

    let released = release_parallel_slot(root, "WI-HEALTHY-SLOT", &exact.lease_id)
        .expect("one authenticated healthy lease can be released independently");
    assert_eq!(released.lease_id, exact.lease_id);
    assert!(!exact_path.exists());
    assert!(release_parallel_slot(root, "WI-HEALTHY-SLOT", &exact.lease_id).is_err());
    assert!(acquire_parallel_slot(root, "WI-NEXT-SLOT").is_err());
    assert_eq!(std::fs::read(&bad_path).unwrap(), damaged);
    std::fs::write(&bad_path, original_bad).unwrap();
    let next = acquire_parallel_slot(root, "WI-NEXT-SLOT").expect("verified inventory is restored");
    assert_eq!(next.slot_id, exact.slot_id);
    assert_ne!(next.lease_id, exact.lease_id);
}

#[test]
fn a_vacant_earlier_slot_cannot_hide_an_existing_work_item_lease() {
    let directory = repository();
    let root = directory.path();
    for (id, path) in [("WI-HOLE-A", "src/a.rs"), ("WI-HOLE-B", "src/b.rs")] {
        start_item(root, id, path);
        set_work_item_concurrency_boundary(root, id, boundary(path, 2)).expect("boundary");
    }
    let lower = acquire_parallel_slot(root, "WI-HOLE-A").expect("lower slot");
    let higher = acquire_parallel_slot(root, "WI-HOLE-B").expect("higher slot");
    assert_ne!(lower.slot_id, higher.slot_id);
    release_parallel_slot(root, "WI-HOLE-A", &lower.lease_id).expect("create earlier gap");

    assert!(acquire_parallel_slot(root, "WI-HOLE-B").is_err());
    let leases = list_parallel_slots(root).expect("lease inventory");
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].lease_id, higher.lease_id);
    release_parallel_slot(root, "WI-HOLE-B", &higher.lease_id).expect("release remaining lease");
}

#[test]
fn a_legacy_marker_and_delayed_release_do_not_stop_a_replacement_slot() {
    let directory = repository();
    let root = directory.path();
    for (id, path) in [("WI-OLD", "src/old.rs"), ("WI-NEXT", "src/next.rs")] {
        start_item(root, id, path);
        set_work_item_concurrency_boundary(root, id, boundary(path, 1)).expect("boundary");
    }
    let marker = root.join(".ai/parallel/.WI-OLD.slot.reserve");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, b"retained legacy marker").unwrap();
    let first = acquire_parallel_slot(root, "WI-OLD").expect("legacy marker is not a live lock");
    release_parallel_slot(root, "WI-OLD", &first.lease_id).expect("release prior lease");
    let replacement = acquire_parallel_slot(root, "WI-NEXT").expect("replacement lease");
    assert_eq!(first.slot_id, replacement.slot_id);
    assert!(release_parallel_slot(root, "WI-OLD", &first.lease_id).is_err());
    assert!(release_parallel_slot(root, "WI-OLD", &replacement.lease_id).is_err());
    assert!(release_parallel_slot(root, "WI-NEXT", &first.lease_id).is_err());
    assert_eq!(
        list_parallel_slots(root).unwrap()[0].lease_id,
        replacement.lease_id
    );
    assert_eq!(std::fs::read(&marker).unwrap(), b"retained legacy marker");
    release_parallel_slot(root, "WI-NEXT", &replacement.lease_id).expect("release replacement");
}

#[test]
fn first_use_parallel_directories_are_created_race_safe() {
    let directory = repository();
    for (id, path) in [
        ("WI-FIRST-A", "src/first-a.rs"),
        ("WI-FIRST-B", "src/first-b.rs"),
    ] {
        start_item(directory.path(), id, path);
        set_work_item_concurrency_boundary(directory.path(), id, boundary(path, 2))
            .expect("boundary");
    }
    assert!(!directory.path().join(".ai/parallel").exists());
    let concurrent = Arc::new(directory);
    let handles = ["WI-FIRST-A", "WI-FIRST-B"]
        .into_iter()
        .map(|id| {
            let root = Arc::clone(&concurrent);
            thread::spawn(move || acquire_parallel_slot(root.path(), id))
        })
        .collect::<Vec<_>>();
    let leases = handles
        .into_iter()
        .map(|handle| handle.join().expect("thread join").expect("fresh slot"))
        .collect::<Vec<_>>();
    assert_eq!(leases.len(), 2);
    for lease in leases {
        release_parallel_slot(concurrent.path(), &lease.work_item_id, &lease.lease_id)
            .expect("release fresh slot");
    }
    assert!(list_parallel_slots(concurrent.path()).unwrap().is_empty());
}

#[test]
fn slots_are_isolated_between_repositories() {
    let left = repository();
    let right = repository();
    start_item(left.path(), "WI-SAME", "src/left.rs");
    start_item(right.path(), "WI-SAME", "src/right.rs");
    set_work_item_concurrency_boundary(left.path(), "WI-SAME", boundary("src/left.rs", 1))
        .expect("left boundary");
    set_work_item_concurrency_boundary(right.path(), "WI-SAME", boundary("src/right.rs", 1))
        .expect("right boundary");
    let left_lease = acquire_parallel_slot(left.path(), "WI-SAME").expect("left slot");
    let right_lease = acquire_parallel_slot(right.path(), "WI-SAME").expect("right slot");
    assert_ne!(left_lease.repository_id, right_lease.repository_id);
    release_parallel_slot(left.path(), "WI-SAME", &left_lease.lease_id).expect("left release");
    release_parallel_slot(right.path(), "WI-SAME", &right_lease.lease_id).expect("right release");
}

fn native_git(root: &std::path::Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}: {result:?}");
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn linked_fixture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let area = tempfile::tempdir().unwrap();
    let main = area.path().join("main");
    std::fs::create_dir(&main).unwrap();
    native_git(&main, &["init", "-q"]);
    std::fs::write(main.join("shared.txt"), "tracked").unwrap();
    native_git(&main, &["add", "shared.txt"]);
    native_git(
        &main,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "base",
        ],
    );
    let a = area.path().join("linked-a");
    let b = area.path().join("linked-b");
    native_git(
        &main,
        &["worktree", "add", "-qb", "fixture-a", a.to_str().unwrap()],
    );
    native_git(
        &main,
        &["worktree", "add", "-qb", "fixture-b", b.to_str().unwrap()],
    );
    attach(&main).unwrap();
    attach(&a).unwrap();
    attach(&b).unwrap();
    let common = |root: &std::path::Path| {
        std::fs::canonicalize(native_git(
            root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        ))
        .unwrap()
    };
    assert_eq!(common(&a), common(&main));
    assert_eq!(common(&b), common(&main));
    assert_eq!(
        cockpit_repository::repository_id(&a),
        cockpit_repository::repository_id(&b)
    );
    (area, a, b)
}

fn declare_slot(root: &std::path::Path, id: &str, path: &str, capacity: u32) {
    start_item(root, id, path);
    set_work_item_concurrency_boundary(root, id, boundary(path, capacity)).unwrap();
}

#[test]
fn linked_worktrees_enforce_one_common_capacity_and_keep_independent_repositories_separate() {
    let (_area, a, b) = linked_fixture();
    declare_slot(&a, "WI-SHARED-A", "src/a.rs", 1);
    declare_slot(&b, "WI-SHARED-B", "src/b.rs", 1);
    let ready = Arc::new(std::sync::Barrier::new(2));
    let a_wait = Arc::clone(&ready);
    let first = thread::scope(|scope| {
        let first = scope.spawn(|| {
            a_wait.wait();
            acquire_parallel_slot(&a, "WI-SHARED-A")
        });
        let second = scope.spawn(|| {
            ready.wait();
            acquire_parallel_slot(&b, "WI-SHARED-B")
        });
        [first.join().unwrap(), second.join().unwrap()]
    });
    let winners: Vec<_> = first
        .iter()
        .filter_map(|result| result.as_ref().ok())
        .collect();
    assert_eq!(winners.len(), 1, "{first:?}");
    assert_eq!(winners[0].slot_id, 0);
    assert_eq!(
        list_parallel_slots(&a).unwrap(),
        list_parallel_slots(&b).unwrap()
    );
    let unrelated = repository();
    declare_slot(unrelated.path(), "WI-INDEPENDENT", "src/a.rs", 1);
    assert_eq!(
        acquire_parallel_slot(unrelated.path(), "WI-INDEPENDENT")
            .unwrap()
            .slot_id,
        0
    );
    let (owner, waiting, waiting_id) = if winners[0].work_item_id == "WI-SHARED-A" {
        (&a, &b, "WI-SHARED-B")
    } else {
        (&b, &a, "WI-SHARED-A")
    };
    assert!(
        release_parallel_slot(waiting, &winners[0].work_item_id, &winners[0].lease_id).is_err()
    );
    release_parallel_slot(owner, &winners[0].work_item_id, &winners[0].lease_id).unwrap();
    assert_eq!(
        acquire_parallel_slot(waiting, waiting_id).unwrap().slot_id,
        0
    );
}

#[test]
fn linked_worktrees_reject_overlap_and_preserve_lease_through_holder_directory_interruption() {
    let (_area, a, b) = linked_fixture();
    declare_slot(&a, "WI-LINKED-A", "src/a.rs", 2);
    declare_slot(&b, "WI-LINKED-B", "src/a.rs", 2);
    declare_slot(&b, "WI-LINKED-C", "src/c.rs", 2);
    let owner = acquire_parallel_slot(&a, "WI-LINKED-A").unwrap();
    let overlap = acquire_parallel_slot(&b, "WI-LINKED-B")
        .unwrap_err()
        .to_string();
    assert!(
        overlap.contains("parallel_slot_holder_conflict_or_unknown"),
        "{overlap}"
    );
    let independent = acquire_parallel_slot(&b, "WI-LINKED-C").unwrap();
    assert_ne!(owner.slot_id, independent.slot_id);
    release_parallel_slot(&b, "WI-LINKED-C", &independent.lease_id).unwrap();
    let common = native_git(
        &a,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    let directory = std::path::Path::new(&common).join(".ai-cockpit/parallel-slots/v1/leases");
    let preserved = directory.with_extension("preserved");
    std::fs::rename(&directory, &preserved).unwrap();
    std::fs::create_dir(&directory).unwrap();
    let replaced = acquire_parallel_slot(&b, "WI-LINKED-C")
        .unwrap_err()
        .to_string();
    assert!(
        replaced.contains("parallel_slot_store_identity_changed"),
        "{replaced}"
    );
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
    std::fs::remove_dir(&directory).unwrap();
    std::fs::rename(preserved, directory).unwrap();
    let interrupted = a.with_extension("moved");
    std::fs::rename(&a, &interrupted).unwrap();
    std::fs::create_dir(&a).unwrap();
    assert!(acquire_parallel_slot(&b, "WI-LINKED-C").is_err());
    assert!(release_parallel_slot(&a, "WI-LINKED-A", &owner.lease_id).is_err());
    std::fs::remove_dir(&a).unwrap();
    std::fs::rename(interrupted, &a).unwrap();
    release_parallel_slot(&a, "WI-LINKED-A", &owner.lease_id).unwrap();
    assert_eq!(
        acquire_parallel_slot(&b, "WI-LINKED-B").unwrap().slot_id,
        owner.slot_id
    );
}

#[test]
fn linked_worktree_legacy_occupation_is_preserved_and_only_original_exact_release_unblocks() {
    let (_area, a, b) = linked_fixture();
    declare_slot(&a, "WI-ORIGINAL", "src/original.rs", 2);
    declare_slot(&b, "WI-WAIT", "src/wait.rs", 2);
    declare_slot(&b, "WI-ALREADY-HELD", "src/held.rs", 2);
    let current = acquire_parallel_slot(&b, "WI-ALREADY-HELD").unwrap();
    let dir = a.join(".ai/parallel/leases");
    std::fs::create_dir_all(&dir).unwrap();
    let legacy = dir.join("slot-0.json");
    let fixture = cockpit_protocol::ParallelSlotLease {
        schema_version: 1,
        repository_id: cockpit_repository::repository_id(&a).to_string(),
        work_item_id: "WI-ORIGINAL".into(),
        slot_id: 0,
        lease_id: "known-historical-exact-lease".into(),
        max_workers: 2,
        acquired_at: "fixture-only".into(),
    };
    let bytes = serde_json::to_vec(&fixture).unwrap();
    std::fs::write(&legacy, &bytes).unwrap();
    let visible = cockpit_repository::observe_parallel_slots(&b).unwrap();
    let status = serde_json::to_value(&visible.status).unwrap();
    assert_eq!(status["status"], "quarantined");
    assert_eq!(status["quarantinedRecords"], 1);
    assert!(
        status["nextAction"]
            .as_str()
            .unwrap()
            .contains("do not mix older Runtime")
    );
    assert!(
        visible
            .observed_leases
            .iter()
            .any(|lease| lease == &current)
    );
    assert!(
        list_parallel_slots(&b)
            .unwrap_err()
            .to_string()
            .contains("parallel_slot_legacy_occupation_unsettled")
    );
    let started = std::time::Instant::now();
    eprintln!("parallel-slot IN acquire_original_waiter");
    let before = acquire_parallel_slot(&b, "WI-WAIT");
    eprintln!(
        "parallel-slot OUT acquire_original_waiter elapsed_ms={} acquired={}",
        started.elapsed().as_millis(),
        before.is_ok()
    );
    let before = before.unwrap_err().to_string();
    assert!(
        before.contains("parallel_slot_legacy_occupation_unsettled"),
        "{before}"
    );
    assert!(release_parallel_slot(&b, "WI-ORIGINAL", &fixture.lease_id).is_err());
    assert_eq!(std::fs::read(&legacy).unwrap(), bytes);
    release_parallel_slot(&a, "WI-ORIGINAL", &fixture.lease_id).unwrap();
    assert!(!legacy.exists());
    assert_eq!(list_parallel_slots(&b).unwrap(), vec![current.clone()]);
    release_parallel_slot(&b, "WI-ALREADY-HELD", &current.lease_id).unwrap();
    assert_eq!(acquire_parallel_slot(&b, "WI-WAIT").unwrap().slot_id, 0);
}
