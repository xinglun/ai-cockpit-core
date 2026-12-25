use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
};

use cockpit_release::manifest::sha256_file;

const CHECKSUMS: &str = "SHA256SUMS";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ChecksumMode {
    Verify,
    Write,
    WriteExcludingNestedSums,
}

impl ChecksumMode {
    fn writes(self) -> bool {
        matches!(self, Self::Write | Self::WriteExcludingNestedSums)
    }

    fn excludes_nested_sums(self) -> bool {
        matches!(self, Self::WriteExcludingNestedSums)
    }
}

pub(crate) fn run(root: &Path, mode: ChecksumMode) -> Result<(), Box<dyn std::error::Error>> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err("staged acceptance root must be a regular directory".into());
    }
    let mut files = BTreeMap::new();
    collect(root, "", &mut files, mode.excludes_nested_sums())?;
    if files.is_empty() {
        return Err("staged acceptance checksum inventory is empty".into());
    }
    let sums = root.join(CHECKSUMS);
    if mode.writes() {
        let mut output = tempfile::NamedTempFile::new_in(root)?;
        for (path, digest) in files {
            writeln!(output, "{digest}  {path}")?;
        }
        output.as_file().sync_all()?;
        output.persist(sums)?;
        return Ok(());
    }
    if !fs::symlink_metadata(&sums)?.is_file() {
        return Err("staged acceptance SHA256SUMS must be a regular file".into());
    }
    let input = fs::read_to_string(sums)?;
    for line in input.lines() {
        let (digest, path) = line.split_once("  ").ok_or("invalid checksum line")?;
        if files.remove(path).as_deref() != Some(digest) {
            return Err(format!("unexpected, duplicate, or invalid checksum for {path}").into());
        }
    }
    if !files.is_empty() {
        return Err("staged acceptance checksum inventory is incomplete".into());
    }
    Ok(())
}

fn collect(
    directory: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, String>,
    exclude_nested_sha256sums: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 acceptance path"))?;
        if name.contains(['\n', '\r', '\\']) {
            return Err("unsupported character in staged acceptance path".into());
        }
        let file_type = entry.file_type()?;
        if prefix.is_empty() && name == CHECKSUMS {
            if !file_type.is_file() {
                return Err("staged acceptance SHA256SUMS must be a regular file".into());
            }
            continue;
        }
        let path = format!("{prefix}{name}");
        if file_type.is_dir() {
            collect(
                &entry.path(),
                &format!("{path}/"),
                files,
                exclude_nested_sha256sums,
            )?;
        } else if file_type.is_file() {
            if exclude_nested_sha256sums && name == CHECKSUMS {
                continue;
            }
            files.insert(path, sha256_file(&entry.path())?);
        } else {
            return Err(format!("unsafe staged acceptance file: {path}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_require_an_exact_tree_and_reject_duplicates_and_extra_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::create_dir(path.join("proof")).unwrap();
        fs::write(path.join("proof/result.json"), b"result").unwrap();
        run(path, ChecksumMode::Write).unwrap();
        run(path, ChecksumMode::Verify).unwrap();
        let sums = path.join(CHECKSUMS);
        let original = fs::read_to_string(&sums).unwrap();
        fs::write(&sums, original.repeat(2)).unwrap();
        assert!(run(path, ChecksumMode::Verify).is_err());
        fs::write(sums, original).unwrap();
        fs::write(path.join("proof/extra"), b"extra").unwrap();
        assert!(run(path, ChecksumMode::Verify).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn checksum_reader_and_writer_reject_symbolic_links() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::write(path.join("proof"), b"result").unwrap();
        run(path, ChecksumMode::Write).unwrap();
        std::os::unix::fs::symlink(path.join("proof"), path.join("link")).unwrap();
        assert!(run(path, ChecksumMode::Verify).is_err());
        assert!(run(path, ChecksumMode::Write).is_err());
    }
}
