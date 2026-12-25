use cockpit_core::DecisionState;
use cockpit_git::GitRepository;
use cockpit_repository::{
    WorkItemStartOptions, attach, checkpoint_work_item, preflight_work_item, scaffold_work_item,
    snapshot_digest, start_work_item_with_options,
};
use std::{fs, process::Command};

fn assert_human_decision_request_is_complete(request: &cockpit_core::HumanDecisionRequest) {
    assert!(!request.what_happened.is_empty(), "what_happened is empty");
    assert!(
        !request.why_it_matters.is_empty(),
        "why_it_matters is empty"
    );
    assert!(!request.question.is_empty(), "question is empty");
    assert!(
        !request.resume_condition.is_empty(),
        "resume_condition is empty"
    );
    assert!(!request.options.is_empty(), "options is empty");
    assert!(
        !request.recommended_option.is_empty(),
        "recommended_option is empty"
    );
    assert!(
        !request.recommendation_reason.is_empty(),
        "recommendation_reason is empty"
    );
    assert!(
        request
            .options
            .iter()
            .any(|option| option.id == request.recommended_option),
        "recommended_option {:?} does not name one of the offered options",
        request.recommended_option
    );
    for option in &request.options {
        assert!(!option.id.is_empty(), "option id is empty");
        assert!(
            !option.label.is_empty(),
            "option {:?} label is empty",
            option.id
        );
        assert!(
            !option.effect.is_empty(),
            "option {:?} effect is empty",
            option.id
        );
    }
}

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    attach(directory.path()).expect("attach");
    directory
}

fn repository_snapshot_digest(path: &std::path::Path) -> cockpit_core::Digest {
    let snapshot = GitRepository::discover(path)
        .expect("discover")
        .snapshot()
        .expect("snapshot");
    snapshot_digest(&snapshot).expect("snapshot digest")
}

fn commit(path: &std::path::Path, message: &str) {
    assert!(
        Command::new("git")
            .args(["-C", path.to_str().expect("path"), "add", "."])
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-C",
                path.to_str().expect("path"),
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                message,
            ])
            .status()
            .expect("git commit")
            .success()
    );
}

#[test]
fn snapshot_digest_ignores_governance_only_commits_but_tracks_source_commits() {
    let directory = tempfile::tempdir().expect("tempdir");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(directory.path())
        .status()
        .expect("git init");
    fs::create_dir_all(directory.path().join(".ai")).expect("ai directory");
    fs::write(
        directory.path().join("src.rs"),
        "pub fn value() -> u8 { 1 }\n",
    )
    .expect("source");
    fs::write(
        directory.path().join(".ai/fact.json"),
        "{\"state\":\"one\"}\n",
    )
    .expect("fact");
    commit(directory.path(), "source and initial governance");
    let source = repository_snapshot_digest(directory.path());

    fs::write(
        directory.path().join(".ai/fact.json"),
        "{\"state\":\"two\"}\n",
    )
    .expect("updated fact");
    assert_eq!(source, repository_snapshot_digest(directory.path()));
    commit(directory.path(), "governance receipt");
    assert_eq!(source, repository_snapshot_digest(directory.path()));

    assert!(
        Command::new("git")
            .args([
                "-C",
                directory.path().to_str().expect("path"),
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "empty commit",
            ])
            .status()
            .expect("empty git commit")
            .success()
    );
    assert_eq!(source, repository_snapshot_digest(directory.path()));

    fs::write(
        directory.path().join("src.rs"),
        "pub fn value() -> u8 { 2 }\n",
    )
    .expect("updated source");
    commit(directory.path(), "source change");
    assert_ne!(source, repository_snapshot_digest(directory.path()));
}

#[test]
fn explicit_start_verification_overrides_only_the_observed_default() {
    let directory = repository();
    fs::write(
        directory.path().join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
    )
    .expect("Cargo manifest");
    fs::write(directory.path().join("Cargo.lock"), "# fixture\n").expect("Cargo lock");
    commit(directory.path(), "add Cargo verification fixture");
    let options = WorkItemStartOptions {
        authority: "authorized".into(),
        verification_commands: vec!["python3 docs-check.py".into()],
        ..Default::default()
    };
    start_work_item_with_options(
        directory.path(),
        "WI-EXPLICIT-VERIFY",
        "declare bounded verification",
        "avoid an unrelated Cargo test",
        &["docs/**".into()],
        &options,
    )
    .expect("start");
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-EXPLICIT-VERIFY.contract.json"),
        )
        .expect("contract"),
    )
    .expect("contract JSON");
    assert_eq!(
        contract["verification"],
        serde_json::json!(["python3 docs-check.py"])
    );

    let default_directory = repository();
    fs::write(
        default_directory.path().join("Cargo.toml"),
        "[package]\nname = \"default-fixture\"\nversion = \"0.1.0\"\n",
    )
    .expect("Cargo manifest");
    fs::write(default_directory.path().join("Cargo.lock"), "# fixture\n").expect("Cargo lock");
    commit(
        default_directory.path(),
        "add default Cargo verification fixture",
    );
    start_work_item_with_options(
        default_directory.path(),
        "WI-DEFAULT-VERIFY",
        "use observed default",
        "retain Cargo verification",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start default");
    let default_contract: serde_json::Value = serde_json::from_slice(
        &fs::read(
            default_directory
                .path()
                .join(".ai/work-items/active/WI-DEFAULT-VERIFY.contract.json"),
        )
        .expect("default contract"),
    )
    .expect("default contract JSON");
    assert_eq!(
        default_contract["verification"],
        serde_json::json!(["cargo test --locked --workspace"])
    );
}

