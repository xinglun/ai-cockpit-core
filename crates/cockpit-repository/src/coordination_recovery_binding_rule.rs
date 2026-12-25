macro_rules! exact_impact_recovery_binding {
    ($event:expr, $provider:expr, $consumer:expr => $event_id:expr, $consumer_id:expr, $consumer_generation:expr) => {{
        let event = $event;
        let provider = $provider;
        let consumer = $consumer;
        exact_impact_recovery_binding!(
            event.event_id == $event_id,
            provider.work_item_id == event.work_item_id,
            consumer.work_item_id == $consumer_id,
            provider.repository_id == event.repository_id,
            consumer.repository_id == event.repository_id,
            provider.generation >= event.generation,
            consumer.generation == $consumer_generation
        )
    }};
    (
        $event_matches:expr,
        $provider_matches:expr,
        $consumer_matches:expr,
        $provider_repository_matches:expr,
        $consumer_repository_matches:expr,
        $provider_covers_event:expr,
        $consumer_is_current:expr
    ) => {
        $event_matches
            && $provider_matches
            && $consumer_matches
            && $provider_repository_matches
            && $consumer_repository_matches
            && $provider_covers_event
            && $consumer_is_current
    };
}

pub(super) use exact_impact_recovery_binding;

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{
        CollaborationDeclaration, CoordinationEvent, CoordinationEventKind,
        RuntimeCapabilityBinding, WorktreeRegistration,
    };

    fn registration(
        repository_id: Digest,
        work_item_id: &str,
        generation: u64,
    ) -> WorktreeRegistration {
        WorktreeRegistration {
            schema_version: 1,
            repository_id,
            work_item_id: work_item_id.into(),
            contract_digest: Digest::sha256_bytes(b"contract"),
            worktree_path: "worktree".into(),
            branch: "branch".into(),
            head: "head".into(),
            generation,
            declaration: CollaborationDeclaration::default(),
            runtime: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "1".into(),
                runtime_digest: Digest::sha256_bytes(b"runtime"),
                capability: "capability".into(),
            },
            environment: None,
        }
    }

    #[test]
    fn recovery_requires_exact_event_subjects_repository_and_asymmetric_generations() {
        let repository = Digest::sha256_bytes(b"repository");
        let foreign = Digest::sha256_bytes(b"foreign repository");
        let event = CoordinationEvent {
            schema_version: 1,
            event_id: "impact".into(),
            repository_id: repository.clone(),
            work_item_id: "WI-P".into(),
            generation: 2,
            kind: CoordinationEventKind::Impact,
            source: "source".into(),
            evidence_refs: Vec::new(),
            evidence_digests: Default::default(),
            outcome_ids: Vec::new(),
            environment_change: None,
        };
        let provider = registration(repository.clone(), "WI-P", 3);
        let consumer = registration(repository.clone(), "WI-C", 4);
        let allowed = |event: &CoordinationEvent,
                       provider: &WorktreeRegistration,
                       consumer: &WorktreeRegistration,
                       event_id: &str,
                       consumer_id: &str,
                       generation: u64| {
            super::exact_impact_recovery_binding!(event, provider, consumer => event_id, consumer_id, generation)
        };
        assert!(allowed(&event, &provider, &consumer, "impact", "WI-C", 4));
        assert!(allowed(
            &event,
            &registration(repository.clone(), "WI-P", 2),
            &consumer,
            "impact",
            "WI-C",
            4
        ));
        assert!(!allowed(&event, &provider, &consumer, "other", "WI-C", 4));
        assert!(!allowed(
            &event,
            &registration(repository.clone(), "WI-X", 3),
            &consumer,
            "impact",
            "WI-C",
            4
        ));
        assert!(!allowed(&event, &provider, &consumer, "impact", "WI-X", 4));
        assert!(!allowed(
            &event,
            &registration(foreign.clone(), "WI-P", 3),
            &consumer,
            "impact",
            "WI-C",
            4
        ));
        assert!(!allowed(
            &event,
            &provider,
            &registration(foreign, "WI-C", 4),
            "impact",
            "WI-C",
            4
        ));
        assert!(!allowed(
            &event,
            &registration(repository, "WI-P", 1),
            &consumer,
            "impact",
            "WI-C",
            4
        ));
        assert!(!allowed(&event, &provider, &consumer, "impact", "WI-C", 3));
        assert!(!allowed(&event, &provider, &consumer, "impact", "WI-C", 5));
    }
}
