use super::*;
use std::collections::BTreeMap;

fn snapshot(root: &Path) -> BTreeMap<std::path::PathBuf, Option<Vec<u8>>> {
    fn visit(
        root: &Path,
        current: &Path,
        contents: &mut BTreeMap<std::path::PathBuf, Option<Vec<u8>>>,
    ) {
        for entry in fs::read_dir(current).expect("inspect coordination directory") {
            let entry = entry.expect("inspect coordination record");
            let path = entry.path();
            let relative = path.strip_prefix(root).expect("relative record").to_owned();
            if entry
                .file_type()
                .expect("coordination record type")
                .is_dir()
            {
                contents.insert(relative, None);
                visit(root, &path, contents);
            } else {
                contents.insert(relative, Some(fs::read(path).expect("record bytes")));
            }
        }
    }
    let mut contents = BTreeMap::new();
    visit(root, root, &mut contents);
    contents
}

#[test]
fn legacy_reservation_is_visible_without_mutating_or_blocking_unrelated_work() {
    let root = repository();
    let writer = store(root.path());
    writer
        .register(registration(root.path(), "WI-OLD", 1))
        .unwrap();
    let held = reservation(root.path(), "WI-OLD", "old-reservation", &["src/a"]);
    let held_digest = cockpit_protocol::digest_json(&held).unwrap();
    reserve_resources(&writer, held).unwrap();
    let before_advance = cockpit_repository::collaboration_projection(&writer).unwrap();
    let before_advance = serde_json::to_value(before_advance).unwrap();
    assert!(
        before_advance
            .get("unresolvedResourceReservations")
            .is_none()
    );

    fs::write(root.path().join("generation-two.txt"), "changed\n").unwrap();
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "generation two"]);
    writer
        .register(registration(root.path(), "WI-OLD", 2))
        .unwrap();
    writer
        .register(registration(root.path(), "WI-OTHER", 1))
        .unwrap();

    let git = GitRepository::discover(root.path()).unwrap();
    let reader = CoordinationStore::open_read_only(&git, binding()).unwrap();
    let before_inspection = snapshot(writer.root());
    for _ in 0..2 {
        let projection = cockpit_repository::collaboration_projection(&reader).unwrap();
        assert!(
            projection.unknowns.is_empty(),
            "coordination admission is unaffected"
        );
        assert!(!projection.blockers.contains_key("WI-OTHER"));
        assert_eq!(
            serde_json::to_value(projection).unwrap()["unresolvedResourceReservations"],
            serde_json::json!([{
                "disposition": "quarantined",
                "resourceIdentity": "opaque_legacy",
                "stopEvidenceAvailability": "unavailable_for_legacy_reservation",
                "requiresHumanDecision": {
                    "subject": {
                        "repositoryId": repository_id(root.path()),
                        "workItemId": "WI-OLD",
                        "reservationId": "old-reservation",
                        "heldReservationDigest": held_digest,
                        "heldGeneration": 1,
                        "currentGeneration": 2,
                        "resourceIds": ["src/a"],
                    },
                    "confirmationUnavailable": true,
                    "choices": [
                        {
                            "action": "keep_isolated",
                            "consequence": "Keep the held resources unavailable for reuse and preserve their occupation and evidence.",
                        },
                        {
                            "action": "retire_logical_identity",
                            "consequence": "Only with verified human confirmation, exclude one exact selected opaque logical identity from future assignment; do not release its physical occupation, delete evidence, or affect other resources.",
                        },
                    ],
                },
                "workItemId": "WI-OLD",
                "reservationId": "old-reservation",
                "heldGeneration": 1,
                "currentGeneration": 2,
                "resourceIds": ["src/a"],
                "code": "resource_stop_evidence_required",
                "liveness": "unknown",
                "nextOptions": [
                    "Do not reuse the held resources. Continue only in an independently authorized scope whose disjointness can be verified.",
                    "Stop only the affected scope when no verified disjoint scope is available.",
                    "Keep this reservation and its evidence. This legacy route cannot verify cessation or automatically replace, retire, or release the occupation. Evidence from another resource or platform does not establish this occupation has stopped."
                ]
            }]),
        );
        assert_eq!(snapshot(writer.root()), before_inspection);
    }
    assert!(matches!(
        reserve_resources(&writer, reservation(root.path(), "WI-OTHER", "overlap", &["src/a"])),
        Err(CoordinationError::ResourceConflict(resource)) if resource == "src/a"
    ));
    reserve_resources(
        &writer,
        reservation(root.path(), "WI-OTHER", "disjoint", &["src/b"]),
    )
    .expect("disjoint resource is still available");
    let final_snapshot = snapshot(writer.root());
    assert_eq!(
        final_snapshot.get(Path::new("reservations/old-reservation.json")),
        before_inspection.get(Path::new("reservations/old-reservation.json")),
    );
}
