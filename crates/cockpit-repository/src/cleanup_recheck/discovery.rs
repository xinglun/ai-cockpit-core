use cap_std::fs::Dir;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
#[cfg(unix)]
use cap_std::fs::OpenOptions;
#[cfg(unix)]
use std::{
    fs::File,
    io::Read,
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(unix)]
#[path = "discovery_backfill_rule.rs"]
mod backfill_rule;
#[cfg(unix)]
use backfill_rule::may_publish_backfill;

#[cfg(unix)]
static BACKFILL_STAGING_ID: AtomicU64 = AtomicU64::new(0);
const PUBLISHED: &str = "published";
#[cfg(unix)]
const PUBLISHER_LOCK: &str = "publisher.lock";

pub(super) const CANDIDATES_PER_PAGE: usize = 8;
const MAX_PAGE_BYTES: u64 = 8 * 1024;
const MAX_POSITION_BYTES: u64 = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StoreError {
    Busy,
    Unavailable,
    Invalid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Position {
    page: u64,
    offset: usize,
    round_end: u64,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    last_page: u64,
    snapshot: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CandidatePage {
    ids: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Hint {
    pub(super) id: String,
    pub(super) position: Position,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lane {
    Live,
    Backfill,
    Hosted,
}

impl Lane {
    fn directory(self) -> &'static str {
        match self {
            Self::Live => "cockpit-cleanup-live-v1",
            Self::Backfill => "cockpit-cleanup-backfill-v1",
            Self::Hosted => "cockpit-cleanup-hosted-v1",
        }
    }
}

struct PublisherLock(std::fs::File);

impl Drop for PublisherLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct PhysicalIdentity(u64, u64);

#[cfg(unix)]
fn physical_identity(file: &File) -> Result<PhysicalIdentity, StoreError> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| StoreError::Unavailable)?;
    if metadata.ino() == 0 {
        return Err(StoreError::Unavailable);
    }
    Ok(PhysicalIdentity(metadata.dev(), metadata.ino()))
}

fn valid_backfill_snapshot(snapshot: &str) -> bool {
    !snapshot.is_empty() && snapshot.len() <= 128
}

#[cfg(unix)]
struct PinnedPublication {
    _file: File,
    identity: PhysicalIdentity,
}

pub(super) struct BackfillObservation<'a> {
    store: &'a DiscoveryStore,
    #[cfg(unix)]
    generation: Option<PinnedPublication>,
    publication: Publication,
}

impl BackfillObservation<'_> {
    pub(super) fn snapshot(&self) -> Option<&str> {
        self.publication.snapshot.as_deref()
    }
}

#[cfg(unix)]
struct BackfillWriter<'a> {
    observation: BackfillObservation<'a>,
    lock: PublisherLock,
}

