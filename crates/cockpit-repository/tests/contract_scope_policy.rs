#[path = "support/configured_object_rule_checkout.rs"]
mod checkout;
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{ExecutionPath, HostEvidence, RuleAuthority},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::ObjectExecutionRuleBinding,
    },
};
use cockpit_protocol::{ContractAmendmentRequest, RuntimeContext, TaskAuthorizationPolicy};
use cockpit_repository::{
    WorkItemStartDeclaration, WorkItemStartOptions,
    apply_work_item_contract_amendment_with_synced_scope,
    governance::managed_project_effect::{
        ConfiguredObjectPolicySession, ConfiguredScopeEnrollmentAuthority,
        ConfiguredScopeRuleAuthority, ObjectRuleEnrollment, ObjectRuleEnrollmentState,
    },
    preflight_work_item_with_synced_scope, start_work_item_with_options_and_runtime,
    start_work_item_with_synced_scope,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

fn linked(primary: &Path, parent: &Path, branch: &str) -> PathBuf {
    let root = parent.join(branch);
    checkout::git(
        primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            root.to_str().unwrap(),
            "HEAD",
        ],
    );
    cockpit_repository::attach(&root).unwrap();
    root
}

fn contract(root: &Path, wi: &str) -> PathBuf {
    root.join(format!(".ai/work-items/active/{wi}.contract.json"))
}

fn active_bytes(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let dir = root.join(".ai/work-items/active");
    match fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name().into(), fs::read(entry.path()).unwrap())
            })
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => panic!("{error}"),
    }
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic policy test Runtime"),
    }
}

struct FixtureScopeAuthority(Mutex<ConfiguredScopeRuleAuthority>);

impl ConfiguredScopeEnrollmentAuthority for FixtureScopeAuthority {
    fn current_scope_authority(&self) -> Option<ConfiguredScopeRuleAuthority> {
        Some(self.0.lock().unwrap().clone())
    }
}

impl FixtureScopeAuthority {
    fn set_state(&self, state: ObjectRuleEnrollmentState, digest: Option<Digest>) {
        let mut trusted = self.0.lock().unwrap();
        trusted.live_rules.authority.epoch += 1;
        trusted.enrollment.authority = trusted.live_rules.authority.clone();
        trusted.enrollment.state = state;
        trusted.live_rules.effective_project_rule = digest;
        trusted.host = HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced,
        };
    }
}

