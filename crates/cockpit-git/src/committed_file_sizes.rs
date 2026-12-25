use super::*;

#[derive(Debug)]
pub struct CommittedFileSizeInventory {
    pub regular_sizes: BTreeMap<Vec<u8>, u64>,
    pub non_regular_paths: BTreeSet<Vec<u8>>,
}

impl GitRepository {
    pub fn committed_regular_paths_bounded(
        &self,
        revision: &str,
        paths: &[&str],
        max_output_bytes: usize,
    ) -> Result<bool, GitError> {
        if !valid_commit_oid(revision) {
            return Err(GitError::InvalidRevision(revision.into()));
        }
        for path in paths {
            validate_literal_repo_path(path)?;
        }
        if paths.is_empty() {
            return Ok(true);
        }
        let output = with_read_only_observation(|| {
            let mut command = observation_command();
            command
                .args(["-C"])
                .arg(&self.root)
                .args([
                    "--no-replace-objects",
                    "--literal-pathspecs",
                    "ls-tree",
                    "-z",
                    revision,
                    "--",
                ])
                .args(paths)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            bounded_process_output(command, max_output_bytes)
        })?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        let mut found = BTreeSet::new();
        if let Some(records) = output.stdout.strip_suffix(&[0]) {
            for record in records.split(|byte| *byte == 0) {
                let tab = record
                    .iter()
                    .position(|byte| *byte == b'\t')
                    .ok_or_else(|| GitError::Command("malformed committed path metadata".into()))?;
                let (metadata, path) = (&record[..tab], &record[tab + 1..]);
                if (metadata.starts_with(b"100644 blob ") || metadata.starts_with(b"100755 blob "))
                    && paths.iter().any(|wanted| wanted.as_bytes() == path)
                {
                    found.insert(path);
                }
            }
        } else if !output.stdout.is_empty() {
            return Err(GitError::Command(
                "incomplete committed path metadata".into(),
            ));
        }
        Ok(paths.iter().all(|path| found.contains(path.as_bytes())))
    }

    pub fn committed_file_sizes(
        &self,
        revision: &str,
        max_output_bytes: usize,
    ) -> Result<BTreeMap<Vec<u8>, u64>, GitError> {
        Ok(self
            .committed_file_size_inventory(revision, max_output_bytes)?
            .regular_sizes)
    }

    pub fn committed_file_size_inventory(
        &self,
        revision: &str,
        max_output_bytes: usize,
    ) -> Result<CommittedFileSizeInventory, GitError> {
        if !valid_commit_oid(revision) {
            return Err(GitError::InvalidRevision(revision.into()));
        }
        let output = self.output_bounded(
            ["--no-replace-objects", "ls-tree", "-rlz", revision],
            max_output_bytes,
        )?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        parse_blob_inventory(&output.stdout)
    }
}

fn parse_blob_inventory(bytes: &[u8]) -> Result<CommittedFileSizeInventory, GitError> {
    let malformed = || GitError::Command("invalid Git file-size inventory".into());
    if !bytes.is_empty() && bytes.last() != Some(&0) {
        return Err(malformed());
    }
    let mut sizes = BTreeMap::new();
    let mut non_regular_paths = BTreeSet::new();
    let body = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    for record in body.split(|byte| *byte == 0).filter(|_| !bytes.is_empty()) {
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(malformed)?;
        let (metadata, path) = (&record[..tab], &record[tab + 1..]);
        let mut fields = metadata
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|field| !field.is_empty());
        match (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) {
            (Some(b"100644" | b"100755"), Some(b"blob"), Some(id), Some(size), None)
                if !path.is_empty() =>
            {
                let id = std::str::from_utf8(id).map_err(|_| malformed())?;
                if !valid_commit_oid(id) {
                    return Err(malformed());
                }
                let size = std::str::from_utf8(size)
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(malformed)?;
                if sizes.insert(path.to_vec(), size).is_some() {
                    return Err(malformed());
                }
            }
            (Some(b"120000"), Some(b"blob"), Some(_), Some(_), None)
            | (Some(b"160000"), Some(b"commit"), Some(_), Some(b"-"), None)
                if !path.is_empty() =>
            {
                if !non_regular_paths.insert(path.to_vec()) {
                    return Err(malformed());
                }
            }
            _ => return Err(malformed()),
        }
    }
    if sizes.keys().any(|path| non_regular_paths.contains(path)) {
        return Err(malformed());
    }
    Ok(CommittedFileSizeInventory {
        regular_sizes: sizes,
        non_regular_paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_uses_the_exact_commit_not_the_worktree() {
        let repo = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(repo.path())
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{:?}", output);
            output.stdout
        };
        run(&["init", "-q"]);
        let file = repo.path().join("file with spaces.md");
        std::fs::write(&file, b"12345").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "fixture"]);
        let commit = String::from_utf8(run(&["rev-parse", "HEAD"])).unwrap();
        std::fs::write(&file, [0; 2048]).unwrap();
        let repository = GitRepository::discover(repo.path()).unwrap();
        assert_eq!(
            repository
                .committed_file_sizes(commit.trim(), 4096)
                .unwrap(),
            BTreeMap::from([(b"file with spaces.md".to_vec(), 5)])
        );
        assert!(repository.committed_file_sizes(commit.trim(), 8).is_err());
        assert!(repository.committed_file_sizes("HEAD", 4096).is_err());
    }

    #[test]
    fn inventory_keeps_non_regular_paths_visible_without_reading_their_targets() {
        let record = b"120000 blob 0000000000000000000000000000000000000001       8\tlinked.rs\0";
        let result = parse_blob_inventory(record).unwrap();
        assert!(result.regular_sizes.is_empty());
        assert!(result.non_regular_paths.contains(b"linked.rs".as_slice()));
    }

    #[test]
    fn inventory_preserves_literal_paths_and_rejects_truncation() {
        let record =
            b"100644 blob 0000000000000000000000000000000000000001      15\tdocs/space\nline.md\0";
        let sizes = parse_blob_inventory(record).unwrap();
        assert_eq!(
            sizes.regular_sizes.get(b"docs/space\nline.md".as_slice()),
            Some(&15)
        );
        assert!(parse_blob_inventory(&record[..record.len() - 1]).is_err());
        assert!(parse_blob_inventory(&[record.as_slice(), record.as_slice()].concat()).is_err());
    }
}
