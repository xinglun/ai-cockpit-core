use super::{ObserverError, post_merge_sync_error};
use crate::evidence_store::{
    open_cap_directory_nofollow_strict, open_optional_cap_directory_nofollow,
};
use crate::legacy_closeout_source::PinnedRoot;
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, Metadata, OpenOptions};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

use super::historical_object_projection_rule as rule;

const MAX_ENTRIES: u64 = 250_000;
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const LOCAL_BUDGET: Duration = Duration::from_secs(30);

struct ProjectionBudget {
    entries: u64,
    bytes: u64,
    deadline: Instant,
}

impl ProjectionBudget {
    fn check(&self, source: &Path) -> Result<(), ObserverError> {
        if rule::historical_projection_within_budget!(
            self.entries,
            self.bytes,
            MAX_ENTRIES,
            MAX_BYTES,
            Instant::now() < self.deadline
        ) {
            Ok(())
        } else {
            Err(post_merge_sync_error(
                source,
                "historical object projection budget exceeded",
            ))
        }
    }

    fn entry(&mut self, source: &Path) -> Result<(), ObserverError> {
        self.entries = rule::historical_projection_advance_counter!(self.entries, 1u64);
        self.check(source)
    }
}

fn read_error(path: &Path) -> impl Fn(io::Error) -> ObserverError + '_ {
    |source| ObserverError::Read {
        path: path.into(),
        source,
    }
}