fn set_operation(path: &std::path::Path, work_item_id: &str, operation: &str) {
    let contract_path = path
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract")).expect("contract");
    contract["operation"] = serde_json::json!(operation);
    fs::write(
        contract_path,
        serde_json::to_vec_pretty(&contract).expect("encode contract"),
    )
    .expect("write operation");
}

fn write_capabilities(path: &std::path::Path, mappings: serde_json::Value) {
    let project = path.join(".ai/project");
    fs::create_dir_all(&project).expect("project directory");
    let value = serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": cockpit_repository::repository_id(path),
        "repositorySnapshotDigest": repository_snapshot_digest(path),
        "capabilities": ["documentation", "ai_governance"],
        "nonCapabilities": ["physical_operation"],
        "criticalDomains": ["release"],
        "operationMappings": mappings
    });
    fs::write(
        project.join("capabilities.json"),
        serde_json::to_vec_pretty(&value).expect("encode capabilities"),
    )
    .expect("write capabilities");
}

#[test]
fn scaffold_preflight_is_not_ready_and_records_human_review_requirements() {
    let directory = repository();
    commit(directory.path(), "Record attached fixture baseline");
    let receipt =
        scaffold_work_item(directory.path(), "WI-CONTRACT-SCAFFOLD", "code").expect("scaffold");
    let decision = preflight_work_item(
        directory.path(),
        &directory.path().join(&receipt.contract_path),
    )
    .expect("preflight scaffold");

    assert_eq!(decision.state, DecisionState::Yellow);
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    let request = decision
        .human_decision_request
        .as_ref()
        .expect("structured human decision request");
    assert_eq!(request.status, "needs_human_confirmation");
    assert!(!request.question.is_empty());
    assert!(!request.resume_condition.is_empty());
    assert_human_decision_request_is_complete(request);
    for unknown in [
        "contract_intent_missing",
        "contract_scope_missing",
        "contract_acceptance_missing",
        "human_authority_missing",
    ] {
        assert!(
            decision.unknowns.iter().any(|item| item == unknown),
            "missing {unknown}"
        );
    }
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-CONTRACT-SCAFFOLD.summary.json"),
        )
        .expect("summary"),
    )
    .expect("summary json");
    assert_eq!(summary["preflightState"], "yellow");
    assert!(summary["preflightDecisionDigest"].is_string());
    assert!(checkpoint_work_item(directory.path(), "WI-CONTRACT-SCAFFOLD").is_err());
}

