use super::{git, record_owner_for, runtime};
use cockpit_git::GitRepository;
use cockpit_protocol::{
    COLLABORATION_CAPABILITY, CollaborationDeclaration, DevelopmentBaseSelection,
    PUBLISH_CONFIGURED_PROJECT_RULES_ACTION, RuntimeCapabilityBinding,
    TaskAuthorizationBatchBudget, TaskAuthorizationBatchDecision,
    TaskAuthorizationBatchMemberRequest, TaskAuthorizationBatchRequest,
    TaskAuthorizationBatchReview, TaskAuthorizationPolicy, WorktreeRegistration,
};
use cockpit_repository::{
    CoordinationStore, WorkItemStartOptions, attach, attach_with_development_base,
    governance::rule_publication::qualified_local::configured_local_rule_owner_target,
    preflight_work_item_with_runtime_report, prepare_task_authorization_batch_manifest,
    record_task_authorization_batch_review, repository_id, start_work_item_with_options,
    work_item_status_snapshot_with_runtime,
};
use serde_json::Value;
use std::{fs, path::Path};

const RULE: &str = ".ai/governance/rules.toml";

#[test]
fn registered_publication_batch_uses_actual_distinct_worktrees_and_exact_snapshots() {
    let temporary = tempfile::tempdir().unwrap();
    let base = temporary.path().canonicalize().unwrap();
    let primary = base.join("primary");
    let receiver = base.join("receiver.git");
    fs::create_dir(&primary).unwrap();
    git(&primary, &["init", "-qb", "main"]);
    git(&primary, &["config", "user.name", "Synthetic Owner"]);
    git(&primary, &["config", "user.email", "owner@example.invalid"]);
    git(&primary, &["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(primary.join(".ai/governance")).unwrap();
    fs::write(
        primary.join(RULE),
        b"schema_version = 2\nrules = []\ncases = []\n",
    )
    .unwrap();
    git(&primary, &["add", "--", RULE]);
    git(&primary, &["commit", "-qm", "root"]);
    git(
        &primary,
        &[
            "clone",
            "-q",
            "--bare",
            "--no-local",
            ".",
            "../receiver.git",
        ],
    );
    assert_eq!(receiver.canonicalize().unwrap(), receiver);
    git(
        &primary,
        &["remote", "add", "origin", receiver.to_str().unwrap()],
    );
    git(
        &primary,
        &[
            "fetch",
            "-q",
            "--",
            "../receiver.git",
            "+refs/heads/main:refs/remotes/origin/main",
        ],
    );
    attach_with_development_base(
        &primary,
        &DevelopmentBaseSelection {
            remote: "origin".into(),
            branch: "main".into(),
        },
    )
    .unwrap();
    let binding = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: runtime().runtime_version,
        runtime_digest: runtime().runtime_digest,
        capability: COLLABORATION_CAPABILITY.into(),
    };
    let store =
        CoordinationStore::open(&GitRepository::discover(&primary).unwrap(), binding.clone())
            .unwrap();
    let a = base.join("child-a");
    let b = base.join("child-b");
    let a_registration = set_up_child(&primary, &a, "child-a", "WI-A", &binding);
    let b_registration = set_up_child(&primary, &b, "child-b", "WI-B", &binding);
    let request = TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository_id(&primary).to_string(),
        members: ["WI-B", "WI-A"]
            .into_iter()
            .map(|wi| TaskAuthorizationBatchMemberRequest {
                work_item_id: wi.to_owned(),
                actions: vec![PUBLISH_CONFIGURED_PROJECT_RULES_ACTION.into()],
                expires_at: "2098-01-01T00:00:00Z".into(),
                budget: TaskAuthorizationBatchBudget {
                    start_quota: 1,
                    retry_budget_by_check: Default::default(),
                },
            })
            .collect(),
    };
    store.register(a_registration).unwrap();
    assert!(prepare_task_authorization_batch_manifest(&primary, &request, &runtime()).is_err());
    store.register(b_registration).unwrap();
    let manifest =
        prepare_task_authorization_batch_manifest(&primary, &request, &runtime()).unwrap();
    for (member, checkout) in manifest.members.iter().zip([&a, &b]) {
        let actual =
            work_item_status_snapshot_with_runtime(checkout, &member.work_item_id, &runtime())
                .unwrap();
        assert_eq!(member.snapshot_digest, actual.snapshot_digest);
        assert_eq!(
            member.parent_grant_id,
            actual.task_authorization.unwrap().grant_id.unwrap()
        );
    }
    let review = TaskAuthorizationBatchReview {
        schema_version: 1,
        repository_id: manifest.repository_id.clone(),
        manifest_digest: manifest.manifest_digest.clone(),
        decision: TaskAuthorizationBatchDecision::ConfirmReview,
        reviewer_actor: "human:synthetic-owner".into(),
        authority_source: "conversation:synthetic-owner".into(),
        recorded_at: chrono::Utc::now().to_rfc3339(),
        reason: "synthetic independently observed members".into(),
    };
    let receipt =
        record_task_authorization_batch_review(&primary, &manifest, &review, &runtime()).unwrap();
    assert_eq!(receipt.child_grants.len(), 2);
    let path = primary.join(".ai/evidence/task-authorization-batches");
    let files = || fs::read_dir(&path).unwrap().count();
    assert_eq!(files(), 1);
    git(
        &b,
        &[
            "commit",
            "--allow-empty",
            "-qm",
            "move registered child HEAD",
        ],
    );
    assert!(
        record_task_authorization_batch_review(&primary, &manifest, &review, &runtime()).is_err()
    );
    assert_eq!(files(), 1);
}

fn set_up_child(
    primary: &Path,
    child: &Path,
    branch: &str,
    wi: &str,
    binding: &RuntimeCapabilityBinding,
) -> WorktreeRegistration {
    let sibling = format!("../{branch}");
    git(
        primary,
        &["worktree", "add", "-qb", branch, &sibling, "HEAD"],
    );
    assert_eq!(child.canonicalize().unwrap(), child);
    attach(child).unwrap();
    start_work_item_with_options(
        child,
        wi,
        "bounded publish",
        "verify exact rule candidate",
        &[RULE.into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["exact candidate reviewed".into()],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: Some(TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: format!("agent:{wi}"),
                authority_source: format!("conversation:owner-{wi}"),
                allowed_actions: vec![PUBLISH_CONFIGURED_PROJECT_RULES_ACTION.into()],
                closeout_actions: vec![],
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: configured_local_rule_owner_target(child),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = child.join(format!(".ai/work-items/active/{wi}.contract.json"));
    preflight_work_item_with_runtime_report(child, &contract_path, &runtime()).unwrap();
    record_owner_for(child, wi);
    let contract: Value = serde_json::from_slice(&fs::read(contract_path).unwrap()).unwrap();
    let topology = GitRepository::discover(child).unwrap().topology().unwrap();
    assert_eq!(topology.worktree_path, child);
    WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id(child),
        work_item_id: wi.into(),
        contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
        worktree_path: topology.worktree_path.to_str().unwrap().into(),
        branch: topology.branch.unwrap(),
        head: topology.head.unwrap(),
        generation: 1,
        declaration: CollaborationDeclaration::default(),
        runtime: binding.clone(),
        environment: None,
    }
}
