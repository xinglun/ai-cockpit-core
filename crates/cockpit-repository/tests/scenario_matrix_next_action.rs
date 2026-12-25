use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{ResourceFinalizationContext, RuntimeContext};
use cockpit_repository::{
    WorkItemStartOptions, attach, checkpoint_work_item, finish_work_item,
    plan_resource_finalization, preflight_work_item, preflight_work_item_with_runtime_report,
    record_verification, require_current_action_admission, require_verification_preconditions,
    scaffold_work_item, start_work_item_with_options, work_item_status_snapshot_with_runtime,
};
use serde_json::Value;
use std::{fs, process::Command};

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
    let baseline = Command::new("git")
        .args([
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
            "--allow-empty",
            "--quiet",
            "-m",
            "fixture baseline",
        ])
        .current_dir(directory.path())
        .output()
        .expect("create fixture baseline");
    assert!(
        baseline.status.success(),
        "fixture baseline failed: {}",
        String::from_utf8_lossy(&baseline.stderr)
    );
    attach(directory.path()).expect("attach");
    directory
}

fn commit_fixture_paths(root: &std::path::Path, paths: &[&str]) {
    let mut add = Command::new("git");
    add.args(["add", "--"]).args(paths);
    let added = add
        .current_dir(root)
        .status()
        .expect("stage source snapshot");
    assert!(added.success(), "stage source snapshot");

    let committed = Command::new("git")
        .args([
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "fixture source snapshot",
        ])
        .current_dir(root)
        .status()
        .expect("commit source snapshot");
    assert!(committed.success(), "commit source snapshot");
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "0.1.0".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"scenario-runtime"),
    }
}

fn contract(path: &std::path::Path, id: &str) -> std::path::PathBuf {
    path.join(".ai/work-items/active")
        .join(format!("{id}.contract.json"))
}

fn state_message(error: cockpit_repository::ObserverError) -> String {
    match error {
        cockpit_repository::ObserverError::State { message, .. } => message,
        other => panic!("expected ObserverError::State, got {other:?}"),
    }
}

fn assert_checkpointed_preflight_recovery(
    id: &str,
    stale_contract: bool,
    stale_yellow_without_decision: bool,
    stale_red_preflight: bool,
) {
    let directory = repository();
    start_work_item_with_options(
        directory.path(),
        id,
        "recover stale preflight admission",
        "keep verification gated on the current preflight",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: Vec::new(),
            ..Default::default()
        },
    )
    .expect("start");
    let contract_path = contract(directory.path(), id);
    preflight_work_item(directory.path(), &contract_path).expect("initial preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");

    if stale_yellow_without_decision || stale_red_preflight {
        let summary_path = contract_path.with_file_name(format!("{id}.summary.json"));
        let mut summary: Value =
            serde_json::from_slice(&fs::read(&summary_path).expect("read Summary"))
                .expect("Summary JSON");
        if stale_yellow_without_decision {
            summary["preflightState"] = serde_json::json!("yellow");
            summary
                .as_object_mut()
                .expect("Summary object")
                .remove("decisionEvidence");
        }
        if stale_red_preflight {
            summary["preflightState"] = serde_json::json!("red");
        }
        fs::write(
            &summary_path,
            serde_json::to_vec_pretty(&summary).expect("serialize Summary"),
        )
        .expect("write legacy yellow Summary fixture");
    }

    if stale_contract {
        let mut value: Value =
            serde_json::from_slice(&fs::read(&contract_path).expect("read Contract"))
                .expect("parse Contract");
        value["goal"] = serde_json::json!("Contract changed after the prior preflight");
        fs::write(
            &contract_path,
            serde_json::to_vec_pretty(&value).expect("serialize Contract"),
        )
        .expect("write changed Contract");
    } else {
        fs::create_dir_all(directory.path().join("src")).expect("create source directory");
        fs::write(directory.path().join("src/lib.rs"), "// snapshot changed\n")
            .expect("change source snapshot");
        commit_fixture_paths(directory.path(), &["src/lib.rs"]);
    }

    let stale = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime())
        .expect("stale-preflight status");
    assert!(
        stale.safe_actions.contains(&"run_preflight".into()),
        "stale preflight must expose its executable recovery: {stale:?}"
    );
    assert!(
        !stale.safe_actions.contains(&"run_verification".into()),
        "verification must remain withheld until preflight is refreshed: {stale:?}"
    );
    assert!(
        !stale.human_decision_required,
        "a stale yellow preflight must expose its refresh without becoming a new start-confirmation gate: {stale:?}"
    );
    assert_eq!(
        stale
            .action_explanation
            .as_ref()
            .and_then(|explanation| explanation.recommended_action.as_deref()),
        Some("run_preflight")
    );
    require_current_action_admission(directory.path(), id, "run_preflight", &runtime())
        .expect("the same fresh admission must authorize the stale-preflight refresh");

    preflight_work_item(directory.path(), &contract_path).expect("refresh preflight");
    let refreshed = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime())
        .expect("refreshed status");
    assert!(
        refreshed.safe_actions.contains(&"run_verification".into()),
        "a current preflight must restore the verification action: {refreshed:?}"
    );
    assert!(
        !refreshed.safe_actions.contains(&"run_preflight".into()),
        "a current preflight must not keep recommending itself: {refreshed:?}"
    );
}

