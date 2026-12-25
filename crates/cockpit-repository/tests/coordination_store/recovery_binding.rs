use super::*;

#[test]
fn recovery_rejects_nonexact_stored_bindings_before_writing() {
    let root = repository();
    let foreign = repository();
    let store = store(root.path());
    let provider = "WI-BINDING-PROVIDER";
    let consumer = "WI-BINDING-CONSUMER";
    let another = "WI-BINDING-OTHER";
    for id in [provider, consumer, another] {
        store
            .register(registration(root.path(), id, 1))
            .expect("register exact fixture");
    }
    let event = store
        .publish_event(CoordinationEvent {
            schema_version: 1,
            event_id: "exact-impact".into(),
            repository_id: repository_id(root.path()),
            work_item_id: provider.into(),
            generation: 1,
            kind: CoordinationEventKind::Impact,
            source: "exact-recovery-fixture".into(),
            evidence_refs: vec!["evidence/impact.json".into()],
            evidence_digests: Default::default(),
            outcome_ids: Vec::new(),
            environment_change: None,
        })
        .expect("publish real event for recovery fixture");
    let event_path = store.root().join("events/exact-impact.json");
    let recovery_path = store.root().join("recoveries");
    let snapshot = |path: &Path| fs::read(path).expect("read an exact fixture record");
    let changed_record = |path: &Path, replacement: &[u8], purpose: &str| {
        let original = snapshot(path);
        fs::write(path, replacement).expect("substitute synthetic fixture record");
        let result = cockpit_repository::recover_impact(&store, &event.event_id, consumer, 1);
        let entries = fs::read_dir(&recovery_path)
            .expect("recovery directory")
            .count();
        fs::write(path, original).expect("restore exact synthetic fixture");
        (purpose.to_owned(), result.is_err(), entries)
    };
    let mut wrong_event = event.clone();
    wrong_event.event_id = "other-event".into();
    let wrong_event_bytes = serde_json::to_vec(&wrong_event).expect("encode mismatched event");
    let other_content = snapshot(&store.registration_path(another));
    let mut wrong_repository = event.clone();
    wrong_repository.repository_id = repository_id(foreign.path());
    assert_ne!(event.repository_id, wrong_repository.repository_id);
    let wrong_repo_bytes = serde_json::to_vec(&wrong_repository).expect("encode wrong repository");

    let result = changed_record(&event_path, &wrong_event_bytes, "event frame/file");
    assert_eq!(result, ("event frame/file".into(), true, 0));
    let result = changed_record(
        &store.registration_path(provider),
        &other_content,
        "provider subject",
    );
    assert_eq!(result, ("provider subject".into(), true, 0));
    let result = changed_record(
        &store.registration_path(consumer),
        &other_content,
        "consumer subject",
    );
    assert_eq!(result, ("consumer subject".into(), true, 0));
    let result = changed_record(&event_path, &wrong_repo_bytes, "foreign repository");
    assert_eq!(result, ("foreign repository".into(), true, 0));

    let recovery =
        cockpit_repository::recover_impact(&store, &event.event_id, consumer, 1).expect("recover");
    let path = recovery_path.join(format!("{}.json", recovery.consumption_id));
    let first = snapshot(&path);
    assert_eq!(
        cockpit_repository::recover_impact(&store, &event.event_id, consumer, 1)
            .expect("idempotent replay"),
        recovery
    );
    assert_eq!(snapshot(&path), first);
    assert_eq!(
        fs::read_dir(recovery_path)
            .expect("single recovery")
            .count(),
        1
    );
}
