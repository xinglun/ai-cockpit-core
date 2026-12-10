use cap_std::fs::Dir;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
};

use super::{
    ObserverError, evidence_store::open_optional_cap_directory_nofollow,
    legacy_closeout_source::read_regular_cap_bounded, lifecycle_lock_guard::read_committed,
    reject_duplicate_json_keys, validate_work_item_id,
};

const RECORD_BYTE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum RecordState {
    Active,
    Archived,
}

impl RecordState {
    const ALL: [Self; 2] = [Self::Active, Self::Archived];

    fn directory(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archive",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RawWorkItemListing {
    work_item_id: String,
    state: RecordState,
}

#[derive(Serialize)]
pub struct RawWorkItemRecords {
    state: RecordState,
    #[serde(flatten)]
    records: BTreeMap<&'static str, Value>,
}

fn read_error(path: &Path, source: io::Error) -> ObserverError {
    ObserverError::Read {
        path: path.into(),
        source,
    }
}

fn record_error(path: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn work_item_directories(root: &Path) -> Result<Option<(Dir, PathBuf)>, ObserverError> {
    let root = std::fs::canonicalize(root).map_err(|source| read_error(root, source))?;
    let dir = Dir::open_ambient_dir(&root, cap_std::ambient_authority())
        .map_err(|source| read_error(&root, source))?;
    let ai_path = root.join(".ai");
    let Some(ai) = open_optional_cap_directory_nofollow(&dir, ".ai", &ai_path)? else {
        return Ok(None);
    };
    let item_path = ai_path.join("work-items");
    Ok(
        open_optional_cap_directory_nofollow(&ai, "work-items", &item_path)?
            .map(|directory| (directory, item_path)),
    )
}

fn raw_contract_state(root: &Path, id: &str) -> Result<Option<RecordState>, ObserverError> {
    read_committed(root, id, |root| {
        let Some((items, item_path)) = work_item_directories(root)? else {
            return Ok(None);
        };
        let name = format!("{id}.contract.json");
        let mut found = None;
        for state in RecordState::ALL {
            let path = item_path.join(state.directory());
            let Some(directory) =
                open_optional_cap_directory_nofollow(&items, state.directory(), &path)?
            else {
                continue;
            };
            let record_path = path.join(&name);
            match directory.symlink_metadata(&name) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(source) => return Err(read_error(&record_path, source)),
                Ok(metadata) if !metadata.is_file() => {
                    return Err(record_error(
                        &record_path,
                        "work item contract is not a regular file",
                    ));
                }
                Ok(_) => {}
            }
            if found.replace(state).is_some() {
                return Err(record_error(
                    &record_path,
                    "work item has both active and archived contracts",
                ));
            }
        }
        Ok(found)
    })
}

pub fn list_raw_work_items(root: &Path) -> Result<Vec<RawWorkItemListing>, ObserverError> {
    let Some((items, item_path)) = work_item_directories(root)? else {
        return Ok(Vec::new());
    };
    let mut indexed = BTreeSet::new();
    for state in RecordState::ALL {
        let path = item_path.join(state.directory());
        let Some(directory) =
            open_optional_cap_directory_nofollow(&items, state.directory(), &path)?
        else {
            continue;
        };
        for (index, entry) in directory
            .entries()
            .map_err(|source| read_error(&path, source))?
            .enumerate()
        {
            if index >= 4096 {
                return Err(record_error(
                    &path,
                    "work item directory exceeds the bounded listing limit",
                ));
            }
            let entry = entry.map_err(|source| read_error(&path, source))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(id) = name.strip_suffix(".contract.json") else {
                continue;
            };
            validate_work_item_id(id)?;
            indexed.insert(id.to_owned());
        }
    }
    let mut ordered = Vec::with_capacity(indexed.len());
    for work_item_id in indexed {
        if let Some(state) = raw_contract_state(root, &work_item_id)? {
            ordered.push(RawWorkItemListing {
                work_item_id,
                state,
            });
        }
    }
    Ok(ordered)
}

fn read_bucket(
    parent: &Dir,
    path: &Path,
    state: RecordState,
    id: &str,
) -> Result<Option<RawWorkItemRecords>, ObserverError> {
    let Some(directory) = open_optional_cap_directory_nofollow(parent, state.directory(), path)?
    else {
        return Ok(None);
    };
    let mut records = BTreeMap::new();
    for record in ["contract", "summary", "outcome", "archive"] {
        let filename = format!("{id}.{record}.json");
        let path = path.join(&filename);
        let raw = match read_regular_cap_bounded(&directory, &filename, &path, RECORD_BYTE_LIMIT) {
            Ok(bytes) => bytes,
            Err(ObserverError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                continue;
            }
            Err(error) => return Err(error),
        };
        reject_duplicate_json_keys(&raw).map_err(|message| record_error(&path, message))?;
        let value =
            serde_json::from_slice(&raw).map_err(|error| record_error(&path, error.to_string()))?;
        records.insert(record, value);
    }
    Ok((!records.is_empty()).then_some(RawWorkItemRecords { state, records }))
}

pub fn get_raw_work_item(root: &Path, id: &str) -> Result<RawWorkItemRecords, ObserverError> {
    read_committed(root, id, |root| {
        let Some((items, path)) = work_item_directories(root)? else {
            return Err(record_error(root, "work item not found"));
        };
        let active = read_bucket(&items, &path.join("active"), RecordState::Active, id)?;
        let archived = read_bucket(&items, &path.join("archive"), RecordState::Archived, id)?;
        match (active, archived) {
            (Some(record), None) | (None, Some(record)) => Ok(record),
            (Some(_), Some(_)) => Err(record_error(
                &path,
                "work item has both active and archived raw records",
            )),
            (None, None) => Err(record_error(&path, "work item not found")),
        }
    })
}