#[cfg(unix)]
impl BackfillWriter<'_> {
    fn require_current(&self) -> Result<(), StoreError> {
        let store = self.observation.store;
        let common = store.path.parent().ok_or(StoreError::Invalid)?;
        let reachable =
            DiscoveryStore::open_existing(common, Lane::Backfill)?.ok_or(StoreError::Busy)?;
        let pinned_directory = store
            .directory
            .try_clone()
            .map_err(|_| StoreError::Unavailable)?;
        let pinned_directory = physical_identity(&pinned_directory.into_std_file())?;
        let reachable_directory = physical_identity(&reachable.directory.into_std_file())?;
        let current_lock = store.open_private_file(PUBLISHER_LOCK)?;
        let (pinned_lock, reachable_lock) = match current_lock {
            Some(current) => (
                Some(physical_identity(&self.lock.0)?),
                Some(physical_identity(&current)?),
            ),
            None => (None, None),
        };
        let observed = self
            .observation
            .generation
            .as_ref()
            .map(|entry| entry.identity);
        let current = store
            .open_private_file(PUBLISHED)?
            .as_ref()
            .map(physical_identity)
            .transpose()?;
        if !may_publish_backfill!(
            pinned_directory => reachable_directory,
            pinned_lock => reachable_lock,
            observed => current
        ) {
            return Err(StoreError::Busy);
        }
        Ok(())
    }

    fn stage_page(&self, after: u64, ids: Vec<String>) -> Result<u64, StoreError> {
        let page = CandidatePage { ids };
        DiscoveryStore::validate_page(&page)?;
        let number = after.checked_add(1).ok_or(StoreError::Invalid)?;
        self.replace_bound(&DiscoveryStore::page_file(number), &page, MAX_PAGE_BYTES)?;
        Ok(number)
    }

    fn publish(self, last_page: u64, snapshot: String) -> Result<(), StoreError> {
        self.replace_bound(
            PUBLISHED,
            &Publication {
                last_page,
                snapshot: Some(snapshot),
            },
            MAX_POSITION_BYTES,
        )
    }

    fn replace_bound(
        &self,
        name: &str,
        value: &impl Serialize,
        maximum_bytes: u64,
    ) -> Result<(), StoreError> {
        let store = self.observation.store;
        let bytes = serde_json::to_vec(value).map_err(|_| StoreError::Invalid)?;
        if bytes.len() as u64 > maximum_bytes {
            return Err(StoreError::Invalid);
        }
        let sequence = BACKFILL_STAGING_ID.fetch_add(1, Ordering::Relaxed);
        let temporary = format!("backfill-{name}.tmp-{}-{sequence}", std::process::id());
        let mut stale = None;
        let result = crate::evidence_store::replace_cap_staged(
            &store.directory,
            name,
            &store.entry_path(name),
            &bytes,
            (&store.directory, &temporary),
            |_| {
                if let Err(error) = self.require_current() {
                    stale = Some(error);
                    return Err(crate::ObserverError::State {
                        path: store.entry_path(name),
                        message:
                            "backfill writer no longer owns the observed publication generation"
                                .into(),
                    });
                }
                #[cfg(test)]
                if name == PUBLISHED {
                    backfill_tests::cut_publication_if_requested("before");
                }
                Ok(())
            },
        );
        if let Some(error) = stale {
            return Err(error);
        }
        result.map_err(|_| StoreError::Unavailable)?;
        #[cfg(test)]
        if name == PUBLISHED {
            backfill_tests::cut_publication_if_requested("after");
        }
        Ok(())
    }
}

pub(super) struct DiscoveryStore {
    lane: Lane,
    path: PathBuf,
    directory: Dir,
}

