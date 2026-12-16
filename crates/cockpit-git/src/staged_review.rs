use super::{
    GitError, GitRepository, digest, valid_commit_oid, validate_literal_repo_path,
    with_read_only_observation,
};

const INDEX_LIMIT: usize = 2 * 1024 * 1024;
const DELTA_LIMIT: usize = 32 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub struct StagedRegularFileReview {
    pub head_oid: String,
    pub index_digest: String,
    pub blob_oid: String,
    pub bytes: Vec<u8>,
}

impl GitRepository {
    pub fn read_exact_staged_regular_file(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<Option<StagedRegularFileReview>, GitError> {
        with_read_only_observation(|| {
            validate_literal_repo_path(path)?;
            let changes = || {
                self.output_bounded(
                    [
                        "--literal-pathspecs",
                        "diff",
                        "--cached",
                        "--no-ext-diff",
                        "--no-renames",
                        "--name-only",
                        "-z",
                        "--",
                    ],
                    DELTA_LIMIT,
                )
            };
            let initial = changes()?;
            if !initial.success {
                return Err(staged_error());
            }
            let names = initial
                .stdout
                .split(|byte| *byte == 0)
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>();
            if !names.contains(&path.as_bytes()) {
                return Ok(None);
            }
            if names.as_slice() != [path.as_bytes()] {
                return Err(staged_error());
            }
            let head = self.exact_staged_review_head()?;
            let index = || self.output_bounded(["ls-files", "--stage", "-z"], INDEX_LIMIT);
            let before = index()?;
            if !before.success {
                return Err(staged_error());
            }
            let (mode, oid, stage) =
                unique_index_entry(&before.stdout, path).ok_or_else(staged_error)?;
            if mode != "100644" || stage != "0" || !valid_commit_oid(oid) {
                return Err(staged_error());
            }
            let blob = self.blob_bounded(oid, max_bytes.saturating_add(1))?;
            if !blob.success || blob.stdout.len() > max_bytes {
                return Err(staged_error());
            }
            let after = index()?;
            let final_changes = changes()?;
            if !after.success
                || after.stdout != before.stdout
                || !final_changes.success
                || final_changes.stdout != initial.stdout
                || self.exact_staged_review_head()? != head
            {
                return Err(staged_error());
            }
            Ok(Some(StagedRegularFileReview {
                head_oid: head,
                index_digest: digest(&before.stdout),
                blob_oid: oid.to_owned(),
                bytes: blob.stdout,
            }))
        })
    }

    fn exact_staged_review_head(&self) -> Result<String, GitError> {
        let output = self.output_bounded(["rev-parse", "--verify", "HEAD"], 1024)?;
        let oid = std::str::from_utf8(&output.stdout)
            .map_err(|_| staged_error())?
            .trim();
        if !output.success || !valid_commit_oid(oid) {
            return Err(staged_error());
        }
        Ok(oid.to_owned())
    }
}

fn unique_index_entry<'a>(index: &'a [u8], path: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let index = std::str::from_utf8(index).ok()?;
    let mut matches = index.split('\0').filter_map(|entry| {
        let (metadata, name) = entry.split_once('\t')?;
        (name == path).then_some(metadata)
    });
    let mut fields = matches.next()?.split_ascii_whitespace();
    let output = (fields.next()?, fields.next()?, fields.next()?);
    if fields.next().is_some() || matches.next().is_some() {
        return None;
    }
    Some(output)
}

fn staged_error() -> GitError {
    GitError::Command("staged rule review requires one exact regular file in the index".into())
}