#[test]
fn runtime_bound_preflight_rejects_when_fresh_admission_allows_verification_only() {
    let directory = repository();
    let id = "WI-PREFLIGHT-ADMISSION-RECHECK";
    start_work_item_with_options(
        directory.path(),
        id,
        "recheck preflight admission under lock",
        "reject a preflight after Runtime has advanced to verification",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: Vec::new(),
            ..Default::default()
        },
    )
    .expect("start");
    let contract_path = contract(directory.path(), id);
    let runtime = runtime();
    preflight_work_item_with_runtime_report(directory.path(), &contract_path, &runtime)
        .expect("initial admitted preflight");
    cockpit_repository::checkpoint_work_item(directory.path(), id).expect("checkpoint");

    let status = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime)
        .expect("fresh status");
    assert!(status.safe_actions.contains(&"run_verification".into()));
    assert!(!status.safe_actions.contains(&"run_preflight".into()));

    let error = preflight_work_item_with_runtime_report(directory.path(), &contract_path, &runtime)
        .expect_err("fresh Runtime admission must reject a redundant preflight");
    let message = state_message(error);
    assert!(
        message.contains("current action admission rejected"),
        "{message}"
    );
    assert!(message.contains("run_preflight"), "{message}");
}

fn scenario_matrix() -> Value {
    let matrix_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/reference/collaboration-scenario-matrix.json"
    );
    serde_json::from_slice(&fs::read(matrix_path).expect("read scenario matrix"))
        .expect("scenario matrix JSON")
}

fn expected_key_message(id: &str) -> String {
    scenario_matrix()["scenarios"]
        .as_array()
        .expect("scenarios array")
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("{id} missing from collaboration-scenario-matrix.json"))["expected"]["keyMessage"]
        .as_str()
        .unwrap_or_else(|| panic!("{id} expected.keyMessage is not a string"))
        .to_owned()
}

fn scenario_entry<'a>(matrix: &'a Value, id: &str) -> &'a Value {
    matrix["scenarios"]
        .as_array()
        .expect("scenarios array")
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("{id} missing from collaboration-scenario-matrix.json"))
}

fn next_action_matches(scenario: &Value, actual: &str) -> Result<(), String> {
    let id = scenario["id"].as_str().unwrap_or("unknown scenario");
    let expected = scenario["expectedAction"]["messageContains"]
        .as_str()
        .ok_or_else(|| format!("{id} expectedAction.messageContains is not a string"))?;
    if actual.contains(expected) {
        Ok(())
    } else {
        Err(format!(
            "{id} expected next action to contain {expected:?}, got {actual:?}"
        ))
    }
}