impl DiscoveryStore {
    pub(super) fn open_existing(common: &Path, lane: Lane) -> Result<Option<Self>, StoreError> {
        let common_dir = Dir::open_ambient_dir(common, cap_std::ambient_authority())
            .map_err(|_| StoreError::Unavailable)?;
        let name = lane.directory();
        let path = common.join(name);
        match common_dir.symlink_metadata(name) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StoreError::Unavailable),
        }
        let directory = crate::open_cap_directory_nofollow_strict(&common_dir, name, &path)
            .map_err(|_| StoreError::Unavailable)?;
        Ok(Some(Self {
            lane,
            path,
            directory,
        }))
    }

    pub(super) fn open(common: &::std::path::Path, lane: Lane) -> Result<Self, StoreError> {
        let directory = Dir::open_ambient_dir(common, cap_std::ambient_authority())
            .map_err(|_| StoreError::Unavailable)?;
        let name = lane.directory();
        let common_path: &::std::path::Path = common;
        let path = common_path.join(name);
        let directory = crate::create_and_open_cap_directory(&directory, name, &path)
            .map_err(|_| StoreError::Unavailable)?;
        Ok(Self {
            lane,
            path,
            directory,
        })
    }

    pub(super) fn publish(&self, ids: Vec<String>) -> Result<(), StoreError> {
        self.publish_page(ids, Lane::Live)
    }

    fn publish_page(&self, ids: Vec<String>, lane: Lane) -> Result<(), StoreError> {
        if self.lane != lane {
            return Err(StoreError::Invalid);
        }
        let page = CandidatePage { ids };
        Self::validate_page(&page)?;
        let _lock = self.lock_publisher()?;
        let mut publication = self.publication()?;
        let next_page = publication
            .last_page
            .checked_add(1)
            .ok_or(StoreError::Invalid)?;
        self.write(&Self::page_file(next_page), &page)?;
        publication.last_page = next_page;
        self.write("published", &publication)
    }

    #[cfg(unix)]
    fn open_private_file(&self, name: &str) -> Result<Option<File>, StoreError> {
        let metadata = match self.directory.symlink_metadata(name) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StoreError::Unavailable),
        };
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(StoreError::Invalid);
        }
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        let file = self
            .directory
            .open_with(name, &options)
            .map_err(|_| StoreError::Unavailable)?
            .into_std();
        if !file
            .metadata()
            .map_err(|_| StoreError::Unavailable)?
            .is_file()
        {
            return Err(StoreError::Invalid);
        }
        Ok(Some(file))
    }

    #[cfg(unix)]
    fn read_publication_file(mut file: impl Read) -> Result<Publication, StoreError> {
        let mut bytes = Vec::new();
        file.by_ref()
            .take(MAX_POSITION_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| StoreError::Unavailable)?;
        if bytes.len() as u64 > MAX_POSITION_BYTES {
            return Err(StoreError::Invalid);
        }
        serde_json::from_slice(&bytes).map_err(|_| StoreError::Invalid)
    }

    pub(super) fn observe_backfill(&self) -> Result<BackfillObservation<'_>, StoreError> {
        if self.lane != Lane::Backfill {
            return Err(StoreError::Invalid);
        }
        #[cfg(unix)]
        let (generation, publication) = match self.open_private_file(PUBLISHED)? {
            None => (None, Publication::default()),
            Some(mut file) => {
                let identity = physical_identity(&file)?;
                let publication = Self::read_publication_file(&mut file)?;
                (
                    Some(PinnedPublication {
                        _file: file,
                        identity,
                    }),
                    publication,
                )
            }
        };
        #[cfg(not(unix))]
        let publication = self.publication()?;
        Ok(BackfillObservation {
            store: self,
            #[cfg(unix)]
            generation,
            publication,
        })
    }

    pub(super) fn publish_snapshot(
        &self,
        observation: BackfillObservation<'_>,
        snapshot: String,
        ids: impl IntoIterator<Item = Result<String, StoreError>>,
    ) -> Result<(), StoreError> {
        if !valid_backfill_snapshot(&snapshot) || !std::ptr::eq(self, observation.store) {
            return Err(StoreError::Invalid);
        }
        #[cfg(unix)]
        {
            let lock = self.lock_publisher()?;
            let writer = BackfillWriter { observation, lock };
            writer.require_current()?;
            if writer.observation.snapshot() == Some(snapshot.as_str()) {
                return Ok(());
            }
            let page_number = Self::stage_snapshot_pages(
                writer.observation.publication.last_page,
                ids,
                |after, ids| writer.stage_page(after, ids),
            )?;
            writer.publish(page_number, snapshot)
        }
        #[cfg(not(unix))]
        {
            let _lock = self.lock_publisher()?;
            let publication = self.publication()?;
            if publication.snapshot.as_deref() == Some(snapshot.as_str()) {
                return Ok(());
            }
            if publication.snapshot.as_deref() != observation.snapshot() {
                return Err(StoreError::Busy);
            }
            let last_page =
                Self::stage_snapshot_pages(publication.last_page, ids, |after, ids| {
                    self.stage_page(after, ids)
                })?;
            self.write(
                PUBLISHED,
                &Publication {
                    last_page,
                    snapshot: Some(snapshot),
                },
            )
        }
    }

    fn stage_snapshot_pages(
        mut page_number: u64,
        ids: impl IntoIterator<Item = Result<String, StoreError>>,
        stage: impl Fn(u64, Vec<String>) -> Result<u64, StoreError>,
    ) -> Result<u64, StoreError> {
        let mut next = Vec::with_capacity(CANDIDATES_PER_PAGE);
        for id in ids {
            next.push(id?);
            if next.len() == CANDIDATES_PER_PAGE {
                page_number = stage(page_number, std::mem::take(&mut next))?;
                next.reserve(CANDIDATES_PER_PAGE);
            }
        }
        if !next.is_empty() {
            page_number = stage(page_number, next)?;
        }
        Ok(page_number)
    }

    pub(super) fn snapshot(&self) -> Result<Option<String>, StoreError> {
        Ok(self.publication()?.snapshot)
    }

    fn stage_page(&self, after: u64, ids: Vec<String>) -> Result<u64, StoreError> {
        let page = CandidatePage { ids };
        Self::validate_page(&page)?;
        let number = after.checked_add(1).ok_or(StoreError::Invalid)?;
        self.write(&Self::page_file(number), &page)?;
        Ok(number)
    }

    fn lock_publisher(&self) -> Result<PublisherLock, StoreError> {
        let name = "publisher.lock";
        let lock =
            crate::open_or_create_cap_nofollow(&self.directory, name, &self.entry_path(name))
                .map_err(|_| StoreError::Unavailable)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(StoreError::Busy),
            Err(std::fs::TryLockError::Error(_)) => return Err(StoreError::Unavailable),
        }
        Ok(PublisherLock(lock))
    }

    pub(super) fn next_page(&self) -> Result<Vec<Hint>, StoreError> {
        let high_water = self.high_water()?;
        let after = self.read::<Position>("visited", MAX_POSITION_BYTES)?;
        if let Some(position) = after
            && (position.page == 0
                || position.page > position.round_end
                || position.round_end > high_water
                || position.offset >= CANDIDATES_PER_PAGE)
        {
            return Err(StoreError::Invalid);
        }
        if high_water == 0 {
            return Ok(Vec::new());
        }
        let page_number = after.map_or(1, |position| position.page);
        let page = self.load_page(page_number)?;
        let (page_number, page, offset, round_end) = match after {
            None => (page_number, page, 0, high_water),
            Some(position) if position.offset >= page.ids.len() => return Err(StoreError::Invalid),
            Some(position) if position.offset.saturating_add(1) < page.ids.len() => (
                page_number,
                page,
                position.offset.saturating_add(1),
                position.round_end,
            ),
            Some(position) => {
                let (next, round_end) = if page_number < position.round_end {
                    (
                        page_number.checked_add(1).ok_or(StoreError::Invalid)?,
                        position.round_end,
                    )
                } else {
                    (1, high_water)
                };
                if next == page_number {
                    (page_number, page, 0, round_end)
                } else {
                    (next, self.load_page(next)?, 0, round_end)
                }
            }
        };
        Ok(page
            .ids
            .into_iter()
            .enumerate()
            .skip(offset)
            .map(|(offset, id)| Hint {
                id,
                position: Position {
                    page: page_number,
                    offset,
                    round_end,
                },
            })
            .collect())
    }

    pub(super) fn mark_visited(&self, hint: &Hint) -> Result<(), StoreError> {
        if hint.position.offset >= CANDIDATES_PER_PAGE {
            return Err(StoreError::Invalid);
        }
        self.write("visited", &hint.position)
    }

    fn high_water(&self) -> Result<u64, StoreError> {
        Ok(self.publication()?.last_page)
    }

    fn publication(&self) -> Result<Publication, StoreError> {
        Ok(self
            .read("published", MAX_POSITION_BYTES)?
            .unwrap_or_default())
    }

    fn entry_path(&self, name: &str) -> PathBuf {
        let directory: &::std::path::Path = &self.path;
        directory.join(name)
    }

    fn page_file(page: u64) -> String {
        format!("page-{page:020}.json")
    }

    fn validate_page(page: &CandidatePage) -> Result<(), StoreError> {
        if page.ids.is_empty()
            || page.ids.len() > CANDIDATES_PER_PAGE
            || page
                .ids
                .iter()
                .any(|id| id.len() > 512 || crate::validate_work_item_id(id).is_err())
        {
            return Err(StoreError::Invalid);
        }
        Ok(())
    }

    fn load_page(&self, page: u64) -> Result<CandidatePage, StoreError> {
        let page = self
            .read(&Self::page_file(page), MAX_PAGE_BYTES)?
            .ok_or(StoreError::Invalid)?;
        Self::validate_page(&page)?;
        Ok(page)
    }

    fn read<T: DeserializeOwned>(&self, name: &str, limit: u64) -> Result<Option<T>, StoreError> {
        let bytes = match crate::evidence_store::read_cap_file_nofollow_bounded(
            &self.directory,
            name,
            &self.entry_path(name),
            limit,
        ) {
            Ok(bytes) => bytes,
            Err(crate::ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(None);
            }
            Err(_) => return Err(StoreError::Unavailable),
        };
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| StoreError::Invalid)
    }

    fn write(&self, name: &str, value: &impl Serialize) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec(value).map_err(|_| StoreError::Invalid)?;
        if u64::try_from(bytes.len()).map_err(|_| StoreError::Invalid)? > MAX_PAGE_BYTES {
            return Err(StoreError::Invalid);
        }
        crate::evidence_store::atomic_replace_cap_strict(
            &self.directory,
            name,
            &self.entry_path(name),
            &bytes,
        )
        .map_err(|_| StoreError::Unavailable)
    }
}

