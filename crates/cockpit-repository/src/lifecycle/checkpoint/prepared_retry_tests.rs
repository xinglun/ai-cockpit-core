use crate::{
    WorkItemStartDeclaration, WorkItemStartOptions, attach,
    start_work_item_with_preparation_and_cleanup_discovery,
};
use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::Value;
use std::{fs, path::Path, process::Command};

const WI: &str = "WI-PREPARED-PREFLIGHT-RETRY";
const OTHER: &str = "WI-INDEPENDENT-RETRY";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn invoke(
    root: &Path,
    runtime: &RuntimeContext,
    wi: &str,
    scope: &[String],
    prepare: bool,
) -> Value {
    start_work_item_with_preparation_and_cleanup_discovery(
        root,
        &WorkItemStartDeclaration {
            work_item_id: wi,
            intent: "prepare the exact Work Item once",
            goal: "avoid repeating an unresolved preflight",
            scope,
            options: &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
            sources: &[],
            prepare,
        },
        runtime,
        None,
        &|_| {},
    )
    .unwrap()
}

#[test]
fn repeated_prepared_preflight_blockers_exhaust_only_this_work_item() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    fs::write(root.join("README.md"), "original\n").unwrap();
    fs::write(root.join("other.md"), "other\n").unwrap();
    fs::write(root.join("independent.md"), "independent\n").unwrap();
    git(&root, &["add", "."]);
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ],
    );
    attach(&root).unwrap();
    let runtime = RuntimeContext {
        runtime_version: "fixture".into(),
        runtime_digest: Digest::sha256_bytes(b"prepared fixture"),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
    };
    let scope = ["README.md".to_owned()];
    let other_scope = ["other.md".to_owned(), "independent.md".to_owned()];
    assert_eq!(
        invoke(&root, &runtime, WI, &scope, false)["state"],
        "implementation_active"
    );
    assert_eq!(
        invoke(&root, &runtime, OTHER, &other_scope, false)["state"],
        "implementation_active"
    );
    for wi in [WI, OTHER] {
        let contract = root.join(format!(".ai/work-items/active/{wi}.contract.json"));
        let preflight =
            crate::preflight_work_item_with_runtime_report(&root, &contract, &runtime).unwrap();
        assert_ne!(preflight.decision.state, cockpit_core::DecisionState::Red);
    }
    let commit = |message: &str| {
        git(
            &root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                message,
                "--allow-empty",
            ],
        );
    };
    fs::write(root.join("other.md"), "unsupported change\n").unwrap();
    git(&root, &["add", "other.md"]);
    commit("scoped fixture blocker");
    let first = invoke(&root, &runtime, WI, &scope, true);
    assert_eq!(first["state"], "blocked", "{first}");
    assert!(first["continuation"].is_object(), "{first}");
    assert_eq!(first["preflightIdle"]["remainingAutomaticRetries"], 1);
    commit("unchanged scope blocker, incidental new snapshot");
    let second = invoke(&root, &runtime, WI, &scope, true);
    assert_eq!(second["state"], "blocked", "{second}");
    assert_eq!(second["preflightIdle"]["remainingAutomaticRetries"], 0);
    assert_eq!(second["preflightIdle"]["state"], "paused_no_progress");
    assert!(second["continuation"].is_null(), "{second}");
    let idle_record = root.join(format!(
        ".ai/locks/.cockpit-transactions/{WI}.prepared-preflight-idle.json"
    ));
    let terminal = fs::read(&idle_record).unwrap();
    let third = invoke(&root, &runtime, WI, &scope, true);
    assert_eq!(third["state"], "blocked", "{third}");
    assert!(
        third["continuation"].is_null(),
        "unchanged preflight reoffered continuation: {third}"
    );
    assert_eq!(third["nextActions"], serde_json::json!(["refresh_status"]));

    assert_eq!(fs::read(&idle_record).unwrap(), terminal);
    assert_eq!(
        first["preflightIdle"]["fingerprint"],
        third["preflightIdle"]["fingerprint"]
    );
    let disjoint = invoke(&root, &runtime, OTHER, &other_scope, true);
    assert_eq!(disjoint["state"], "checkpointed", "{disjoint}");
    fs::write(root.join("other.md"), "other\n").unwrap();
    git(&root, &["add", "other.md"]);
    commit("repair the actual scope blocker");
    let resolved = invoke(&root, &runtime, WI, &scope, true);
    assert_eq!(resolved["state"], "checkpointed", "{resolved}");
    assert!(!idle_record.exists());
}