#[test]
fn high_risk_scenario_coverage_stops_at_preflight_for_human_review() {
    let directory = repository();
    commit(directory.path(), "Record attached fixture baseline");
    start_work_item_with_options(
        directory.path(),
        "WI-SCENARIO-PREFLIGHT",
        "review high risk scenario",
        "require explicit scenario evidence",
        &["crates/**".into()],
        &WorkItemStartOptions {
            risk: "high".into(),
            authority: "authorized".into(),
            out_of_scope: vec!["target/**".into()],
            acceptance_criteria: vec!["scenario gate".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let decision = preflight_work_item(
        directory.path(),
        &directory
            .path()
            .join(".ai/work-items/active/WI-SCENARIO-PREFLIGHT.contract.json"),
    )
    .expect("preflight");
    assert_eq!(decision.state, DecisionState::Yellow);
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    assert!(
        decision
            .unknowns
            .iter()
            .any(|unknown| unknown == "scenario_coverage_required_for_high_risk")
    );
    let request = decision
        .human_decision_request
        .as_ref()
        .expect("structured human decision request");
    assert_human_decision_request_is_complete(request);
    assert!(checkpoint_work_item(directory.path(), "WI-SCENARIO-PREFLIGHT").is_err());
}

#[test]
fn duplicate_or_unknown_contract_json_fails_before_governance_evaluation() {
    let directory = repository();
    let receipt =
        scaffold_work_item(directory.path(), "WI-CONTRACT-STRICT", "code").expect("scaffold");
    let path = directory.path().join(&receipt.contract_path);
    let original = fs::read_to_string(&path).expect("contract");

    let mut unknown: serde_json::Value = serde_json::from_str(&original).expect("json");
    unknown["untrustedInstruction"] = serde_json::json!("must not be accepted");
    fs::write(&path, serde_json::to_vec_pretty(&unknown).expect("encode")).expect("write");
    let error = preflight_work_item(directory.path(), &path).expect_err("unknown field fails");
    assert!(error.to_string().contains("unknown field"));

    fs::write(
        &path,
        format!(
            "{{\"protocolVersion\":1,\"protocolVersion\":1,{}}}",
            &original[1..]
        ),
    )
    .expect("duplicate write");
    let error = preflight_work_item(directory.path(), &path).expect_err("duplicate fails");
    assert!(error.to_string().contains("duplicate JSON object key"));
}

#[test]
fn explicit_operation_uses_only_a_valid_repository_mapping() {
    let directory = repository();
    let documentation_policy = directory
        .path()
        .join(".ai/project/documentation-policy.json");
    fs::create_dir_all(
        documentation_policy
            .parent()
            .expect("documentation policy parent"),
    )
    .expect("create documentation policy directory");
    fs::write(
        &documentation_policy,
        serde_json::to_vec_pretty(&serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": cockpit_repository::repository_id(directory.path()).to_string(),
            "defaultProjection": "derived",
            "requiredModes": [],
            "requiredOperations": [],
            "preserveExistingRegistrations": false
        }))
        .expect("encode documentation policy"),
    )
    .expect("write documentation policy");
    commit(
        directory.path(),
        "Record attached fixture and documentation policy",
    );
    start_work_item_with_options(
        directory.path(),
        "WI-CAPABILITY-MAPPED",
        "documentation change",
        "update docs",
        &["docs/guides/overview.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["docs check".into()],
            ..Default::default()
        },
    )
    .expect("start");
    set_operation(
        directory.path(),
        "WI-CAPABILITY-MAPPED",
        "documentation.modify",
    );
    write_capabilities(
        directory.path(),
        serde_json::json!({"documentation.modify": ["documentation"]}),
    );
    let decision = preflight_work_item(
        directory.path(),
        &directory
            .path()
            .join(".ai/work-items/active/WI-CAPABILITY-MAPPED.contract.json"),
    )
    .expect("preflight");
    assert!(
        !decision
            .unknowns
            .iter()
            .any(|unknown| unknown.starts_with("project_capability_mapping_"))
    );
    assert_ne!(decision.state, DecisionState::Red, "{decision:#?}");
}

#[test]
fn missing_or_insufficient_operation_mapping_requires_review() {
    for (operation, mappings, expected) in [
        (
            "release.publish",
            serde_json::json!({"documentation.modify": ["documentation"]}),
            "project_capability_mapping_missing",
        ),
        (
            "release.publish",
            serde_json::json!({"release.publish": ["unlisted"]}),
            "project_capability_mapping_insufficient",
        ),
        (
            "release.publish",
            serde_json::json!({"release.publish": ["physical_operation"]}),
            "project_capability_mapping_conflict",
        ),
    ] {
        let directory = repository();
        start_work_item_with_options(
            directory.path(),
            "WI-CAPABILITY-MAPPING",
            "release text",
            "release change",
            &["docs/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["release check".into()],
                ..Default::default()
            },
        )
        .expect("start");
        set_operation(directory.path(), "WI-CAPABILITY-MAPPING", operation);
        write_capabilities(directory.path(), mappings);
        let decision = preflight_work_item(
            directory.path(),
            &directory
                .path()
                .join(".ai/work-items/active/WI-CAPABILITY-MAPPING.contract.json"),
        )
        .expect("preflight");
        assert!(decision.unknowns.iter().any(|unknown| unknown == expected));
        assert_ne!(decision.state, DecisionState::Green);
    }
}

#[test]
fn intent_cannot_satisfy_a_missing_mapping_and_legacy_contracts_remain_compatible() {
    let directory = repository();
    start_work_item_with_options(
        directory.path(),
        "WI-CAPABILITY-MISSING",
        "documentation.modify",
        "the prose must not authorize the operation",
        &["docs/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["docs check".into()],
            ..Default::default()
        },
    )
    .expect("start");
    set_operation(
        directory.path(),
        "WI-CAPABILITY-MISSING",
        "documentation.modify",
    );
    let decision = preflight_work_item(
        directory.path(),
        &directory
            .path()
            .join(".ai/work-items/active/WI-CAPABILITY-MISSING.contract.json"),
    )
    .expect("preflight");
    assert!(
        decision
            .unknowns
            .iter()
            .any(|unknown| unknown == "project_capabilities_missing")
    );
    assert!(
        decision
            .unknowns
            .iter()
            .any(|unknown| unknown == "project_capability_mapping_unknown")
    );
    assert_ne!(decision.state, DecisionState::Green);

    let legacy = repository();
    start_work_item_with_options(
        legacy.path(),
        "WI-LEGACY-NO-OPERATION",
        "intent prose",
        "legacy contract",
        &["docs/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["legacy check".into()],
            ..Default::default()
        },
    )
    .expect("legacy start");
    let legacy_decision = preflight_work_item(
        legacy.path(),
        &legacy
            .path()
            .join(".ai/work-items/active/WI-LEGACY-NO-OPERATION.contract.json"),
    )
    .expect("legacy preflight");
    assert!(
        !legacy_decision
            .unknowns
            .iter()
            .any(|unknown| unknown.starts_with("project_"))
    );
}