pub(super) fn publish_local_inventory(
    primary: &Path,
    observation: BackfillObservation<'_>,
    snapshot: String,
) -> Result<(), StoreError> {
    if observation.snapshot() == Some(snapshot.as_str()) {
        return Ok(());
    }
    let root = Dir::open_ambient_dir(primary, cap_std::ambient_authority())
        .map_err(|_| StoreError::Unavailable)?;
    let directories = [".ai", "work-items", "archive"];
    let mut directory = root;
    let mut path = primary.to_path_buf();
    for name in directories {
        path.push(name);
        directory = match crate::open_cap_directory_nofollow_strict(&directory, name, &path) {
            Ok(directory) => directory,
            Err(crate::ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return observation.store.publish_snapshot(
                    observation,
                    snapshot,
                    std::iter::empty(),
                );
            }
            Err(_) => return Err(StoreError::Unavailable),
        };
    }
    let ids = directory
        .entries()
        .map_err(|_| StoreError::Unavailable)?
        .filter_map(|entry| match entry {
            Err(_) => Some(Err(StoreError::Unavailable)),
            Ok(entry) => {
                let name = entry.file_name();
                let id = name.to_str()?.strip_suffix(".contract.json")?;
                if id.len() > 512 || crate::validate_work_item_id(id).is_err() {
                    return None;
                }
                Some(Ok(id.to_owned()))
            }
        });
    observation
        .store
        .publish_snapshot(observation, snapshot, ids)
}