fn assert_next_action_matches(scenario: &Value, actual: &str) {
    next_action_matches(scenario, actual).unwrap_or_else(|error| panic!("{error}"));
}

fn required_field<'a>(object: &'a Value, key: &str, label: &str) -> &'a Value {
    object
        .as_object()
        .unwrap_or_else(|| panic!("{label} must be an object"))
        .get(key)
        .unwrap_or_else(|| panic!("{label}.{key} is required"))
}

fn non_empty_string<'a>(value: &'a Value, label: &str) -> &'a str {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| panic!("{label} must be a non-empty string"))
}

fn non_empty_string_array(value: &Value, label: &str) {
    let values = value
        .as_array()
        .unwrap_or_else(|| panic!("{label} must be an array"));
    assert!(!values.is_empty(), "{label} must not be empty");
    for (index, value) in values.iter().enumerate() {
        non_empty_string(value, &format!("{label}[{index}]"));
    }
}

fn assert_required_scenario_shape(scenario: &Value) {
    let id = non_empty_string(&scenario["id"], "scenario.id");
    assert_eq!(scenario["sourceType"], "observed", "{id} must be observed");

    let input_facts = required_field(scenario, "inputFacts", id);
    for key in ["lifecycleState", "operation"] {
        non_empty_string(
            required_field(input_facts, key, "inputFacts"),
            &format!("{id}.inputFacts.{key}"),
        );
    }

    let expected_state = required_field(scenario, "expectedState", id);
    non_empty_string(
        required_field(expected_state, "result", "expectedState"),
        &format!("{id}.expectedState.result"),
    );
    non_empty_string(
        required_field(expected_state, "lifecycleState", "expectedState"),
        &format!("{id}.expectedState.lifecycleState"),
    );
    let decision_state = required_field(expected_state, "decisionState", "expectedState");
    assert!(
        decision_state.is_null()
            || decision_state
                .as_str()
                .is_some_and(|value| !value.trim().is_empty()),
        "{id}.expectedState.decisionState must be null or a non-empty string"
    );

    let blockers = required_field(scenario, "expectedBlockers", id)
        .as_array()
        .unwrap_or_else(|| panic!("{id}.expectedBlockers must be an array"));
    assert!(
        !blockers.is_empty(),
        "{id}.expectedBlockers must not be empty"
    );
    for (index, blocker) in blockers.iter().enumerate() {
        let label = format!("{id}.expectedBlockers[{index}]");
        for key in ["code", "severity", "evidence"] {
            non_empty_string(
                required_field(blocker, key, &label),
                &format!("{label}.{key}"),
            );
        }
    }

    let action = required_field(scenario, "expectedAction", id);
    for key in ["kind", "command", "messageContains"] {
        non_empty_string(
            required_field(action, key, "expectedAction"),
            &format!("{id}.expectedAction.{key}"),
        );
    }
    for key in ["mutatesRepository", "requiresHumanDecision"] {
        assert!(
            required_field(action, key, "expectedAction").is_boolean(),
            "{id}.expectedAction.{key} must be boolean"
        );
    }

    non_empty_string_array(
        required_field(scenario, "forbiddenInferences", id),
        &format!("{id}.forbiddenInferences"),
    );

    let verification_plan = required_field(scenario, "verificationPlan", id);
    for key in ["fixture", "exercise", "productionEntryPoint"] {
        non_empty_string(
            required_field(verification_plan, key, "verificationPlan"),
            &format!("{id}.verificationPlan.{key}"),
        );
    }
    for key in ["setupSteps", "assertions"] {
        non_empty_string_array(
            required_field(verification_plan, key, "verificationPlan"),
            &format!("{id}.verificationPlan.{key}"),
        );
    }
    assert!(
        required_field(verification_plan, "noOutcomeProjection", "verificationPlan")
            .as_bool()
            .is_some_and(|value| value),
        "{id}.verificationPlan.noOutcomeProjection must be true"
    );

    assert_eq!(
        scenario["expected"]["result"], scenario["expectedState"]["result"],
        "{id} structured expectedState.result must preserve legacy expected.result"
    );
    assert_eq!(
        scenario["expected"]["keyMessage"], scenario["expectedAction"]["messageContains"],
        "{id} live action expectation must preserve legacy expected.keyMessage"
    );
}