#[test]
fn prepared_checkpoint_without_current_authority_never_offers_automatic_retry() {
    use cockpit_protocol::{AssuranceLevel, TaskAuthorizationCaller, TaskAuthorizationPolicy};
    const ID: &str = "WI-PREPARED-EXACT-PREFLIGHT-ONLY";
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "fixture baseline",
        ],
    );
    attach(&root).unwrap();
    let runtime = RuntimeContext {
        runtime_version: "fixture".into(),
        runtime_digest: Digest::sha256_bytes(b"only preflight"),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
    };
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:prepared-preflight".into(),
        authority_source: "conversation:prepared-preflight".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let options = WorkItemStartOptions {
        authority: "authorized".into(),
        acceptance_criteria: vec!["Verify authorized preparation".into()],
        task_authorization: Some(TaskAuthorizationPolicy {
            schema_version: 1,
            agent_actor: caller.actor.clone(),
            authority_source: caller.authority_source.clone(),
            allowed_actions: vec!["run_preflight".into()],
            closeout_actions: Vec::new(),
            expires_at: None,
            public_target: None,
        }),
        ..Default::default()
    };
    let scope = ["README.md".to_owned()];
    let intent = "prepare an exactly scoped Work Item";
    let goal = "preserve the failure from checkpoint admission";
    crate::start_work_item_with_options(&root, ID, intent, goal, &scope, &options).unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{ID}.contract.json"));
    let summary = active.join(format!("{ID}.summary.json"));
    crate::preflight_work_item_with_runtime(&root, &contract, &runtime).unwrap();
    let bound: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    crate::record_work_item_governance_controls_with_runtime(
        &root,
        ID,
        &serde_json::json!({"decisionEvidence":{
            "schemaVersion":1,
            "decisionId":"contract-preflight-review",
            "decision":"confirm_review",
            "workItemId":ID,
            "repositoryId":crate::repository_id(&root),
            "contractDigest":crate::contract_digest(&contract).unwrap(),
            "preflightDecisionDigest":bound["preflightDecisionDigest"],
            "repositorySnapshotDigest":bound["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),
            "recordedBy":"agent:test-recorder",
            "reason":"Synthetic confirmation of the exact preflight-only policy"
        }}),
        &runtime,
    )
    .unwrap();
    let result = start_work_item_with_preparation_and_cleanup_discovery(
        &root,
        &WorkItemStartDeclaration {
            work_item_id: ID,
            intent,
            goal,
            scope: &scope,
            options: &options,
            sources: &[],
            prepare: true,
        },
        &runtime,
        Some(&caller),
        &|_| {},
    )
    .unwrap();
    assert_eq!(result["state"], "checkpoint_blocked", "{result}");
    assert!(
        result["checkpointError"]
            .as_str()
            .unwrap()
            .contains("task_authorization_action_outside_scope"),
        "{result}"
    );
    assert_eq!(result["checkpointIdle"]["state"], "unavailable");
    assert!(result["checkpointIdle"]["unchangedFailures"].is_null());
    assert_eq!(result["nextActions"], serde_json::json!(["refresh_status"]));
    assert!(result["continuation"].is_null());
    assert!(
        !root
            .join(format!(
                ".ai/locks/.cockpit-transactions/{ID}.prepared-checkpoint-idle.json"
            ))
            .exists()
    );
    let summary = fs::read(root.join(format!(".ai/work-items/active/{ID}.summary.json"))).unwrap();
    let summary: Value = serde_json::from_slice(&summary).unwrap();
    assert_eq!(summary["checkpointCount"], 0);
}
