use crate::pending_parity_registry::{Entry, REGISTRY};
use anyhow::{Context, Result, ensure};
use cockpit_git::{GitRepository, with_read_only_observation};
use cockpit_protocol::ResourceFinalizationPullRequestIdentity;
use cockpit_repository::pending_parity::local_history::{Append, symbolic_ref};
use cockpit_verification::parity_inputs::{
    cells, pending_parity_rows, validate_pending_parity_row, work_item_id_from_cell,
};
use std::{fmt, fs, path::Path};

#[derive(Debug)]
pub(super) struct StaleRegistration(pub(super) &'static str);

impl fmt::Display for StaleRegistration {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(self.0)
    }
}

impl std::error::Error for StaleRegistration {}

pub(super) fn validate(
    repo: &Path,
    entry: &Entry,
    pr: &ResourceFinalizationPullRequestIdentity,
) -> Result<()> {
    validate_parity(repo, entry)?;
    with_read_only_observation(|| validate_checkout(repo, entry, pr))
}

fn validate_parity(repo: &Path, entry: &Entry) -> Result<()> {
    ensure!(
        entry.created_at.as_str().is_some_and(|time| {
            time.ends_with('Z') && chrono::DateTime::parse_from_rfc3339(time).is_ok()
        }),
        "registration createdAt must be a UTC RFC 3339 timestamp"
    );
    let rows = pending_parity_rows(&entry.parity_rows)?;
    let id = &entry.work_item_id;
    let short = id
        .strip_prefix("WI-")
        .and_then(|id| id.split_once('-'))
        .map(|(number, _)| format!("WI-{number}"))
        .context("expected work item short ID")?;
    for (row, document) in rows {
        validate_pending_parity_row(row, id, &short, document)?;
        let (relative, _) = document;
        let path = repo.join(relative);
        ensure!(
            fs::symlink_metadata(&path)?.is_file() && path.canonicalize()?.starts_with(repo),
            "{relative} must be a regular repository file"
        );
        let present = fs::read_to_string(&path).with_context(|| format!("read {relative}"))?;
        if cells(&present)
            .iter()
            .filter_map(|row| row.first().and_then(|cell| work_item_id_from_cell(cell)))
            .any(|token| token == *id || token == short.to_ascii_uppercase())
        {
            return Err(
                StaleRegistration("work item already appears in the parity documents").into(),
            );
        }
    }
    Ok(())
}

fn validate_checkout(
    repo: &Path,
    entry: &Entry,
    pr: &ResourceFinalizationPullRequestIdentity,
) -> Result<()> {
    let repository = GitRepository::discover(repo)?;
    ensure!(
        repository.matches_worktree_root(repo),
        "expected the Git worktree root"
    );
    let remote_head = format!("refs/remotes/{}/HEAD", pr.base_remote);
    let remote_prefix = format!("refs/remotes/{}/", pr.base_remote);
    let default_ref = symbolic_ref(repo, &remote_head).map_err(anyhow::Error::msg)?;
    let default_branch = match default_ref.as_deref() {
        Some(reference) => reference
            .strip_prefix(&remote_prefix)
            .context("invalid remote HEAD")?,
        None => &pr.base_branch,
    };
    ensure!(
        default_branch == pr.base_branch,
        "review base disagrees with repository default branch"
    );
    let branch = symbolic_ref(repo, "HEAD")
        .map_err(anyhow::Error::msg)?
        .context("detached checkout requires the existing event-aware governance check")?;
    if branch == format!("refs/heads/{default_branch}") {
        return Err(
            StaleRegistration("pending parity registration is on the default branch").into(),
        );
    }
    ensure!(
        branch.starts_with("refs/heads/"),
        "expected a feature branch checkout"
    );

    let base = entry
        .registry_base_revision
        .as_str()
        .context("missing registry base revision")?;
    ensure!(
        repository.is_ancestor_bounded(&pr.head_revision, base, 8192)?,
        "recorded review head is not an ancestor of the registry base"
    );
    let append = Append::observe(repo).map_err(anyhow::Error::msg)?;
    let parent = append
        .parent
        .as_deref()
        .context("registry append must have exactly one parent")?;
    ensure!(
        parent == base,
        "registry append parent differs from registryBaseRevision"
    );
    ensure!(
        append
            .changes_only_registry(repo)
            .map_err(anyhow::Error::msg)?,
        "registry append must change only the pending parity registry"
    );
    let registry = fs::read(repo.join(REGISTRY))?;
    ensure!(
        append
            .matches_registry(repo, &registry)
            .map_err(anyhow::Error::msg)?,
        "pending parity registry differs from the committed append"
    );
    Ok(())
}