fn repository_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn scn_001_checkpoint_before_start_matches_scenario_matrix_key_message() {
    let directory = repository();
    scaffold_work_item(directory.path(), "WI-SCN-001", "code").expect("scaffold");

    let error =
        checkpoint_work_item(directory.path(), "WI-SCN-001").expect_err("checkpoint must reject");
    let message = state_message(error);
    let matrix = scenario_matrix();
    assert_next_action_matches(scenario_entry(&matrix, "SCN-001"), &message);
    assert_eq!(
        message,
        expected_key_message("SCN-001"),
        "next-action text must match docs/reference/collaboration-scenario-matrix.json SCN-001 expected.keyMessage exactly"
    );
}

#[test]
fn scn_002_start_rejects_pre_existing_changes_matches_scenario_matrix_key_message() {
    let directory = repository();
    fs::write(directory.path().join("src-under-review.txt"), b"draft\n").expect("write draft");

    let error = start_work_item_with_options(
        directory.path(),
        "WI-SCN-002",
        "invariant 7 coverage",
        "verify next-action text for pre-existing changes",
        &[".ai/**".into(), "src-under-review.txt".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            out_of_scope: vec!["target/**".into()],
            acceptance_criteria: vec!["start remains rejected until the worktree is clean".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect_err("start must reject a dirty worktree");
    let message = state_message(error);
    let matrix = scenario_matrix();
    assert_next_action_matches(scenario_entry(&matrix, "SCN-002"), &message);
    assert!(
        message.contains(&expected_key_message("SCN-002")),
        "next-action text must match docs/reference/collaboration-scenario-matrix.json SCN-002 expected.keyMessage substring, got {message:?}"
    );
    assert!(
        message.contains("src-under-review.txt"),
        "next-action text must name the offending path so recovery (stash, start, restore) is actionable, got {message:?}"
    );
}

#[test]
fn scn_016_finish_before_finalize_plan_matches_scenario_matrix_key_message() {
    let directory = repository();
    let id = "WI-SCN-016";
    start_work_item_with_options(
        directory.path(),
        id,
        "invariant 7 coverage",
        "verify next-action text for finish before finalize-plan",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            out_of_scope: vec!["target/**".into()],
            acceptance_criteria: vec!["finish stays rejected until finalize-plan runs".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "unknown".into(),
            base_remote: "unknown".into(),
            provider: "unknown".into(),
            pull_request: "unknown".into(),
        },
    )
    .expect("explicit provisional resource context");
    preflight_work_item(directory.path(), &contract(directory.path(), id)).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let error = finish_work_item(directory.path(), id).expect_err("finish must reject");
    let message = state_message(error);
    let matrix = scenario_matrix();
    assert_next_action_matches(scenario_entry(&matrix, "SCN-016"), &message);
    assert_eq!(
        message,
        expected_key_message("SCN-016"),
        "next-action text must match docs/reference/collaboration-scenario-matrix.json SCN-016 expected.keyMessage exactly"
    );
}

#[test]
fn stale_query_is_not_an_execution_authorization() {
    let directory = repository();
    let id = "WI-STALE-ACTION-QUERY";
    start_work_item_with_options(
        directory.path(),
        id,
        "fresh action admission",
        "reject an action from an older status projection",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    let before = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime())
        .expect("initial status");
    assert!(before.safe_actions.contains(&"run_preflight".into()));

    preflight_work_item(directory.path(), &contract(directory.path(), id)).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");

    let error = require_current_action_admission(directory.path(), id, "run_preflight", &runtime())
        .expect_err("old query must not authorize a changed lifecycle state");
    let message = state_message(error);
    assert!(message.contains("run_preflight"));
    assert!(message.contains("admission"));
    let after = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime())
        .expect("fresh status");
    assert_ne!(
        before
            .action_explanation
            .as_ref()
            .expect("initial explanation")
            .admission_digest,
        after
            .action_explanation
            .as_ref()
            .expect("fresh explanation")
            .admission_digest
    );
}

#[test]
fn verification_query_and_execution_share_snapshot_and_evidence_admission() {
    let directory = repository();
    let id = "WI-ACTION-VERIFICATION-SHARED-GATES";
    start_work_item_with_options(
        directory.path(),
        id,
        "share verification admission gates",
        "do not recommend verification after snapshot drift or missing evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: Vec::new(),
            ..Default::default()
        },
    )
    .expect("start");
    let contract_path = contract(directory.path(), id);
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    let before = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime())
        .expect("pre-drift status");
    assert!(before.safe_actions.contains(&"run_verification".into()));

    fs::create_dir_all(directory.path().join("src")).expect("source directory");
    fs::write(directory.path().join("src/lib.rs"), "// snapshot drift\n").expect("source mutation");
    commit_fixture_paths(directory.path(), &["src/lib.rs"]);
    let changed_snapshot = GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("changed snapshot");
    let after = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime())
        .expect("post-drift status");
    assert!(
        !after.safe_actions.contains(&"run_verification".into()),
        "query must not admit verification when its execution preconditions are stale: {after:?}"
    );
    let query_error =
        require_current_action_admission(directory.path(), id, "run_verification", &runtime())
            .expect_err("the execution admission must agree with the query");
    let rejected = query_error.to_string();
    let explanation = after
        .action_explanation
        .as_ref()
        .expect("current status action explanation");
    assert!(rejected.contains("run_verification"));
    assert!(rejected.contains(explanation.admission_digest.as_str()));
    assert!(rejected.contains(&format!("blockers={:?}", after.blockers)));
    assert!(rejected.contains(&format!("nextAction={:?}", explanation.recommended_action)));
    let execution_error =
        require_verification_preconditions(directory.path(), id, &runtime(), &changed_snapshot)
            .expect_err("stale verification must stop before process start");
    let execution_rejected = execution_error.to_string();
    assert!(execution_rejected.contains("current repository snapshot"));
    assert!(execution_rejected.contains(explanation.admission_digest.as_str()));
    assert!(execution_rejected.contains(&format!("blockers={:?}", after.blockers)));
    assert!(
        execution_rejected.contains(&format!("nextAction={:?}", explanation.recommended_action))
    );

    let evidence_directory = repository();
    let evidence_id = "WI-ACTION-EVIDENCE-SHARED-GATES";
    start_work_item_with_options(
        evidence_directory.path(),
        evidence_id,
        "share evidence admission gates",
        "do not recommend verification without the required evidence class",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: Vec::new(),
            required_evidence_classes: vec!["custom:measurement".into()],
            ..Default::default()
        },
    )
    .expect("start evidence work item");
    let evidence_contract = contract(evidence_directory.path(), evidence_id);
    preflight_work_item(evidence_directory.path(), &evidence_contract).expect("preflight evidence");
    checkpoint_work_item(evidence_directory.path(), evidence_id).expect("checkpoint evidence");
    let evidence_status =
        work_item_status_snapshot_with_runtime(evidence_directory.path(), evidence_id, &runtime())
            .expect("evidence status");
    assert!(
        !evidence_status
            .safe_actions
            .contains(&"run_verification".into()),
        "query must not admit verification when an evidence class is stale or missing"
    );
    let evidence_error = require_verification_preconditions(
        evidence_directory.path(),
        evidence_id,
        &runtime(),
        &GitRepository::discover(evidence_directory.path())
            .expect("evidence git repository")
            .snapshot()
            .expect("evidence snapshot"),
    )
    .expect_err("missing evidence must stop before process start");
    assert!(
        evidence_error
            .to_string()
            .contains("evidence_classes_missing")
    );
}

