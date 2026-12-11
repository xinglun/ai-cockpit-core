use super::*;

#[test]
fn publication_rejects_changed_topology_without_granting_or_erasing_a_slot() {
    let directory = tempfile::tempdir().unwrap();
    let unrelated = tempfile::tempdir().unwrap();
    let open = |root: &Path| {
        assert!(
            std::process::Command::new("git")
                .current_dir(root)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success()
        );
        SlotStore::open(&root.canonicalize().unwrap()).unwrap()
    };
    let store = open(directory.path());
    let separate = open(unrelated.path());
    let _lock = store.mutation_lock().unwrap();
    let _separate_lock = separate.mutation_lock().unwrap();
    let retained = slot_path(&store.leases, 0);
    let attempted = slot_path(&store.leases, 1);
    let independent = slot_path(&separate.leases, 0);
    commit_parallel_slot_lease(
        &retained,
        b"original",
        || store.require_current(),
        || store.require_current(),
    )
    .unwrap();

    let root = directory.path().canonicalize().unwrap();
    let common = cockpit_git::GitRepository::discover(&root)
        .unwrap()
        .topology()
        .unwrap()
        .common_dir;
    let denied = commit_parallel_slot_lease(
        &attempted,
        b"candidate",
        || {
            let mut staged = fs::read_dir(&store.leases)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path != &retained);
            assert_eq!(fs::read(staged.next().unwrap()).unwrap(), b"candidate");
            assert!(staged.next().is_none() && !attempted.exists());
            store.require_observed_topology(&separate.holder, &common, || {
                panic!("a mismatched holder must not be accepted")
            })
        },
        || panic!("post-publication validation must not run after refusal"),
    )
    .unwrap_err();
    assert!(
        denied
            .to_string()
            .contains("parallel_slot_topology_changed")
    );
    assert!(!attempted.exists());
    assert_eq!(fs::read_dir(&store.leases).unwrap().count(), 1);
    assert_eq!(fs::read(&retained).unwrap(), b"original");

    let denied_after = commit_parallel_slot_lease(
        &attempted,
        b"candidate",
        || store.require_current(),
        || {
            assert_eq!(fs::read(&attempted).unwrap(), b"candidate");
            store.require_observed_topology(&store.holder, &common, || Ok([u64::MAX; 2]))
        },
    )
    .unwrap_err();
    assert!(
        denied_after
            .to_string()
            .contains("parallel_slot_topology_changed")
    );
    assert_eq!(fs::read(&attempted).unwrap(), b"candidate");
    assert_eq!(fs::read(&retained).unwrap(), b"original");

    commit_parallel_slot_lease(
        &independent,
        b"independent",
        || separate.require_current(),
        || separate.require_current(),
    )
    .unwrap();
    assert_eq!(fs::read(independent).unwrap(), b"independent");
}
