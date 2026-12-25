use super::*;

const CUT_COMMON: &str = "COCKPIT_BACKFILL_TEST_COMMON";
const CUT_PHASE: &str = "COCKPIT_BACKFILL_TEST_CUT";
const CUT_EXIT: i32 = 74;

pub(super) fn cut_publication_if_requested(phase: &str) {
    if std::env::var_os(CUT_COMMON).is_some() && std::env::var(CUT_PHASE).as_deref() == Ok(phase) {
        std::process::exit(CUT_EXIT);
    }
}

fn publish(store: &DiscoveryStore, snapshot: &str) {
    store
        .publish_snapshot(
            store.observe_backfill().unwrap(),
            snapshot.into(),
            std::iter::empty(),
        )
        .unwrap();
}

#[test]
fn stale_backfill_writer_cannot_publish_after_snapshot_aba() {
    let common = tempfile::tempdir().unwrap();
    let first = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    let next = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    publish(&first, "head-a");
    let stale = first.observe_backfill().unwrap();
    let original = std::fs::read(first.entry_path("published")).unwrap();
    publish(&next, "head-b");
    publish(&next, "head-a");
    assert_eq!(
        std::fs::read(first.entry_path("published")).unwrap(),
        original
    );
    assert_eq!(
        first.publish_snapshot(stale, "stale-head".into(), [Ok("WI-001-stale".into())]),
        Err(StoreError::Busy),
    );
    assert_eq!(
        std::fs::read(first.entry_path("published")).unwrap(),
        original
    );
    assert!(first.next_page().unwrap().is_empty());
    assert!(!first.entry_path(&DiscoveryStore::page_file(1)).exists());
}

#[test]
fn backfill_missing_generation_cannot_cross_first_commit_or_a_replaced_directory() {
    let common = tempfile::tempdir().unwrap();
    let first = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    let next = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    let stale_absence = first.observe_backfill().unwrap();
    publish(&next, "head-a");
    assert_eq!(
        first.publish_snapshot(
            stale_absence,
            "stale-head".into(),
            [Ok("WI-001-stale".into())]
        ),
        Err(StoreError::Busy),
    );
    assert!(!first.entry_path(&DiscoveryStore::page_file(1)).exists());
    #[cfg(unix)]
    {
        let stale_directory = first.observe_backfill().unwrap();
        let displaced = common.path().join("displaced");
        std::fs::rename(&first.path, &displaced).unwrap();
        let replacement = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        publish(&replacement, "head-a");
        assert_eq!(
            first.publish_snapshot(
                stale_directory,
                "stale-head".into(),
                [Ok("WI-001-stale".into())]
            ),
            Err(StoreError::Busy),
        );
        assert!(!displaced.join(DiscoveryStore::page_file(1)).exists());
        assert!(
            !replacement
                .entry_path(&DiscoveryStore::page_file(1))
                .exists()
        );
    }
}

#[cfg(unix)]
#[test]
fn backfill_requires_the_exact_present_publisher_lock() {
    let common = tempfile::tempdir().unwrap();
    let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    let writer = BackfillWriter {
        observation: store.observe_backfill().unwrap(),
        lock: store.lock_publisher().unwrap(),
    };
    assert_eq!(writer.require_current(), Ok(()));
    std::fs::remove_file(store.entry_path(PUBLISHER_LOCK)).unwrap();
    assert_eq!(writer.require_current(), Err(StoreError::Busy));
    let replacement = store.lock_publisher().unwrap();
    assert_eq!(writer.require_current(), Err(StoreError::Busy));
    drop(replacement);
}