#[test]
fn checkpointed_stale_preflight_projects_preflight_recovery() {
    assert_checkpointed_preflight_recovery("WI-STALE-PREFLIGHT-SNAPSHOT", false, false, false);
    assert_checkpointed_preflight_recovery("WI-STALE-PREFLIGHT-CONTRACT", true, false, false);
    assert_checkpointed_preflight_recovery("WI-STALE-PREFLIGHT-YELLOW", false, true, false);
}

#[test]
fn checkpointed_stale_red_preflight_projects_preflight_recovery() {
    assert_checkpointed_preflight_recovery("WI-STALE-RED-PREFLIGHT", false, false, true);
}

#[test]
fn recommendation_is_not_authorization_and_admission_check_is_read_only() {
    let directory = repository();
    let id = "WI-RECOMMENDATION-NOT-AUTHORITY";
    start_work_item_with_options(
        directory.path(),
        id,
        "separate recommendation from admission",
        "reject an action that is not currently safe",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    let status =
        work_item_status_snapshot_with_runtime(directory.path(), id, &runtime()).expect("status");
    let explanation = status.action_explanation.as_ref().expect("explanation");
    assert_eq!(
        explanation.recommended_action.as_deref(),
        Some("run_preflight")
    );
    let contract_path = contract(directory.path(), id);
    let summary_path = contract_path.with_file_name(format!("{id}.summary.json"));
    let before_contract = fs::read(&contract_path).expect("contract bytes");
    let before_summary = fs::read(&summary_path).expect("summary bytes");

    let error =
        require_current_action_admission(directory.path(), id, "run_verification", &runtime())
            .expect_err("recommendation must not authorize another action");
    assert!(state_message(error).contains("run_verification"));
    assert_eq!(
        fs::read(&contract_path).expect("contract after"),
        before_contract
    );
    assert_eq!(
        fs::read(&summary_path).expect("summary after"),
        before_summary
    );
}

#[test]
fn scn_001_002_016_are_still_declared_observed_in_the_scenario_matrix() {
    let matrix = scenario_matrix();
    let scenarios = matrix["scenarios"].as_array().expect("scenarios array");
    for id in ["SCN-001", "SCN-002", "SCN-016"] {
        let scenario = scenarios
            .iter()
            .find(|entry| entry["id"] == id)
            .unwrap_or_else(|| panic!("{id} missing from collaboration-scenario-matrix.json"));
        assert_required_scenario_shape(scenario);
        assert_eq!(
            scenario["sourceType"], "observed",
            "{id} must remain sourceType=observed for this test to keep testing a real, previously-hit Runtime behavior"
        );
        assert!(
            scenario["invariantsExercised"]
                .as_array()
                .expect("invariantsExercised array")
                .iter()
                .any(|value| value == 7),
            "{id} must still declare invariant 7 in invariantsExercised"
        );
    }
}

#[test]
fn executable_scenario_checks_bind_facts_semantics_and_tests_without_duplicate_answers() {
    let matrix = scenario_matrix();
    let registry = matrix["executableCheckRegistry"]
        .as_object()
        .expect("executable check registry");
    let known = [
        "human_report_reason_projection",
        "human_report_entrypoint_parity",
        "human_report_summary_retains_blocker",
        "finalization_action_matches_state",
        "finalization_case_cli_mcp_typed_next_action",
        "no_history_handoff",
        "observation_boundary_bounded_retry",
        "runtime_phase_diagnostics",
    ];
    let mut referenced = std::collections::BTreeSet::new();
    for id in known {
        let check = registry.get(id).unwrap_or_else(|| panic!("{id} missing"));
        assert!(
            check["inputFacts"]
                .as_array()
                .is_some_and(|facts| !facts.is_empty())
        );
        let semantics = check["expectedSemantics"]
            .as_object()
            .unwrap_or_else(|| panic!("{id} expectedSemantics must be structured"));
        assert!(
            semantics["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        let tokens = semantics["semanticTokens"]
            .as_array()
            .unwrap_or_else(|| panic!("{id} semanticTokens must be an array"));
        assert!(
            !tokens.is_empty(),
            "{id} must bind at least one semantic token"
        );
        assert!(
            tokens
                .iter()
                .all(|token| token.as_str().is_some_and(|value| !value.is_empty()))
        );
        let test_ref = check["test"]
            .as_str()
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| panic!("{id} test reference is missing"));
        let (path, _) = test_ref
            .split_once("::")
            .unwrap_or_else(|| panic!("{id} test reference is not path-qualified"));
        let function = test_ref
            .rsplit("::")
            .next()
            .unwrap_or_else(|| panic!("{id} test function is missing"));
        let source = fs::read_to_string(repository_root().join(path))
            .unwrap_or_else(|error| panic!("{id} test source {path} unreadable: {error}"));
        assert!(
            source.contains(&format!("fn {function}")),
            "{id} test reference must resolve to a Rust function: {test_ref}"
        );
    }
    for scenario in matrix["scenarios"].as_array().expect("scenarios array") {
        let Some(checks) = scenario.get("executableChecks") else {
            continue;
        };
        for check in checks.as_array().expect("executableChecks array") {
            let id = check.as_str().expect("check id");
            referenced.insert(id.to_owned());
            assert!(
                registry.contains_key(id),
                "scenario references unknown check {id}"
            );
            assert!(scenario["expected"]["keyMessage"].as_str().is_some());
        }
    }
    assert_eq!(
        referenced,
        known.into_iter().map(str::to_owned).collect(),
        "every executable registry check must be attached to at least one scenario"
    );
}

#[test]
fn required_scenarios_have_structured_expectations_and_live_matrix_mutation_guard() {
    let matrix = scenario_matrix();
    let scenarios = matrix["scenarios"].as_array().expect("scenarios array");
    for id in ["SCN-001", "SCN-002", "SCN-016"] {
        let scenario = scenarios
            .iter()
            .find(|entry| entry["id"] == id)
            .unwrap_or_else(|| panic!("{id} missing from collaboration-scenario-matrix.json"));
        assert_required_scenario_shape(scenario);
    }

    let directory = repository();
    scaffold_work_item(directory.path(), "WI-SCN-MUTATION", "code").expect("scaffold");
    let actual = state_message(
        checkpoint_work_item(directory.path(), "WI-SCN-MUTATION")
            .expect_err("checkpoint must reject"),
    );
    let scenario = scenarios
        .iter()
        .find(|entry| entry["id"] == "SCN-001")
        .expect("SCN-001");
    assert_next_action_matches(scenario, &actual);

    let mut mutated = scenario.clone();
    mutated["expectedAction"]["messageContains"] =
        Value::String("matrix mutation must not match runtime output".into());
    let changed_expected = mutated["expectedAction"]["messageContains"]
        .as_str()
        .expect("mutated expectedAction.messageContains");
    assert!(
        next_action_matches(&mutated, &actual).is_err() && !actual.contains(changed_expected),
        "a changed matrix expectation must be rejected by the live assertion"
    );
}

#[test]
fn repository_workflow_docs_preserve_conditional_finalization_semantics() {
    let root = repository_root();
    let documents = [
        (
            "repository-workflow.md",
            [
                "`resourceContext` is optional",
                "no external resource",
                "resource-bound:",
                "finalization evidence",
                "finish → archive → close",
                "before `archive`",
            ],
        ),
        (
            "repository-workflow.zh-CN.md",
            [
                "`resourceContext` 是可选的",
                "无外部资源",
                "有外部资源",
                "provider finalization 证据",
                "finish → archive → close",
                "`archive` 才会评估",
            ],
        ),
        (
            "repository-workflow.ja.md",
            [
                "`resourceContext` は optional",
                "no external resource:",
                "resource-bound:",
                "provider finalization evidence",
                "finish → archive → close",
                "archive の前",
            ],
        ),
    ];
    for (name, required) in documents {
        let path = root.join("docs/reference").join(name);
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        for phrase in required {
            assert!(
                text.contains(phrase),
                "{name} lost required phrase {phrase:?}"
            );
        }
    }
}
