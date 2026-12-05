use crate::pending_parity_registry::Entry;
use crate::pending_parity_registry_history::StaleRegistration;
use crate::pending_parity_registry_lifecycle::ReleaseCycle;
use anyhow::{Context, Result};
use cockpit_protocol::ResourceFinalizationPullRequestIdentity;
use cockpit_repository::{ArchivedDecisionProjection, pending_parity::Bindings};
use std::path::Path;

pub(super) fn validate(
    repo: &Path,
    entry: &Entry,
    cycle: &ReleaseCycle,
) -> Result<ResourceFinalizationPullRequestIdentity> {
    let id = &entry.work_item_id;
    let bindings = Bindings::read(repo, entry, || {
        cycle
            .require_current(repo, id)
            .map_err(|error| format!("{error:#}"))
    })?;
    bindings
        .validate_records(entry)
        .map_err(anyhow::Error::msg)?;
    match cockpit_repository::archived_decision_projection(repo, id, bindings.repository_id())
        .context("resolve archived close and recovery evidence")?
    {
        ArchivedDecisionProjection::Open => {}
        ArchivedDecisionProjection::Closed => {
            return Err(StaleRegistration("archived work item is closed").into());
        }
        ArchivedDecisionProjection::Recovered => {
            return Err(
                StaleRegistration("archived work item is recovered through its successor").into(),
            );
        }
        ArchivedDecisionProjection::UnresolvedRecovery => {
            anyhow::bail!("archived work item has an unresolved recovery decision");
        }
        ArchivedDecisionProjection::InvalidClose => {
            anyhow::bail!("archived work item has an invalid close decision");
        }
    }
    bindings
        .validate_review(entry)
        .map_err(anyhow::Error::msg)?;
    bindings
        .validate_local_finalization(entry)
        .map_err(anyhow::Error::msg)?;
    Ok(bindings.pull_request().clone())
}
