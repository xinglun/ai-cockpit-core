use crate::ObserverError;
use cockpit_protocol::WorkItemDeliverable;
use std::path::Path;

pub fn require_managed_work_item_deliverable(
    root: &Path,
    deliverable: Option<&WorkItemDeliverable>,
) -> Result<(), ObserverError> {
    let repository_work = matches!(deliverable, Some(WorkItemDeliverable::RepositoryWork));
    let facts = if let Some(WorkItemDeliverable::ProjectOperation(operation)) = deliverable {
        (|| {
            let snapshot = cockpit_git::with_observation_deadline(
                std::time::Instant::now() + std::time::Duration::from_secs(3),
                || cockpit_git::GitRepository::discover(root)?.snapshot(),
            )
            .ok()?;
            crate::project_governance::intake_capability_facts(root, &snapshot, operation.as_str())
                .ok()
                .flatten()
        })()
    } else {
        None
    };
    let (mapped, excluded, unproven) = facts.unwrap_or_default();
    match cockpit_core::work_item_intake_admission!(
        deliverable.is_some(), repository_work, facts.is_some(), mapped, excluded, unproven
    ) {
        1 => Ok(()),
        disposition => Err(ObserverError::State {
            path: root.into(),
            message: match disposition {
                0 => "intake_unassessed: declare the intended deliverable before starting the Work Item",
                2 => "intake_capability_unsupported: the current repository does not support that deliverable; no alternative was started",
                _ => "intake_capability_unconfirmed: the supported capability for that exact repository and snapshot could not be confirmed; no Work Item was started",
            }.into(),
        }),
    }
}
