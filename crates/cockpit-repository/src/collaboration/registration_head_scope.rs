use super::*;
#[path = "registration_head_scope_rule.rs"]
mod registration_head_scope_rule;
use registration_head_scope_rule::head_drift_blocks_current_action;

pub(super) fn registration_scope_allows_action(unknown: bool, blocked: bool) -> bool {
    registration_head_scope_rule::registration_scope_allows_action!(unknown, blocked)
}

pub(super) const HEAD_DRIFT_BLOCKER: &str = "registration_head_refresh_required:";

pub(super) fn registration_head_drift_blockers(
    current: &[WorktreeRegistration],
    stale: &BTreeMap<String, WorktreeRegistration>,
    reservations: &[ResourceReservation],
    work_item_id: &str,
) -> Vec<String> {
    if stale.is_empty() {
        return Vec::new();
    }
    let registrations = current
        .iter()
        .map(|registration| (registration.work_item_id.as_str(), registration))
        .chain(
            stale
                .iter()
                .map(|(id, registration)| (id.as_str(), registration)),
        )
        .collect::<BTreeMap<_, _>>();
    let mut closure = BTreeSet::new();
    let mut pending = vec![work_item_id];
    while let Some(id) = pending.pop() {
        if closure.insert(id)
            && let Some(registration) = registrations.get(id)
        {
            pending.extend(
                registration
                    .declaration
                    .consumed_outcomes
                    .iter()
                    .map(|edge| edge.provider_work_item_id.as_str()),
            );
        }
    }
    let mut relevant_resources = BTreeSet::new();
    for id in &closure {
        if let Some(registration) = registrations.get(id) {
            relevant_resources.extend(
                registration
                    .declaration
                    .resource_claims
                    .iter()
                    .map(|claim| claim.resource_id.as_str()),
            );
        }
    }
    for reservation in reservations
        .iter()
        .filter(|row| closure.contains(row.work_item_id.as_str()))
    {
        relevant_resources.extend(
            reservation
                .resources
                .iter()
                .map(|claim| claim.resource_id.as_str()),
        );
    }
    stale
        .iter()
        .filter(|(id, registration)| {
            let shares_declared = registration
                .declaration
                .resource_claims
                .iter()
                .any(|claim| relevant_resources.contains(claim.resource_id.as_str()));
            let shares_reserved = reservations
                .iter()
                .filter(|row| row.work_item_id == **id)
                .any(|row| {
                    row.resources
                        .iter()
                        .any(|claim| relevant_resources.contains(claim.resource_id.as_str()))
                });
            head_drift_blocks_current_action!(
                closure.contains(id.as_str()),
                shares_declared,
                shares_reserved
            )
        })
        .map(|(id, _)| format!("{HEAD_DRIFT_BLOCKER}{id}"))
        .collect()
}
