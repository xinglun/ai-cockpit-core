use super::*;
mod rule;
pub(super) use rule::composition_admission_snapshot_is_current;

pub(super) fn observe_scope<'a>(
    binding: &cockpit_protocol::CompositionBinding,
    owner: &str,
    registrations: impl IntoIterator<Item = &'a WorktreeRegistration>,
) -> Option<CompositionRegisteredScope> {
    let registrations = registrations
        .into_iter()
        .map(|entry| (&entry.work_item_id, entry))
        .collect::<BTreeMap<_, _>>();
    let mut participant_generations = BTreeMap::new();
    for id in &binding.participant_work_items {
        let entry = registrations.get(id)?;
        if entry.repository_id != binding.repository_id
            || entry.generation == 0
            || participant_generations
                .insert(id.clone(), entry.generation)
                .is_some()
        {
            return None;
        }
    }
    participant_generations.get(owner)?;
    Some(CompositionRegisteredScope {
        owner_work_item_id: owner.to_owned(),
        participant_generations,
    })
}

pub(super) fn scope_evidence_matches(
    recorded: Option<&CompositionRegisteredScope>,
    current: Option<&CompositionRegisteredScope>,
) -> bool {
    rule::registered_composition_scope_is_current!(
        recorded.is_some(),
        current.is_some(),
        recorded == current
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_scope_requires_each_participant_current_and_known() {
        let previous = CompositionRegisteredScope {
            owner_work_item_id: "WI-B".into(),
            participant_generations: BTreeMap::from([("WI-A".into(), 1), ("WI-B".into(), 1)]),
        };
        let mut new = previous.clone();
        new.participant_generations.insert("WI-A".into(), 2);
        assert!(scope_evidence_matches(Some(&previous), Some(&previous)));
        assert!(scope_evidence_matches(Some(&new), Some(&new)));
        assert!(!scope_evidence_matches(Some(&previous), Some(&new)));
        assert!(!scope_evidence_matches(None, Some(&new)));
        assert!(!scope_evidence_matches(Some(&new), None));
        assert!(!scope_evidence_matches(None, None));
    }
}