fn special(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_std::fs::MetadataExt;
        metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn checked_directory(dir: &Dir, name: &str, path: &Path) -> Result<Dir, ObserverError> {
    let child = open_cap_directory_nofollow_strict(dir, name, path)?;
    if special(&child.dir_metadata().map_err(read_error(path))?) {
        return Err(post_merge_sync_error(
            path,
            "historical object directory is a reparse point",
        ));
    }
    Ok(child)
}

fn is_hex(name: &str, length: usize) -> bool {
    name.len() == length
        && name
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn is_pack_object(name: &str, oid_len: usize) -> bool {
    name.strip_prefix("pack-")
        .and_then(|name| name.split_once('.'))
        .is_some_and(|(id, suffix)| is_hex(id, oid_len) && matches!(suffix, "pack" | "idx"))
}

fn reject_alternates(dir: &Dir, objects: &Path) -> Result<(), ObserverError> {
    let path = objects.join("info");
    let info = open_optional_cap_directory_nofollow(dir, "info", &path)?;
    let Some(info) = info else { return Ok(()) };
    if special(&info.dir_metadata().map_err(read_error(&path))?) {
        return Err(post_merge_sync_error(
            objects,
            "historical object metadata is a reparse point",
        ));
    }
    for name in ["alternates", "http-alternates"] {
        match info.symlink_metadata(name) {
            Ok(_) => {
                return Err(post_merge_sync_error(
                    objects,
                    "unbound historical object alternate is unsupported",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(read_error(&path)(error)),
        }
    }
    Ok(())
}

fn copy_object(
    source_dir: &Dir,
    source_path: &Path,
    name: &str,
    destination: &Path,
    budget: &mut ProjectionBudget,
) -> Result<(), ObserverError> {
    let path = source_path.join(name);
    let metadata = source_dir
        .symlink_metadata(name)
        .map_err(read_error(&path))?;
    if !metadata.is_file() || special(&metadata) {
        return Err(post_merge_sync_error(
            &path,
            "historical object is not a regular file",
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    let mut input = source_dir
        .open_with(name, &options)
        .map_err(read_error(&path))?;
    let opened = input.metadata().map_err(read_error(&path))?;
    if !opened.is_file()
        || special(&opened)
        || metadata.len() != opened.len()
        || metadata.modified().map_err(read_error(&path))?
            != opened.modified().map_err(read_error(&path))?
    {
        return Err(post_merge_sync_error(
            &path,
            "historical object changed before staging",
        ));
    }
    budget.bytes = rule::historical_projection_advance_counter!(budget.bytes, opened.len());
    budget.check(&path)?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(read_error(destination))?;
    let mut copied = 0u64;
    let mut buffer = [0; 64 * 1024];
    loop {
        budget.check(&path)?;
        let count = input.read(&mut buffer).map_err(read_error(&path))?;
        if count == 0 {
            break;
        }
        let observed_count = u64::try_from(count).map_err(|_| {
            post_merge_sync_error(&path, "historical object read count is out of range")
        })?;
        copied = rule::historical_projection_copy_step!(copied, observed_count, opened.len())
            .ok_or_else(|| post_merge_sync_error(&path, "historical object grew while staging"))?;
        output
            .write_all(&buffer[..count])
            .map_err(read_error(destination))?;
    }
    let current = input.metadata().map_err(read_error(&path))?;
    if !rule::historical_projection_copy_completed!(
        copied,
        opened.len(),
        current.len(),
        opened.modified().map_err(read_error(&path))?,
        current.modified().map_err(read_error(&path))?
    ) {
        return Err(post_merge_sync_error(
            &path,
            "historical object changed while staging",
        ));
    }
    Ok(())
}

pub(super) fn project(source: &Path, bare: &Path, oid_len: usize) -> Result<(), ObserverError> {
    let deadline = Instant::now() + LOCAL_BUDGET;
    let deadline =
        cockpit_git::inherited_observation_deadline().map_or(deadline, |outer| outer.min(deadline));
    let mut budget = ProjectionBudget {
        entries: 0,
        bytes: 0,
        deadline,
    };
    let git_path = source.join(".git");
    let objects_path = git_path.join("objects");
    let pinned = PinnedRoot::open(source)?;
    let root = pinned.directory()?;
    let git = checked_directory(&root, ".git", &git_path)?;
    let objects = checked_directory(&git, "objects", &objects_path)?;
    let identity = crate::legacy_closeout_source::directory_identity(&objects_path, &objects)?;
    reject_alternates(&objects, &objects_path)?;
    let destination = bare.join("objects");
    for entry in objects.entries().map_err(read_error(&objects_path))? {
        budget.entry(&objects_path)?;
        let entry = entry.map_err(read_error(&objects_path))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let pack = name == "pack";
        if !pack && !is_hex(name, 2) {
            continue;
        }
        let path = objects_path.join(name);
        let directory = checked_directory(&objects, name, &path)?;
        let target = destination.join(name);
        if !pack {
            fs::create_dir(&target).map_err(read_error(&target))?;
        }
        for file in directory.entries().map_err(read_error(&path))? {
            budget.entry(&path)?;
            let file = file.map_err(read_error(&path))?;
            let object_name = file.file_name();
            let Some(object_name) = object_name.to_str() else {
                continue;
            };
            if if pack {
                is_pack_object(object_name, oid_len)
            } else {
                is_hex(object_name, oid_len - 2)
            } {
                copy_object(
                    &directory,
                    &path,
                    object_name,
                    &target.join(object_name),
                    &mut budget,
                )?;
            }
        }
    }
    reject_alternates(&objects, &objects_path)?;
    let current_git = checked_directory(&root, ".git", &git_path)?;
    let current_objects = checked_directory(&current_git, "objects", &objects_path)?;
    if crate::legacy_closeout_source::directory_identity(&objects_path, &current_objects)?
        != identity
    {
        return Err(post_merge_sync_error(
            source,
            "historical object store identity changed while staging",
        ));
    }
    pinned.require_current()?;
    budget.check(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_projection_copy_step_rejects_growth_and_wraparound() {
        assert_eq!(
            rule::historical_projection_copy_step!(2u64, 3u64, 5u64),
            Some(5)
        );
        assert_eq!(
            rule::historical_projection_copy_step!(2u64, 4u64, 5u64),
            None
        );
        assert_eq!(
            rule::historical_projection_copy_step!(u64::MAX, 1u64, u64::MAX),
            None
        );
        for (copied, expected, observed, before, after, complete) in [
            (5, 5, 5, 10, 10, true),
            (4, 5, 4, 10, 10, false),
            (5, 5, 6, 10, 10, false),
            (5, 5, 5, 10, 11, false),
        ] {
            assert_eq!(
                rule::historical_projection_copy_completed!(
                    copied, expected, observed, before, after
                ),
                complete
            );
        }
    }

    #[test]
    fn historical_projection_budget_checks_exact_limits_and_saturates_overflow() {
        let source = Path::new("synthetic-historical-projection-budget");
        let mut budget = ProjectionBudget {
            entries: MAX_ENTRIES - 2,
            bytes: MAX_BYTES - 2,
            deadline: Instant::now() + Duration::from_secs(60),
        };
        assert!(budget.entry(source).is_ok());
        assert!(budget.entry(source).is_ok());
        assert_eq!(budget.entries, MAX_ENTRIES);
        assert!(budget.entry(source).is_err());
        budget.entries = 0;
        for (added, accepted) in [(1, true), (1, true), (1, false)] {
            budget.bytes = rule::historical_projection_advance_counter!(budget.bytes, added);
            assert_eq!(budget.check(source).is_ok(), accepted);
        }
        budget.bytes = rule::historical_projection_advance_counter!(u64::MAX, 1);
        assert_eq!(budget.bytes, u64::MAX);
        assert!(budget.check(source).is_err());
        budget.bytes = 0;
        budget.entries = u64::MAX;
        assert!(budget.entry(source).is_err());
        assert_eq!(budget.entries, u64::MAX);
    }
}