#[cfg(all(test, unix))]
#[path = "discovery_backfill_tests.rs"]
mod backfill_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn publish_backfill_fixture(
        store: &DiscoveryStore,
        ids: Vec<String>,
    ) -> Result<(), StoreError> {
        store.publish_page(ids, Lane::Backfill)
    }

    #[test]
    fn cursor_continues_at_page_and_offset_after_reopen() {
        let common = tempfile::tempdir().unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        for batch in [
            vec!["WI-001-old", "WI-002-old"],
            vec!["WI-003-old", "WI-004-old"],
        ] {
            publish_backfill_fixture(&store, batch.into_iter().map(str::to_owned).collect())
                .unwrap();
        }
        drop(store);
        let mut visited = Vec::new();
        for _ in 0..5 {
            let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
            let page = store.next_page().unwrap();
            let hint = page.first().unwrap();
            store.mark_visited(hint).unwrap();
            visited.push(hint.id.clone());
        }
        assert_eq!(
            visited,
            [
                "WI-001-old",
                "WI-002-old",
                "WI-003-old",
                "WI-004-old",
                "WI-001-old"
            ]
        );
    }

    #[test]
    fn continuous_new_pages_do_not_prevent_a_retry_of_old_candidates() {
        let common = tempfile::tempdir().unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        publish_backfill_fixture(&store, vec!["WI-001-old".into()]).unwrap();
        publish_backfill_fixture(&store, vec!["WI-002-old".into()]).unwrap();
        let mut visited = Vec::new();
        for number in 3..=5 {
            let page = store.next_page().unwrap();
            let hint = page.first().unwrap();
            store.mark_visited(hint).unwrap();
            visited.push(hint.id.clone());
            publish_backfill_fixture(&store, vec![format!("WI-{number:03}-new")]).unwrap();
        }
        assert_eq!(visited, ["WI-001-old", "WI-002-old", "WI-001-old"]);
    }

    #[test]
    fn cursor_persists_across_independent_processes() {
        const PATH: &str = "COCKPIT_DISCOVERY_TEST_COMMON";
        if let Some(common) = std::env::var_os(PATH) {
            let store =
                DiscoveryStore::open(std::path::Path::new(&common), Lane::Backfill).unwrap();
            let hints = store.next_page().unwrap();
            store.mark_visited(hints.first().unwrap()).unwrap();
            return;
        }
        let common = tempfile::tempdir().unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        publish_backfill_fixture(&store, vec!["WI-001-old".into(), "WI-002-old".into()]).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cleanup_recheck::discovery::tests::cursor_persists_across_independent_processes",
            ])
            .env(PATH, common.path())
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "discovery cursor process failed: {}; stdout:\n{}\nstderr:\n{}",
            child.status,
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        assert_eq!(store.next_page().unwrap()[0].id, "WI-002-old");
    }

    #[test]
    fn staged_page_without_published_marker_is_neither_visible_nor_a_gap() {
        let common = tempfile::tempdir().unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        store
            .write(
                &DiscoveryStore::page_file(1),
                &CandidatePage {
                    ids: vec!["WI-001-before-crash".into()],
                },
            )
            .unwrap();
        drop(store);
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        assert!(store.next_page().unwrap().is_empty());
        publish_backfill_fixture(&store, vec!["WI-002-recovered".into()]).unwrap();
        let page = store.next_page().unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].id, "WI-002-recovered");
    }

    #[test]
    fn incomplete_backfill_leaves_live_lane_available_and_old_generation_visible() {
        let common = tempfile::tempdir().unwrap();
        let backfill = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        publish_backfill_fixture(&backfill, vec!["WI-001-old".into()]).unwrap();
        let live = DiscoveryStore::open(common.path(), Lane::Live).unwrap();
        let interrupted = (2..=CANDIDATES_PER_PAGE + 1)
            .map(|number| Ok(format!("WI-{number:03}-old")))
            .chain(std::iter::once(Err(StoreError::Unavailable)));
        assert_eq!(
            backfill.publish_snapshot(
                backfill.observe_backfill().unwrap(),
                "snapshot-after-interruption".into(),
                interrupted
            ),
            Err(StoreError::Unavailable)
        );
        assert_eq!(backfill.next_page().unwrap()[0].id, "WI-001-old");
        live.publish(vec!["WI-020-live".into()]).unwrap();
        assert_eq!(live.next_page().unwrap()[0].id, "WI-020-live");
        assert_eq!(backfill.snapshot().unwrap(), None);
        let older = (2..=CANDIDATES_PER_PAGE + 2).map(|number| Ok(format!("WI-{number:03}-old")));
        backfill
            .publish_snapshot(
                backfill.observe_backfill().unwrap(),
                "snapshot-after-interruption".into(),
                older,
            )
            .unwrap();
        backfill
            .mark_visited(&backfill.next_page().unwrap()[0])
            .unwrap();
        assert_eq!(
            backfill.snapshot().unwrap().as_deref(),
            Some("snapshot-after-interruption")
        );
        backfill
            .publish_snapshot(
                backfill.observe_backfill().unwrap(),
                "snapshot-after-interruption".into(),
                std::iter::once(Err(StoreError::Invalid)),
            )
            .unwrap();
        let first = backfill.next_page().unwrap()[0].clone();
        assert_eq!(first.id, "WI-002-old");
        assert_eq!(live.next_page().unwrap()[0].id, "WI-020-live");
    }

    #[test]
    fn local_inventory_reads_only_candidate_names_and_publishes_bounded_pages() {
        let primary = tempfile::tempdir().unwrap();
        let common = tempfile::tempdir().unwrap();
        let archive = primary
            .path()
            .join(".ai")
            .join("work-items")
            .join("archive");
        std::fs::create_dir_all(&archive).unwrap();
        let expected: std::collections::BTreeSet<_> = (1..=15)
            .map(|number| format!("WI-{number:03}-old"))
            .collect();
        for id in &expected {
            std::fs::write(archive.join(format!("{id}.contract.json")), "not a receipt").unwrap();
        }
        std::fs::write(archive.join("unrelated.txt"), "ignore").unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        publish_local_inventory(
            primary.path(),
            store.observe_backfill().unwrap(),
            "local-bootstrap".into(),
        )
        .unwrap();
        let mut observed = std::collections::BTreeSet::new();
        for _ in 0..expected.len() {
            let hints = store.next_page().unwrap();
            assert!(hints.len() <= CANDIDATES_PER_PAGE);
            let hint = hints.first().unwrap();
            store.mark_visited(hint).unwrap();
            observed.insert(hint.id.clone());
        }
        assert_eq!(observed, expected);
        assert_eq!(
            store.snapshot().unwrap().as_deref(),
            Some("local-bootstrap")
        );
    }

    #[test]
    fn absent_committed_page_is_not_an_empty_queue() {
        let common = tempfile::tempdir().unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        store
            .write(
                "published",
                &Publication {
                    last_page: 1,
                    snapshot: None,
                },
            )
            .unwrap();
        assert_eq!(store.next_page(), Err(StoreError::Invalid));
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HostedRegistration<T> {
    id: String,
    page: u64,
    value: T,
}

impl DiscoveryStore {
    fn hosted_registration_file(&self, id: &str) -> Result<String, StoreError> {
        if self.lane != Lane::Hosted || id.len() > 512 || crate::validate_work_item_id(id).is_err()
        {
            return Err(StoreError::Invalid);
        }
        let digest = cockpit_core::Digest::sha256_bytes(id.as_bytes());
        Ok(format!("binding-{}.json", &digest.as_str()[7..]))
    }

    fn hosted_observation_file(&self, id: &str) -> Result<String, StoreError> {
        Ok(self
            .hosted_registration_file(id)?
            .replacen("binding-", "observation-", 1))
    }

    pub(super) fn write_hosted_observation(
        &self,
        id: &str,
        observation: &impl Serialize,
    ) -> Result<(), StoreError> {
        self.write(&self.hosted_observation_file(id)?, observation)
    }

    pub(super) fn read_hosted_observation<T: DeserializeOwned>(
        &self,
        id: &str,
    ) -> Result<Option<T>, StoreError> {
        self.read(&self.hosted_observation_file(id)?, MAX_PAGE_BYTES)
    }

    fn hosted_registration_is_visible(
        &self,
        page: u64,
        high_water: u64,
        id: &str,
    ) -> Result<bool, StoreError> {
        if page == 0 {
            return Err(StoreError::Invalid);
        }
        Ok(page <= high_water && self.load_page(page)?.ids.iter().any(|item| item == id))
    }

    pub(super) fn register_hosted_handoff<T: DeserializeOwned + Serialize + Eq>(
        &self,
        id: &str,
        value: &T,
    ) -> Result<(), StoreError> {
        let file = self.hosted_registration_file(id)?;
        let _lock = self.lock_publisher()?;
        let mut publication = self.publication()?;
        if let Some(previous) = self.read::<HostedRegistration<T>>(&file, MAX_PAGE_BYTES)? {
            if previous.id != id {
                return Err(StoreError::Invalid);
            }
            if self.hosted_registration_is_visible(previous.page, publication.last_page, id)? {
                return if &previous.value == value {
                    Ok(())
                } else {
                    Err(StoreError::Invalid)
                };
            }
        }
        let ids = vec![id.to_owned()];
        let page = publication
            .last_page
            .checked_add(1)
            .ok_or(StoreError::Invalid)?;
        self.write(
            &file,
            &HostedRegistration {
                id: id.to_owned(),
                page,
                value,
            },
        )?;
        publication.last_page = self.stage_page(publication.last_page, ids)?;
        self.write("published", &publication)
    }

    pub(super) fn replace_hosted_handoff<T: DeserializeOwned + Serialize + Eq>(
        &self,
        id: &str,
        expected: &T,
        next: &T,
    ) -> Result<(), StoreError> {
        let file = self.hosted_registration_file(id)?;
        let _lock = self.lock_publisher()?;
        let Some(current) = self.read::<HostedRegistration<T>>(&file, MAX_PAGE_BYTES)? else {
            return Err(StoreError::Invalid);
        };
        if current.id != id
            || &current.value != expected
            || !self.hosted_registration_is_visible(current.page, self.high_water()?, id)?
        {
            return Err(StoreError::Invalid);
        }
        self.write(
            &file,
            &HostedRegistration {
                id: current.id,
                page: current.page,
                value: next,
            },
        )
    }

    pub(super) fn read_hosted_handoff<T: DeserializeOwned>(
        &self,
        id: &str,
    ) -> Result<Option<T>, StoreError> {
        let file = self.hosted_registration_file(id)?;
        let Some(record) = self.read::<HostedRegistration<T>>(&file, MAX_PAGE_BYTES)? else {
            return Ok(None);
        };
        if record.id != id {
            return Err(StoreError::Invalid);
        }
        Ok(self
            .hosted_registration_is_visible(record.page, self.high_water()?, id)?
            .then_some(record.value))
    }
}

#[cfg(test)]
mod hosted_handoff_resume_tests {
    use super::*;

    #[test]
    fn hosted_handoff_resume_registration_survives_reopen_without_replay_duplicates() {
        let common = tempfile::tempdir().unwrap();
        let bind = ("review-7".to_owned(), "reviewed-head".to_owned());
        let id = "WI-071-delivery";
        {
            let registration = DiscoveryStore::open(common.path(), Lane::Hosted).unwrap();
            registration.register_hosted_handoff(id, &bind).unwrap();
            registration.register_hosted_handoff(id, &bind).unwrap();
            assert_eq!(
                registration.register_hosted_handoff(
                    id,
                    &("review-7".to_owned(), "different-head".to_owned())
                ),
                Err(StoreError::Invalid)
            );
        }
        let reopened = DiscoveryStore::open(common.path(), Lane::Hosted).unwrap();
        assert_eq!(reopened.high_water(), Ok(1));
        assert_eq!(reopened.next_page().unwrap()[0].id, id);
        assert_eq!(
            reopened
                .read_hosted_handoff::<(String, String)>(id)
                .unwrap(),
            Some(bind)
        );
    }
    #[test]
    fn hosted_handoff_resume_replays_after_payload_write_without_published_index() {
        let common = tempfile::tempdir().unwrap();
        let id = "WI-071-interrupted";
        let other = "WI-072-published";
        let value = "reviewed-head".to_owned();
        {
            let store = DiscoveryStore::open(common.path(), Lane::Hosted).unwrap();
            let file = store.hosted_registration_file(id).unwrap();
            store
                .write(
                    &file,
                    &HostedRegistration {
                        id: id.into(),
                        page: 1,
                        value: &value,
                    },
                )
                .unwrap();
        }
        let store = DiscoveryStore::open(common.path(), Lane::Hosted).unwrap();
        assert_eq!(store.read_hosted_handoff::<String>(id), Ok(None));
        store.register_hosted_handoff(other, &value).unwrap();
        assert_eq!(store.read_hosted_handoff::<String>(id), Ok(None));
        store.register_hosted_handoff(id, &value).unwrap();
        assert_eq!(store.read_hosted_handoff(id), Ok(Some(value)));
        assert_eq!(store.high_water(), Ok(2));
    }
}

#[cfg(test)]
#[test]
fn hosted_handoff_resume_replaces_only_exact_predecessor_without_new_page() {
    let common = tempfile::tempdir().unwrap();
    let id = "WI-071-same-review";
    let old = "verified-source-one".to_owned();
    let next = "verified-source-two".to_owned();
    let store = DiscoveryStore::open(common.path(), Lane::Hosted).unwrap();
    store.register_hosted_handoff(id, &old).unwrap();
    assert_eq!(
        store.replace_hosted_handoff(id, &"wrong-predecessor".to_owned(), &next),
        Err(StoreError::Invalid)
    );
    store.replace_hosted_handoff(id, &old, &next).unwrap();
    assert_eq!(store.high_water(), Ok(1));
    assert_eq!(
        store.read_hosted_handoff::<String>(id),
        Ok(Some(next.clone()))
    );
    assert_eq!(
        store.replace_hosted_handoff(id, &old, &next),
        Err(StoreError::Invalid)
    );
    store.register_hosted_handoff(id, &next).unwrap();
    assert_eq!(store.high_water(), Ok(1));
}
