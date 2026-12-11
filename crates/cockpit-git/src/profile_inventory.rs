use super::*;

#[derive(Debug)]
pub struct ProfileInventory {
    pub tracked_paths: BTreeMap<String, TrackedProfileEntry>,
    pub changed_paths: BTreeSet<String>,
    pub index_digest: String,
}

#[derive(Debug)]
pub struct TrackedProfileEntry {
    pub size: u32,
    pub modified: (u64, u32),
    pub changed: (u64, u32),
    pub skip_worktree: bool,
}

const PROFILE_GIT_OUTPUT_LIMIT: usize = 32 * 1024 * 1024;

impl GitRepository {
    pub fn profile_inventory(&self) -> Result<ProfileInventory, GitError> {
        with_read_only_observation(|| {
            let index = self.profile_output(["ls-files", "--stage", "--debug", "-z"])?;
            let (tracked_paths, index_digest) = parse_profile_index(&index)?;
            let staged = self.profile_output([
                "diff",
                "--cached",
                "--raw",
                "--no-abbrev",
                "--no-renames",
                "--ignore-submodules=all",
                "-z",
            ])?;
            let mut changed_paths = BTreeSet::new();
            let mut staged_records = profile_records(&staged)?;
            while let Some(header) = staged_records.next() {
                let path = staged_records.next().ok_or_else(invalid_index)?;
                let mut fields = header
                    .strip_prefix(':')
                    .ok_or_else(invalid_index)?
                    .split(' ');
                let (Some(old_mode), Some(new_mode), Some(old_oid), Some(new_oid), Some(_), None) = (
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                ) else {
                    return Err(invalid_index());
                };
                if !valid_commit_oid(old_oid) || !valid_commit_oid(new_oid) {
                    return Err(invalid_index());
                }
                if profile_path_included(path)
                    && [old_mode, new_mode]
                        .iter()
                        .any(|mode| matches!(*mode, "100644" | "100755"))
                {
                    changed_paths.insert(path.to_owned());
                }
            }
            Ok(ProfileInventory {
                tracked_paths,
                changed_paths,
                index_digest,
            })
        })
    }

    fn profile_output<const N: usize>(&self, args: [&str; N]) -> Result<Vec<u8>, GitError> {
        let output = self.output_bounded(args, PROFILE_GIT_OUTPUT_LIMIT)?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        Ok(output.stdout)
    }
}

fn parse_profile_index(
    bytes: &[u8],
) -> Result<(BTreeMap<String, TrackedProfileEntry>, String), GitError> {
    let mut remaining = std::str::from_utf8(bytes).map_err(|_| GitError::InvalidUtf8)?;
    let mut paths = BTreeMap::new();
    let mut hasher = Sha256::new();
    while !remaining.is_empty() {
        let (record, stats) = remaining.split_once('\0').ok_or_else(invalid_index)?;
        let (metadata, path) = record.split_once('\t').ok_or_else(invalid_index)?;
        let mut fields = metadata.split(' ');
        let (Some(mode), Some(oid), Some(stage), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(invalid_index());
        };
        if !valid_commit_oid(oid) || !matches!(stage, "0" | "1" | "2" | "3") {
            return Err(invalid_index());
        }
        let mut rows = stats.splitn(6, '\n');
        let changed = parse_index_time(rows.next(), "  ctime: ")?;
        let modified = parse_index_time(rows.next(), "  mtime: ")?;
        rows.next()
            .filter(|row| row.starts_with("  dev: "))
            .ok_or_else(invalid_index)?;
        rows.next()
            .filter(|row| row.starts_with("  uid: "))
            .ok_or_else(invalid_index)?;
        let (size, flags) = rows
            .next()
            .and_then(|row| row.strip_prefix("  size: "))
            .and_then(|row| row.split_once("\tflags: "))
            .ok_or_else(invalid_index)?;
        remaining = rows.next().ok_or_else(invalid_index)?;
        let size = size.parse().map_err(|_| invalid_index())?;
        let flags = u32::from_str_radix(flags, 16).map_err(|_| invalid_index())?;
        if matches!(mode, "100644" | "100755") && stage == "0" && profile_path_included(path) {
            if paths
                .insert(
                    path.to_owned(),
                    TrackedProfileEntry {
                        size,
                        modified,
                        changed,
                        skip_worktree: flags & (1 << 30) != 0,
                    },
                )
                .is_some()
            {
                return Err(invalid_index());
            }
            hasher.update(record.as_bytes());
            hasher.update([0]);
        }
    }
    Ok((paths, format!("sha256:{}", hex::encode(hasher.finalize()))))
}

fn parse_index_time(row: Option<&str>, label: &str) -> Result<(u64, u32), GitError> {
    let (seconds, nanos) = row
        .and_then(|row| row.strip_prefix(label))
        .and_then(|row| row.split_once(':'))
        .ok_or_else(invalid_index)?;
    let seconds = seconds.parse().map_err(|_| invalid_index())?;
    let nanos = nanos.parse().map_err(|_| invalid_index())?;
    if nanos >= 1_000_000_000 {
        return Err(invalid_index());
    }
    Ok((seconds, nanos))
}

fn profile_path_included(path: &str) -> bool {
    let head = path.split('/').next().unwrap_or_default();
    !head.eq_ignore_ascii_case(".ai")
        && !path
            .split('/')
            .any(|component| component.eq_ignore_ascii_case("target"))
}

fn profile_records(bytes: &[u8]) -> Result<impl Iterator<Item = &str>, GitError> {
    if !bytes.is_empty() && bytes.last() != Some(&0) {
        return Err(invalid_index());
    }
    Ok(std::str::from_utf8(bytes)
        .map_err(|_| GitError::InvalidUtf8)?
        .split_terminator('\0'))
}

fn invalid_index() -> GitError {
    GitError::Command("Git returned incomplete repository profile inventory".into())
}
