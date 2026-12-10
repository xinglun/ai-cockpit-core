use super::*;
use cockpit_protocol::{ResourceClaim, ResourceClaimMode, ResourceReservation, RuntimeContext};
use serde_json::json;

#[test]
fn mcp_pause_refuses_an_unconfirmed_or_obsolete_composition_without_releasing_anything() {
    let root = repository();
    let (id, input) = composition_fixture(root.path());
    let git = GitRepository::discover(root.path()).unwrap();
    let binding = candidate_composition_runtime();
    let runtime = RuntimeContext {
        runtime_version: binding.runtime_version.clone(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: binding.runtime_digest.clone(),
    };
    let store = CoordinationStore::open(&git, binding).unwrap();
    cockpit_repository::reserve_resources(
        &store,
        ResourceReservation {
            schema_version: 1,
            repository_id: repository_id(root.path()),
            reservation_id: "synthetic-pause-retention".into(),
            work_item_id: id.clone(),
            generation: 1,
            resources: vec![ResourceClaim {
                resource_id: "synthetic-pause-resource".into(),
                mode: ResourceClaimMode::Exclusive,
                serial: true,
            }],
        },
    )
    .unwrap();
    let compositions = store.root().join("compositions");
    fs::create_dir(&compositions).unwrap();
    let (old, old_path, old_bytes) =
        track_unknown::seed_unknown(&compositions, &input, "synthetic-old-pause", 1, 1);
    let (current, path, bytes) =
        track_unknown::seed_unknown(&compositions, &input, "synthetic-current-pause", 2, 1);
    let before = store.inspect().unwrap();
    let call = |attempt_id: &str| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"work_item_coordination","arguments":{
                    "action":"pause-unknown-composition","workItemId":id,"attemptId":attempt_id
                }
            }}),
            root.path(),
            &runtime,
        )["result"]
            .clone()
    };
    for (attempt_id, diagnostic) in [
        (&old, "no longer current"),
        (&current, "termination is unconfirmed"),
    ] {
        let refused = call(attempt_id);
        assert_eq!(refused["isError"], true, "{refused:#}");
        let message = refused["content"][0]["text"].as_str().unwrap();
        assert!(message.contains(diagnostic), "{message}");
        assert!(message.contains("Outcome"), "{message}");
        let after = store.inspect().unwrap();
        assert_eq!(after.requests, before.requests);
        assert_eq!(after.events, before.events);
        assert_eq!(after.registrations, before.registrations);
        assert_eq!(after.reservations, before.reservations);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&old_path).unwrap(), old_bytes);
        assert!(!input.state_dir.exists());
    }
}
