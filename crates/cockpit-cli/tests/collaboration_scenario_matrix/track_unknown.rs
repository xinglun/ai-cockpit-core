use super::*;
use cockpit_protocol::{CoordinationIntent, CoordinationRequestState, RuntimeContext};
use cockpit_verification::composition::{
    CompositionCleanupDisposition, CompositionExecutionOutcome, ReuseDecision, ReuseDecisionKind,
    execution_records_digest,
};
use cockpit_verification::{
    CompositionAttempt, CompositionProcessIdentity, CompositionSupervisorBackend,
    CompositionSupervisorReceipt, new_supervised_composition_attempt_id,
};
use serde_json::{Value, json};

#[test]
fn mcp_tracks_only_the_current_unresolved_composition_without_execution() {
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
    let compositions = store.root().join("compositions");
    fs::create_dir(&compositions).unwrap();
    let seed =
        |name, ordinal, generation| seed_unknown(&compositions, &input, name, ordinal, generation);
    let call = |attempt_id: &str| -> Value {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"work_item_coordination","arguments":{
                    "action":"track-unknown-composition","workItemId":id,"attemptId":attempt_id
                }
            }}),
            root.path(),
            &runtime,
        )["result"]
            .clone()
    };
    let (old_id, old_path, old_bytes) = seed("synthetic-old-generation", 1, 2);
    let stale = call(&old_id);
    assert_eq!(stale["isError"], true, "{stale:#}");
    assert!(
        stale
            .to_string()
            .contains("current integration owner registration"),
        "{stale:#}"
    );
    assert!(store.inspect().unwrap().requests.is_empty());
    let (current_id, path, bytes) = seed("synthetic-current-generation", 2, 1);
    let obsolete = call(&old_id);
    assert_eq!(obsolete["isError"], true, "{obsolete:#}");
    assert!(
        obsolete.to_string().contains("no longer current"),
        "{obsolete:#}"
    );
    assert!(store.inspect().unwrap().requests.is_empty());

    let response = call(&current_id);
    assert_ne!(response["isError"], true, "{response:#}");
    let recorded = store.inspect().unwrap().requests;
    assert_eq!(recorded.len(), 1);
    let record = &recorded[0];
    assert_eq!(record.target_work_item_id, id);
    assert_eq!(record.target_generation, 1);
    assert_eq!(record.state, CoordinationRequestState::Requested);
    assert_eq!(record.intent, CoordinationIntent::WaitForDependency);
    assert_eq!(response["structuredContent"]["result"], json!(record));
    let request_path = store
        .root()
        .join("requests")
        .join(format!("{}.json", record.request_id));
    let written = fs::read(&request_path).unwrap();
    assert_eq!(
        call(&current_id)["structuredContent"]["result"],
        json!(record)
    );
    assert_eq!(fs::read(request_path).unwrap(), written);
    assert_eq!(store.inspect().unwrap().requests, recorded);
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(old_path).unwrap(), old_bytes);
    assert!(
        !input.state_dir.exists(),
        "tracking never dispatches a verifier"
    );
}

pub(super) fn seed_unknown(
    compositions: &Path,
    input: &CompositionInput,
    name: &str,
    ordinal: u128,
    generation: u64,
) -> (String, std::path::PathBuf, Vec<u8>) {
    let synthetic_process = CompositionProcessIdentity {
        process_id: u32::MAX,
        start_time_ticks: None,
        process_group_id: None,
        session_id: None,
    };
    let attempt_id = new_supervised_composition_attempt_id(input, name);
    let attempt = CompositionAttempt {
        schema_version: 3,
        attempt_id: attempt_id.clone(),
        binding: input.binding.clone(),
        identity: input.identity.clone(),
        preconditions: input.preconditions.clone(),
        isolated_worktree: "synthetic-not-a-real-worktree".into(),
        text_conflicts: Vec::new(),
        execution_records: Vec::new(),
        processes_spawned: 1,
        reuse_decision: ReuseDecision {
            kind: ReuseDecisionKind::Execute,
            reason: "synthetic test fixture, no actual process".into(),
            predecessor_attempt_id: None,
        },
        passed: false,
        failure: Some("synthetic uncertainty".into()),
        execution_outcome: CompositionExecutionOutcome::Unknown,
        execution_evidence_complete: false,
        supervisor_receipt: Some(CompositionSupervisorReceipt {
            schema_version: 1,
            backend: CompositionSupervisorBackend::LinuxSubreaper,
            attempt_id: attempt_id.clone(),
            run_nonce: name.into(),
            generation,
            registered_scope: None,
            owner: synthetic_process.clone(),
            supervisor: synthetic_process.clone(),
            linux_boot_id: None,
            environment_digest: Digest::sha256_bytes(b"fixture environment"),
            runtime_version: input.binding.verifier.runtime_version.clone(),
            runtime_digest: input.binding.verifier.runtime_digest.clone(),
            repository_id: input.binding.repository_id.clone(),
            target_sha: input.binding.target_sha.clone(),
            snapshot_digest: Digest::sha256_bytes(b"fixture snapshot"),
            command_plan_digest: composition_commands_digest(&input.commands),
            input_environment_digest: Digest::sha256_bytes(b"fixture input environment"),
            execution_records_digest: execution_records_digest(&[]),
            descendants_reaped_to_echild: false,
        }),
        cleanup_disposition: CompositionCleanupDisposition::Deferred,
        owner_termination_signal: None,
        cleanup: None,
        recorded_at_unix_nanos: ordinal,
        owner_pid: Some(u32::MAX),
        process_observation_schema_version: 1,
        active_execution_node: Some(input.commands[0].node_id.clone()),
        active_process_group_id: None,
        active_process_group_identity: None,
        owned_tree_termination_unknown: true,
    };
    let mut filename = String::from("composition-");
    for byte in attempt_id.bytes() {
        use std::fmt::Write as _;
        write!(filename, "{byte:02x}").unwrap();
    }
    let path = compositions.join(format!("{filename}.json"));
    let bytes = serde_json::to_vec(&attempt).unwrap();
    fs::write(&path, &bytes).unwrap();
    (attempt_id, path, bytes)
}
