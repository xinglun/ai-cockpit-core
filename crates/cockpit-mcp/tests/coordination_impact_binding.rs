use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, ENVIRONMENT_DRIFT_CAPABILITY, IntegrationResponsibility,
    PROTOCOL_VERSION, RuntimeCapabilityBinding, RuntimeContext, WorktreeRegistration,
};
use cockpit_repository::{
    WorkItemStartOptions, attach, repository_id, start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const WI: &str = "WI-IMPACT-MCP";
const EVIDENCE: &str = "target/impact.json";
const EVENT_NAME: &str = "rpc-fixture-impact";

fn rpc(root: &Path, runtime: &RuntimeContext, arguments: Value) -> Value {
    cockpit_mcp::handle_request_for_repo(
        &json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":"work_item_coordination","arguments":arguments}
        }),
        root,
        runtime,
    )["result"]
        .clone()
}

fn persisted_bytes(base: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn collect(base: &Path, path: &Path, records: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).expect("list coordination storage") {
            let entry = entry.expect("coordination entry");
            let file_type = entry.file_type().expect("coordination file type");
            let path = entry.path();
            if file_type.is_dir() {
                collect(base, &path, records);
            } else {
                assert!(file_type.is_file(), "{path:?}");
                records.insert(
                    path.strip_prefix(base).unwrap().to_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut records = BTreeMap::new();
    collect(base, base, &mut records);
    records
}

#[test]
fn mcp_report_impact_writes_exact_event_replays_and_rejects_foreign_bindings() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    };
    git(&["init", "-q", "-b", "main", "--template="]);
    fs::write(root.join("README.md"), b"fixture\n").unwrap();
    git(&["add", "README.md"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "initial",
    ]);
    git(&["checkout", "-qb", "codex/impact-mcp"]);
    attach(&root).unwrap();
    start_work_item_with_options(
        &root,
        WI,
        "Report one bound synthetic impact",
        "Keep identical replay stable",
        &[".ai/**".into(), EVIDENCE.into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["report exact affected-provider evidence".into()],
            ..Default::default()
        },
    )
    .unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    let evidence = br#"{"impact":"fixture"}"#;
    fs::write(root.join(EVIDENCE), evidence).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"impact-mcp-native-fixture"),
    };
    let topology = GitRepository::discover(&root).unwrap().topology().unwrap();
    let contract: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{WI}.contract.json"))).unwrap(),
    )
    .unwrap();
    let registration = WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id(&root),
        work_item_id: WI.into(),
        contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.unwrap(),
        head: topology.head.unwrap(),
        generation: 1,
        declaration: CollaborationDeclaration {
            integration_responsibility: IntegrationResponsibility {
                responsible_work_item_id: WI.into(),
                target_branch: "main".into(),
                composition_order: vec![WI.into()],
                rationale: "synthetic fixture owner".into(),
            },
            ..Default::default()
        },
        runtime: RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: runtime.runtime_version.clone(),
            runtime_digest: runtime.runtime_digest.clone(),
            capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
        },
        environment: None,
    };
    let registered = rpc(
        &root,
        &runtime,
        json!({"action":"register","registration":registration}),
    );
    assert_eq!(
        registered["structuredContent"]["result"]["workItemId"], WI,
        "{registered}"
    );
    let registered_store = cockpit_repository::CoordinationStore::open_read_only(
        &GitRepository::discover(&root).unwrap(),
        registration.runtime.clone(),
    )
    .unwrap();
    let store_root = registered_store.root();
    let before = persisted_bytes(store_root);
    let event = json!({
        "schemaVersion":1, "eventId":EVENT_NAME, "repositoryId":registration.repository_id,
        "workItemId":WI, "generation":1, "kind":"impact", "source":"synthetic RPC fixture",
        "evidenceRefs":[EVIDENCE]
    });
    let report = |event: &Value| {
        rpc(
            &root,
            &runtime,
            json!({"action":"report-impact","event":event}),
        )
    };
    let written = report(&event);
    assert_ne!(written["isError"], true, "{written}");
    let outcome = &written["structuredContent"]["result"];
    assert_eq!(outcome["eventId"], EVENT_NAME);
    assert_eq!(outcome["repositoryId"], json!(registration.repository_id));
    assert_eq!(outcome["workItemId"], WI);
    assert_eq!(outcome["generation"], 1);
    assert_eq!(
        outcome["evidenceDigests"][EVIDENCE],
        json!(Digest::sha256_bytes(evidence))
    );

    let stored = persisted_bytes(store_root);
    let key = PathBuf::from(format!("events/{EVENT_NAME}.json"));
    assert_eq!(stored.len(), before.len() + 1);
    assert_eq!(
        serde_json::from_slice::<Value>(&stored[&key]).unwrap(),
        *outcome
    );
    for (path, original) in &before {
        assert_eq!(&stored[path], original, "{path:?}");
    }
    let replayed = report(&event);
    assert_eq!(
        replayed["structuredContent"]["result"], *outcome,
        "{replayed}"
    );
    assert_eq!(persisted_bytes(store_root), stored);

    let mut bad_digest = serde_json::Map::new();
    bad_digest.insert(
        EVIDENCE.into(),
        json!(Digest::sha256_bytes(b"wrong fixture bytes")),
    );
    for (field, value, diagnostic) in [
        (
            "repositoryId",
            json!(Digest::sha256_bytes(b"another fixture repository")),
            "event repository identity differs",
        ),
        ("generation", json!(2), "expected generation 1, got 2"),
        (
            "evidenceDigests",
            Value::Object(bad_digest),
            "event evidence digest does not match",
        ),
    ] {
        let mut wrong = event.clone();
        wrong["eventId"] = json!(format!("rejected-{field}"));
        wrong[field] = value;
        let denied = report(&wrong);
        assert_eq!(denied["isError"], true, "{denied}");
        let message = denied["content"][0]["text"].as_str().unwrap();
        assert!(
            message.to_ascii_lowercase().contains(diagnostic),
            "{message}"
        );
        assert_eq!(
            persisted_bytes(store_root),
            stored,
            "denied {field} wrote coordination state"
        );
    }
}