#[test]
fn real_scope_generation_amendment_and_preflight_use_one_synchronized_policy() {
    let dir = tempfile::tempdir().unwrap();
    let primary = dir.path().join("primary");
    fs::create_dir(&primary).unwrap();
    let remote = checkout::prepare_configured_object_rule_checkout(&primary);
    let existing = linked(&primary, dir.path(), "scope-existing");
    let denied = linked(&primary, dir.path(), "scope-denied");
    let ordinary = linked(&primary, dir.path(), "scope-ordinary");
    let protected_draft = linked(&primary, dir.path(), "scope-protected-draft");
    let protected_amended_draft = linked(&primary, dir.path(), "scope-protected-amended");
    let ordinary_draft = linked(&primary, dir.path(), "scope-ordinary-draft");
    let repo = cockpit_repository::repository_id(&primary);
    let policy = ConfiguredObjectPolicySession::synchronize(&primary, &repo).unwrap();
    let protected = WorkItemStartOptions {
        deliverable: Some("project_operation:publish_branch".parse().unwrap()),
        task_authorization: Some(TaskAuthorizationPolicy {
            schema_version: 1,
            agent_actor: "agent:fixture".into(),
            authority_source: "fixture-owner".into(),
            allowed_actions: vec!["run_preflight".into(), "publish_branch".into()],
            closeout_actions: vec![],
            expires_at: None,
            public_target: policy.configured_publication_target(),
        }),
        authority: "authorized".into(),
        risk: "normal".into(),
        acceptance_criteria: vec!["dependent local fixture only".into()],
        verification_commands: vec!["git diff --check".into()],
        ..WorkItemStartOptions::default()
    };
    let runtime = runtime();
    let scope = vec!["docs/**".into()];
    let declaration = |id, option| WorkItemStartDeclaration {
        work_item_id: id,
        intent: "Test concrete Scope restriction",
        goal: "Keep restricted operations outside the execution plan",
        scope: &scope,
        options: option,
        sources: &[],
        prepare: false,
    };
    let existing_id = "WI-SCOPE-EXISTING";
    let denied_id = "WI-SCOPE-DENIED";
    let ordinary_id = "WI-SCOPE-ORDINARY";
    let unverified_cache = start_work_item_with_synced_scope(
        &denied,
        &declaration("WI-SCOPE-RAW-CACHE", &protected),
        &runtime,
        &policy,
    )
    .expect_err("raw remote missing-file readback does not establish first-ever enrollment state");
    assert!(
        unverified_cache
            .to_string()
            .contains("protected_scope_policy_unavailable"),
        "{unverified_cache}"
    );
    assert!(!contract(&denied, "WI-SCOPE-RAW-CACHE").exists());
    let target = protected
        .task_authorization
        .as_ref()
        .unwrap()
        .public_target
        .as_ref()
        .unwrap();
    let authority_version = RuleAuthorityVersion {
        epoch: 1,
        snapshot: Digest::sha256_bytes(b"synthetic independently held scope authority"),
    };
    let host = Arc::new(FixtureScopeAuthority(Mutex::new(
        ConfiguredScopeRuleAuthority {
            enrollment: ObjectRuleEnrollment {
                repository: repo.clone(),
                endpoint: target.repository.parse().unwrap(),
                reference: target.base_branch.clone(),
                authority: authority_version.clone(),
                state: ObjectRuleEnrollmentState::NeverEnrolled,
            },
            live_rules: ObjectExecutionRuleBinding {
                product_policy: Digest::sha256_bytes(b"synthetic built-in policy"),
                effective_project_rule: None,
                authority: authority_version,
            },
            host: HostEvidence::Current {
                execution: ExecutionPath::Enforced,
                rule_authority: RuleAuthority::BuiltIn,
            },
        },
    )));
    let policy = policy.with_scope_authority(host.clone());
    start_work_item_with_synced_scope(
        &existing,
        &declaration(existing_id, &protected),
        &runtime,
        &policy,
    )
    .unwrap();
    assert!(contract(&existing, existing_id).is_file());

    for (draft, id, amended) in [
        (&protected_draft, "WI-SCOPE-PROTECTED-DRAFT", false),
        (&protected_amended_draft, "WI-SCOPE-PROTECTED-AMENDED", true),
    ] {
        cockpit_repository::scaffold_work_item(draft, id, "implementation").unwrap();
        if amended {
            let original: Value =
                serde_json::from_slice(&fs::read(contract(draft, id)).unwrap()).unwrap();
            cockpit_repository::amend_work_item_contract(
                draft,
                id,
                &json!({
                    "schemaVersion": 1,
                    "changeId": "ordinary-draft-amendment",
                    "expectedContractDigest": cockpit_protocol::digest_json(&original).unwrap(),
                    "reason": "Record an ordinary draft declaration before the protected activation request.",
                    "changes": [
                        {"path": "/intent", "operation": "set", "value": "Test concrete Scope restriction"},
                        {"path": "/goal", "operation": "set", "value": "Keep restricted operations outside the execution plan"},
                        {"path": "/scope", "operation": "replace", "value": scope},
                        {"path": "/risk", "operation": "set", "value": "normal"},
                        {"path": "/authority", "operation": "set", "value": "authorized"},
                        {"path": "/acceptanceCriteria", "operation": "replace", "value": protected.acceptance_criteria},
                        {"path": "/verification", "operation": "replace", "value": protected.verification_commands}
                    ],
                }),
                "",
            ).unwrap();
        }
        let before = active_bytes(draft);
        let history_before =
            cockpit_repository::read_work_item_contract_amendments(draft, id).unwrap();
        assert_eq!(history_before.len(), usize::from(amended));
        let unsupported = start_work_item_with_synced_scope(
            draft,
            &declaration(id, &protected),
            &runtime,
            &policy,
        )
        .expect_err("a protected draft cannot enter publication without exact native recovery");
        assert!(
            unsupported
                .to_string()
                .contains("protected_draft_activation_unsupported_without_exact_recovery"),
            "{unsupported}"
        );
        assert_eq!(active_bytes(draft), before);
        assert_eq!(
            cockpit_repository::read_work_item_contract_amendments(draft, id).unwrap(),
            history_before
        );
        assert!(
            !draft
                .join(format!(".ai/evidence/{id}.activation-transition"))
                .exists()
        );
        assert!(
            !primary
                .join(format!(".git/cockpit-activation-{id}.json"))
                .exists()
        );
    }

    let ordinary_draft_id = "WI-SCOPE-ORDINARY-DRAFT";
    cockpit_repository::scaffold_work_item(&ordinary_draft, ordinary_draft_id, "implementation")
        .unwrap();
    let ordinary_draft_options = WorkItemStartOptions {
        deliverable: None,
        task_authorization: None,
        ..protected.clone()
    };
    let activated = start_work_item_with_synced_scope(
        &ordinary_draft,
        &declaration(ordinary_draft_id, &ordinary_draft_options),
        &runtime,
        &policy,
    )
    .unwrap();
    assert_eq!(activated.state, "implementation_active");

    let absent = start_work_item_with_options_and_runtime(
        &denied,
        denied_id,
        "protected",
        "test",
        &scope,
        &protected,
        &runtime,
    )
    .unwrap_err();
    assert!(
        absent
            .to_string()
            .contains("protected_scope_policy_unavailable"),
        "{absent}"
    );
    assert!(!contract(&denied, denied_id).exists());

    let deny_digest = publish_restriction(&primary, &remote, "deny");
    policy.refresh().unwrap();
    let stale_host = start_work_item_with_synced_scope(
        &denied,
        &declaration("WI-SCOPE-STALE-HOST", &protected),
        &runtime,
        &policy,
    )
    .expect_err("new remote rule does not adopt unverified host authority");
    assert!(
        stale_host
            .to_string()
            .contains("protected_scope_policy_unavailable"),
        "{stale_host}"
    );
    assert!(!contract(&denied, "WI-SCOPE-STALE-HOST").exists());
    host.set_state(
        ObjectRuleEnrollmentState::Current(deny_digest.clone()),
        Some(deny_digest),
    );

    let denied_before = active_bytes(&denied);
    let existing_before = active_bytes(&existing);
    let blocked = start_work_item_with_synced_scope(
        &denied,
        &declaration(denied_id, &protected),
        &runtime,
        &policy,
    )
    .unwrap_err();
    assert!(
        blocked
            .to_string()
            .contains("protected_scope_project_rule_denied"),
        "{blocked}"
    );
    assert!(!contract(&denied, denied_id).exists());

    let old_path = contract(&existing, existing_id);
    let old_bytes = fs::read(&old_path).unwrap();
    let preflight =
        preflight_work_item_with_synced_scope(&existing, &old_path, &runtime, &policy).unwrap_err();
    assert!(
        preflight
            .to_string()
            .contains("protected_scope_project_rule_denied"),
        "{preflight}"
    );
    let previous: Value = serde_json::from_slice(&old_bytes).unwrap();
    let request: ContractAmendmentRequest = serde_json::from_value(json!({
        "schemaVersion": 1,
        "changeId": "scope-shrink-fixture",
        "expectedContractDigest": cockpit_protocol::digest_json(&previous).unwrap(),
        "reason": "test actual protected scope change after synchronized rule update",
        "changes": [{"path": "/scope", "operation": "replace", "value": ["docs/guide.md"]}]
    }))
    .unwrap();
    let amendment = apply_work_item_contract_amendment_with_synced_scope(
        &existing,
        existing_id,
        &request,
        &runtime,
        &policy,
    )
    .unwrap_err();
    assert!(
        amendment
            .to_string()
            .contains("protected_scope_project_rule_denied"),
        "{amendment}"
    );
    assert_eq!(fs::read(&old_path).unwrap(), old_bytes);
    assert_eq!(active_bytes(&existing), existing_before);
    assert_eq!(active_bytes(&denied), denied_before);

    let review_digest = publish_restriction(&primary, &remote, "require_review");
    host.set_state(
        ObjectRuleEnrollmentState::Current(review_digest.clone()),
        Some(review_digest),
    );
    policy.refresh().unwrap();
    start_work_item_with_synced_scope(
        &denied,
        &declaration(denied_id, &protected),
        &runtime,
        &policy,
    )
    .unwrap();
    let review_before = active_bytes(&denied);
    let review = preflight_work_item_with_synced_scope(
        &denied,
        &contract(&denied, denied_id),
        &runtime,
        &policy,
    )
    .unwrap_err();
    assert!(
        review
            .to_string()
            .contains("protected_scope_project_review_required"),
        "{review}"
    );
    assert_eq!(active_bytes(&denied), review_before);

    let ordinary_options = WorkItemStartOptions {
        deliverable: None,
        task_authorization: None,
        ..protected.clone()
    };
    start_work_item_with_synced_scope(
        &ordinary,
        &declaration(ordinary_id, &ordinary_options),
        &runtime,
        &policy,
    )
    .unwrap();
    let result = preflight_work_item_with_synced_scope(
        &ordinary,
        &contract(&ordinary, ordinary_id),
        &runtime,
        &policy,
    )
    .unwrap();
    assert!(
        !result
            .decision
            .blockers
            .iter()
            .any(|item| item.contains("protected_scope_"))
    );

    let after_missing = linked(&primary, dir.path(), "scope-rule-lost");
    checkout::git_in_bound_receiver(
        &primary,
        &remote,
        &["rm", "--cached", "--", ".ai/governance/rules.toml"],
    );
    checkout::git_in_bound_receiver(
        &primary,
        &remote,
        &["commit", "-qm", "synthetic loss of enrolled rule"],
    );
    host.set_state(ObjectRuleEnrollmentState::PreviouslyEnrolledMissing, None);
    let fresh = ConfiguredObjectPolicySession::synchronize(&primary, &repo)
        .unwrap()
        .with_scope_authority(host.clone());
    let raw_missing = start_work_item_with_synced_scope(
        &after_missing,
        &declaration("WI-SCOPE-RULE-LOST", &protected),
        &runtime,
        &fresh,
    )
    .expect_err("previously enrolled rule disappearance is not first-ever enrollment");
    assert!(
        raw_missing
            .to_string()
            .contains("protected_scope_policy_unavailable"),
        "{raw_missing}"
    );
    assert!(!contract(&after_missing, "WI-SCOPE-RULE-LOST").exists());
    start_work_item_with_synced_scope(
        &after_missing,
        &declaration("WI-SCOPE-ORDINARY-AFTER-LOSS", &ordinary_options),
        &runtime,
        &fresh,
    )
    .unwrap();
}

fn publish_restriction(primary: &Path, remote: &Path, restriction: &str) -> Digest {
    let rules_path = ".ai/governance/rules.toml";
    let file = primary.join(rules_path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let bytes = format!(
        "schema_version = 1\n[[rules]]\nid = 'restrict-project-publish'\neffect = 'publish'\ntarget = 'repository-revision'\ndestination = 'configured-branch'\nrestriction = '{restriction}'\n"
    );
    let digest = Digest::sha256_bytes(bytes.as_bytes());
    fs::write(&file, bytes).unwrap();
    checkout::git_in_bound_receiver(primary, remote, &["read-tree", "HEAD"]);
    checkout::git_in_bound_receiver(primary, remote, &["add", "-f", "--", rules_path]);
    checkout::git_in_bound_receiver(
        primary,
        remote,
        &[
            "commit",
            "-qm",
            "synthetic synchronized project restriction",
        ],
    );
    digest
}