#[test]
fn backfill_loses_authority_at_the_real_marker_rename() {
    const NEXT_COMMON: &str = "COCKPIT_BACKFILL_TEST_LATE_NEXT_COMMON";
    if let Some(common) = std::env::var_os(NEXT_COMMON) {
        let replacement = DiscoveryStore::open(Path::new(&common), Lane::Backfill).unwrap();
        publish(&replacement, "head-b");
        return;
    }
    let common = tempfile::tempdir().unwrap();
    let first = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    publish(&first, "head-a");
    let first_generation = first.observe_backfill().unwrap();
    let displaced = common.path().join("displaced-at-commit");
    let inputs = (1..=CANDIDATES_PER_PAGE)
        .map(|index| Ok(format!("WI-{index:03}-first")))
        .chain(std::iter::from_fn(|| {
            std::fs::rename(&first.path, &displaced).unwrap();
            let later = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "cleanup_recheck::discovery::backfill_tests::backfill_loses_authority_at_the_real_marker_rename",
                ])
                .env(NEXT_COMMON, common.path())
                .output()
                .unwrap();
            assert!(
                later.status.success(),
                "replacement process failed: {}; stdout:\n{}\nstderr:\n{}",
                later.status,
                String::from_utf8_lossy(&later.stdout),
                String::from_utf8_lossy(&later.stderr)
            );
            assert_eq!(
                std::fs::read(first.entry_path(PUBLISHED)).unwrap(),
                br#"{"last_page":0,"snapshot":"head-b"}"#
            );
            None
        }));
    assert_eq!(
        first.publish_snapshot(first_generation, "stale-head".into(), inputs),
        Err(StoreError::Busy),
    );
    assert_eq!(
        std::fs::read(displaced.join(PUBLISHED)).unwrap(),
        br#"{"last_page":0,"snapshot":"head-a"}"#
    );
    let replacement = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
    assert_eq!(
        std::fs::read(replacement.entry_path(PUBLISHED)).unwrap(),
        br#"{"last_page":0,"snapshot":"head-b"}"#
    );
    assert!(replacement.next_page().unwrap().is_empty());
    assert!(
        !replacement
            .entry_path(&DiscoveryStore::page_file(1))
            .exists()
    );
    let live = DiscoveryStore::open(common.path(), Lane::Live).unwrap();
    live.publish(vec!["WI-003-live".into()]).unwrap();
    assert_eq!(live.next_page().unwrap()[0].id, "WI-003-live");
}

#[test]
fn backfill_process_interruption_keeps_v1_marker_atomic_and_reopens() {
    if let Some(common) = std::env::var_os(CUT_COMMON) {
        let writer = DiscoveryStore::open(Path::new(&common), Lane::Backfill).unwrap();
        writer
            .publish_snapshot(
                writer.observe_backfill().unwrap(),
                "head-b".into(),
                [Ok("WI-001-new".into())],
            )
            .unwrap();
        panic!("commit point was not reached");
    }
    for phase in ["before", "after"] {
        let common = tempfile::tempdir().unwrap();
        {
            let writer = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
            publish(&writer, "head-a");
        }
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "cleanup_recheck::discovery::backfill_tests::backfill_process_interruption_keeps_v1_marker_atomic_and_reopens"])
            .env(CUT_COMMON, common.path())
            .env(CUT_PHASE, phase)
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(CUT_EXIT),
            "wrong process exit at {phase}: {}; stdout:\n{}\nstderr:\n{}",
            result.status,
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        let reader = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        if phase == "before" {
            assert_eq!(
                std::fs::read(reader.entry_path("published")).unwrap(),
                br#"{"last_page":0,"snapshot":"head-a"}"#
            );
            assert!(reader.next_page().unwrap().is_empty());
        } else {
            assert_eq!(
                std::fs::read(reader.entry_path("published")).unwrap(),
                br#"{"last_page":1,"snapshot":"head-b"}"#
            );
            assert_eq!(reader.next_page().unwrap()[0].id, "WI-001-new");
        }
        let live = DiscoveryStore::open(common.path(), Lane::Live).unwrap();
        live.publish(vec!["WI-003-live".into()]).unwrap();
        assert_eq!(live.next_page().unwrap()[0].id, "WI-003-live");
        reader
            .publish_snapshot(
                reader.observe_backfill().unwrap(),
                "head-b".into(),
                [Ok("WI-001-new".into())],
            )
            .unwrap();
        assert_eq!(
            std::fs::read(reader.entry_path("published")).unwrap(),
            br#"{"last_page":1,"snapshot":"head-b"}"#
        );
        assert_eq!(reader.next_page().unwrap()[0].id, "WI-001-new");
        assert!(!reader.entry_path(&DiscoveryStore::page_file(2)).exists());
    }
}
