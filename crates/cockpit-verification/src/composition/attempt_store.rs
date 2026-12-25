use super::*;

pub(super) fn persist_attempt(
    state_dir: &Path,
    attempt: &CompositionAttempt,
) -> Result<(), CompositionError> {
    fs::create_dir_all(state_dir).map_err(|source| CompositionError::Io {
        path: state_dir.to_path_buf(),
        source,
    })?;
    let path = attempt_record_path(state_dir, &attempt.attempt_id);
    let temporary = state_dir.join(format!(
        ".{}.{}.tmp",
        portable_attempt_stem(&attempt.attempt_id),
        now_unix_nanos()
    ));
    let bytes = serde_json::to_vec_pretty(attempt)
        .map_err(|error| CompositionError::Serialization(error.to_string()))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|source| CompositionError::Io {
            path: temporary.clone(),
            source,
        })?;
    file.write_all(&bytes)
        .map_err(|source| CompositionError::Io {
            path: temporary.clone(),
            source,
        })?;
    file.sync_all().map_err(|source| CompositionError::Io {
        path: temporary.clone(),
        source,
    })?;
    drop(file);
    fs::rename(&temporary, &path).map_err(|source| CompositionError::Io {
        path: path.clone(),
        source,
    })?;
    #[cfg(unix)]
    File::open(state_dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| CompositionError::Io {
            path: state_dir.to_path_buf(),
            source,
        })?;
    if let Some(failure) = attempt
        .failure
        .as_deref()
        .filter(|failure| *failure != "in_progress")
    {
        let thread = std::thread::current();
        let last_record = attempt.execution_records.last();
        reconciliation_trace(&format!(
            "stage=persisted_attempt thread={:?} attempt={} outcome={:?} cleanup={:?} last_exit={:?} last_signal={:?} failure={}",
            thread.name(),
            attempt.attempt_id,
            attempt.execution_outcome,
            attempt.cleanup_disposition,
            last_record.and_then(|record| record.exit_code),
            last_record.and_then(|record| record.termination_signal),
            bounded(failure),
        ));
    }
    Ok(())
}

pub(super) fn attempt_record_path(state_dir: &Path, attempt_id: &str) -> PathBuf {
    let portable = state_dir.join(format!("{}.json", portable_attempt_stem(attempt_id)));
    if portable.exists() {
        return portable;
    }
    #[cfg(unix)]
    {
        let legacy = state_dir.join(format!("{attempt_id}.json"));
        if legacy.exists() {
            return legacy;
        }
    }
    portable
}

#[doc(hidden)]
pub fn composition_attempt_record_name_matches(path: &Path, attempt_id: &str) -> bool {
    attempt_record_filename_matches(path, attempt_id)
}

pub(super) fn attempt_record_filename_matches(path: &Path, attempt_id: &str) -> bool {
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    file_name == format!("{}.json", portable_attempt_stem(attempt_id))
        || (cfg!(unix) && file_name == format!("{attempt_id}.json"))
}

pub(super) fn portable_attempt_stem(attempt_id: &str) -> String {
    let mut stem = String::with_capacity("composition-".len() + attempt_id.len() * 2);
    stem.push_str("composition-");
    for byte in attempt_id.bytes() {
        stem.push_str(&format!("{byte:02x}"));
    }
    stem
}

pub(super) fn new_attempt_id(input: &CompositionInput, timestamp: u128) -> String {
    let identity =
        serde_json::to_vec(&(&input.binding, &input.identity, timestamp)).unwrap_or_default();
    format!("composition-{}", Digest::sha256_bytes(&identity))
}

pub(super) fn now_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

pub(super) fn unique_composition_parent() -> PathBuf {
    composition_parent_path(std::process::id(), now_unix_nanos())
}

pub(super) fn composition_parent_path(owner_pid: u32, timestamp: u128) -> PathBuf {
    let sequence = NEXT_COMPOSITION_PARENT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "ai-cockpit-composition-{owner_pid}-{timestamp}-{sequence}"
    ))
}

pub(super) fn create_private_composition_parent(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(path)
    }
}
