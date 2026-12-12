use super::*;

fn write_conditional_documentation(
    root: &std::path::Path,
    predecessor: &str,
    verifier: &str,
    status: &str,
) {
    let docs = root.join("docs/work-items");
    let ledgers = root.join("docs/reference");
    fs::create_dir_all(&docs).expect("create fixture work-item documents");
    fs::create_dir_all(&ledgers).expect("create fixture parity ledgers");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            docs.join(format!("{predecessor}{suffix}.md")),
            format!("---\nworkItemId: {predecessor}\nstatus: {status}\nlastVerifiedBy: {verifier}\n---\n"),
        )
        .expect("write fixture work-item document");
        fs::write(
            ledgers.join(format!("reference-parity{suffix}.md")),
            format!("| Work Item | Status |\n| --- | --- |\n| {predecessor} | In progress → Implemented after verified close |\n"),
        )
        .expect("write conditional parity ledger");
    }
}

#[test]
fn documentation_keeps_bound_recovery_pending_and_requires_reciprocal_summary() {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918003-RECOVERY-PREDECESSOR",
        "WI-918004-RECOVERY-SUCCESSOR",
        false,
        true,
        None,
        &["src/**"],
    );
    let root = directory.path();
    write_conditional_documentation(root, &predecessor, &predecessor, "in_progress");
    let close = root.join(format!(".ai/decisions/{predecessor}.close.json"));
    assert!(!close.exists(), "the fixture never supplies a human close");
    let recovered = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let receipt = fs::read(&recovered).expect("recorded native recovery receipt");
    let summary = root.join(format!(".ai/work-items/active/{successor}.summary.json"));
    let stored_summary = fs::read(&summary).expect("native successor summary");
    let archive = root.join(format!(".ai/work-items/archive/{predecessor}.archive.json"));
    let archive_bytes = fs::read(&archive).expect("native predecessor archive");

    check_documentation_status_consistency(root)
        .expect("bound pending recovery retains its conditional projection");
    fs::remove_file(&summary).expect("remove successor summary in negative fixture");
    let error = check_documentation_status_consistency(root)
        .expect_err("conditional parity requires the reciprocal successor summary");
    assert!(error.contains("summary"), "{error}");
    fs::write(&summary, stored_summary).expect("restore native successor summary");

    write_conditional_documentation(root, &predecessor, &predecessor, "implemented");
    let error = check_documentation_status_consistency(root)
        .expect_err("pending recovery is not terminal evidence");
    assert!(error.contains("pending recovery"), "{error}");
    assert!(!close.exists());
    assert_eq!(fs::read(recovered).expect("unchanged receipt"), receipt);
    assert_eq!(fs::read(archive).expect("unchanged archive"), archive_bytes);
}

#[test]
fn documentation_supersession_requires_bound_plan_and_independent_successor_close() {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918005-SUPERSESSION-PREDECESSOR",
        "WI-918006-SUPERSESSION-SUCCESSOR",
        true,
        true,
        None,
        &["src/**"],
    );
    let root = directory.path();
    let archive_relative = format!(".ai/work-items/archive/{predecessor}.archive.json");
    let verify_relative = format!(".ai/evidence/{successor}.verification.json");
    let close_relative = format!(".ai/decisions/{successor}.close.json");
    let archive_bytes = fs::read(root.join(&archive_relative)).expect("native archive manifest");
    let receipt_path = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let original = fs::read(&receipt_path).expect("native successor receipt");
    let mut decision: cockpit_protocol::RecoveryDecisionReceipt =
        serde_json::from_slice(&original).expect("parse native successor receipt");
    decision.decision = "supersede".into();
    decision.decided_at = "2026-08-28T00:02:00Z".into();
    decision.predecessor_archive_manifest_digest = Some(Digest::sha256_bytes(&archive_bytes));
    decision.evidence_refs = vec![
        archive_relative.clone(),
        verify_relative,
        close_relative.clone(),
    ];
    record_recovery_decision(
        root,
        &predecessor,
        &serde_json::to_value(decision).expect("encode local supersession request"),
        &runtime(),
    )
    .expect("native Runtime records bound supersession");
    write_conditional_documentation(root, &predecessor, &successor, "historical");
    check_documentation_status_consistency(root)
        .expect("an original bound pending successor preserves conditional documentation");
    write_conditional_documentation(root, &predecessor, &successor, "implemented");
    let error = check_documentation_status_consistency(root)
        .expect_err("closing independently does not repair an unbound verification plan");
    assert!(error.contains("pending recovery"), "{error}");

    let close_path = root.join(close_relative);
    let close = fs::read(&close_path).expect("native successor close receipt");
    fs::remove_file(&close_path).expect("remove close in the negative fixture");
    write_conditional_documentation(root, &predecessor, &successor, "historical");
    check_documentation_status_consistency(root)
        .expect("the conditional projection remains pending after losing confirmed closure");
    write_conditional_documentation(root, &predecessor, &successor, "implemented");
    let error = check_documentation_status_consistency(root)
        .expect_err("supersede decision cannot replace the independently recorded close");
    assert!(error.contains("pending recovery"), "{error}");
    fs::write(close_path, close).expect("restore native successor close receipt");
    assert_eq!(
        fs::read(root.join(archive_relative)).expect("archived manifest"),
        archive_bytes
    );
    assert_eq!(fs::read(receipt_path).expect("original recovery"), original);
}

#[test]
fn native_superseded_archive_does_not_supply_a_terminal_documentation_projection() {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918007-SUPERSEDED-PREDECESSOR",
        "WI-918008-PENDING-SUCCESSOR",
        false,
        false,
        None,
        &["src/**"],
    );
    let root = directory.path();
    let recovery = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let original = fs::read(&recovery).expect("native recovery receipt");
    let mut decision: cockpit_protocol::RecoveryDecisionReceipt =
        serde_json::from_slice(&original).expect("parse original recovery");
    decision.decision = "supersede".into();
    decision.decided_at = "2026-08-28T00:02:00Z".into();
    record_recovery_decision(
        root,
        &predecessor,
        &serde_json::to_value(decision).expect("encode local supersession request"),
        &runtime(),
    )
    .expect("Runtime records supersession");
    let archived = archive_work_item_with_runtime(root, &predecessor, &runtime())
        .expect("native archived supersession");
    assert_eq!(archived.state, "superseded");
    write_conditional_documentation(root, &predecessor, &successor, "in_progress");
    let manifest = root.join(format!(".ai/work-items/archive/{predecessor}.archive.json"));
    let before = fs::read(&manifest).expect("native superseded manifest");
    check_documentation_status_consistency(root)
        .expect("a bound pending successor preserves conditional documentation after supersession");
    write_conditional_documentation(root, &predecessor, &successor, "implemented");
    let error = check_documentation_status_consistency(root).expect_err(
        "a superseded archive with a pending successor supplies no terminal projection",
    );
    assert!(error.contains("pending recovery"), "{error}");
    assert_eq!(fs::read(manifest).expect("unchanged archive"), before);
    assert_eq!(fs::read(recovery).expect("unchanged recovery"), original);
    assert!(
        !root
            .join(format!(".ai/decisions/{successor}.close.json"))
            .exists()
    );
}

#[test]
fn terminal_successor_recovery_resolves_preserved_historical_close() {
    let (directory, predecessor, _successor, historical_close) = historical_recovery_fixture(true);
    let status = work_item_status_snapshot_with_runtime(directory.path(), &predecessor, &runtime())
        .expect("recovered historical status");

    assert_eq!(status.lifecycle_phase, "recovered");
    assert_eq!(status.completion_domains["closure"], "recovered");
    assert!(
        !status.blocking,
        "a completed successor resolves the predecessor close obligation"
    );
    assert!(
        !status
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(
        status
            .unknowns
            .contains(&"historical_close_decision_preserved".into())
    );
    assert!(!status.unknowns.contains(&"close_decision_invalid".into()));
    assert!(
        status
            .diagnostics
            .contains(&"historical_close_decision_preserved".into())
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(format!(".ai/decisions/{predecessor}.close.json"))
        )
        .expect("historical close bytes"),
        historical_close
    );
}

#[test]
fn incomplete_successor_does_not_resolve_preserved_historical_close() {
    let (directory, predecessor, successor, _historical_close) = historical_recovery_fixture(true);
    fs::remove_file(
        directory
            .path()
            .join(format!(".ai/decisions/{successor}.close.json")),
    )
    .expect("remove successor close in isolated fixture");

    let status = work_item_status_snapshot_with_runtime(directory.path(), &predecessor, &runtime())
        .expect("blocked historical status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert_eq!(status.completion_domains["closure"], "archived");
    assert!(status.blocking);
    assert!(
        status
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn tampered_successor_does_not_resolve_preserved_historical_close() {
    let (directory, predecessor, successor, _historical_close) = historical_recovery_fixture(true);
    let successor_contract_path = directory
        .path()
        .join(format!(".ai/work-items/archive/{successor}.contract.json"));
    let mut successor_contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract_path).expect("successor contract"))
            .expect("successor contract JSON");
    successor_contract["tamperedAfterClose"] = json!(true);
    fs::write(
        &successor_contract_path,
        serde_json::to_vec_pretty(&successor_contract).expect("tampered contract JSON"),
    )
    .expect("tamper successor contract in isolated fixture");

    let status = work_item_status_snapshot_with_runtime(directory.path(), &predecessor, &runtime())
        .expect("blocked historical status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert!(status.blocking);
    assert!(
        status
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn only_the_explicitly_named_recovery_successor_may_overlap_archived_scope() {
    let (directory, predecessor, successor, _) = historical_recovery_fixture(false);
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("the explicitly bound successor preflight");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(
        decision.blockers.iter().all(|blocker| {
            blocker != &format!("archived_work_item_scope_conflict:{predecessor}")
        })
    );

    let unrelated = "WI-STATUS-UNAUTHORIZED-SUCCESSOR";
    start_work_item_with_options(
        directory.path(),
        unrelated,
        "reject a recovery scope exception for another Work Item",
        "only the named successor may overlap the archived predecessor scope",
        &["tests/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the successor exception is identity-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("a disjoint unrelated Work Item may start");
    let unrelated_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{unrelated}.contract.json"));
    preflight_work_item(directory.path(), &unrelated_contract).expect("initial disjoint preflight");
    checkpoint_work_item(directory.path(), unrelated).expect("checkpoint unrelated Work Item");
    amend_work_item_contract(
        directory.path(),
        unrelated,
        &json!({"scopeAppend": ["src/**"]}),
        "include the newly discovered overlapping source scope",
    )
    .expect("append overlapping scope");

    let decision = preflight_work_item(directory.path(), &unrelated_contract)
        .expect("wrong-target overlap must become a blocking decision");
    assert_eq!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(
        decision.blockers.iter().any(|blocker| {
            blocker == &format!("archived_work_item_scope_conflict:{predecessor}")
        })
    );
}

#[test]
fn successor_contract_uses_its_exact_append_only_recovery_path_for_scope_lineage() {
    let (directory, predecessor, successor, _) = historical_recovery_fixture(false);
    let decisions = directory.path().join(".ai/decisions");
    let canonical = decisions.join(format!("{predecessor}.recovery.json"));
    let selected: Value = serde_json::from_slice(&fs::read(&canonical).expect("selected receipt"))
        .expect("selected receipt JSON");
    let selected_digest = cockpit_protocol::digest_json(&selected).expect("selected digest");
    let selected_relative = format!(
        ".ai/decisions/{predecessor}.recovery.{}.json",
        selected_digest.to_string().trim_start_matches("sha256:")
    );
    fs::write(
        directory.path().join(&selected_relative),
        serde_json::to_vec_pretty(&selected).expect("selected receipt bytes"),
    )
    .expect("append selected receipt");

    let mut older_retry = selected.clone();
    older_retry["decision"] = json!("retry");
    older_retry
        .as_object_mut()
        .expect("receipt object")
        .remove("successorWorkItemId");
    fs::write(
        &canonical,
        serde_json::to_vec_pretty(&older_retry).expect("older retry bytes"),
    )
    .expect("preserve an older canonical retry");

    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract).expect("successor contract"))
            .expect("successor contract JSON");
    contract["recoveryDecisionPath"] = json!(selected_relative);
    fs::write(
        &successor_contract,
        serde_json::to_vec_pretty(&contract).expect("successor contract bytes"),
    )
    .expect("bind successor to appended receipt");

    let successor_summary = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.summary.json"));
    let summary_bytes = fs::read(&successor_summary).expect("unchanged successor summary");
    let mismatch = preflight_work_item(directory.path(), &successor_contract)
        .expect_err("the Contract alone must not authorize the appended edge")
        .to_string();
    assert!(
        mismatch.contains("reciprocal successor Contract and summary")
            && mismatch.contains(successor_summary.to_str().unwrap()),
        "{mismatch}"
    );
    assert_eq!(fs::read(&successor_summary).unwrap(), summary_bytes);

    let mut summary: Value =
        serde_json::from_slice(&summary_bytes).expect("successor summary JSON");
    summary["recoveryDecisionPath"] = json!(selected_relative);
    fs::write(
        &successor_summary,
        serde_json::to_vec_pretty(&summary).unwrap(),
    )
    .expect("bind the reciprocal Summary to the same appended receipt");

    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("exact successor receipt remains readable");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "the exact successor binding must authorize its archived predecessor: {decision:#?}"
    );
    assert!(
        decision.blockers.iter().all(|blocker| {
            blocker != &format!("archived_work_item_scope_conflict:{predecessor}")
        })
    );
}

#[test]
fn recovery_successor_can_skip_a_proven_disjoint_unknown_historical_scope() {
    let (directory, _predecessor, successor, _) =
        historical_recovery_fixture_with_options(false, Some(&["**/*.md"]), &["src/**/*.rs"]);
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("a valid recovery edge should authorize the narrow disjointness exception");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(!decision.blockers.iter().any(|blocker| {
        blocker == "archived_work_item_scope_untrusted:WI-STATUS-UNRELATED-UNKNOWN"
    }));
}

#[test]
fn ordinary_work_item_keeps_unknown_historical_scope_blocking() {
    let directory = repository();
    write_unclosed_archive(directory.path(), "WI-STATUS-UNKNOWN-HISTORY", &["**/*.md"]);
    let error = start_work_item_with_options(
        directory.path(),
        "WI-STATUS-ORDINARY-UNKNOWN",
        "preserve ordinary scope gate",
        "an unrelated ordinary Work Item must not use the recovery exception",
        &["src/**/*.rs".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["unknown historical scope remains blocking".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect_err("ordinary Work Items must remain fail-closed for unknown scope relations");
    assert!(
        error
            .to_string()
            .contains("archived_work_item_scope_untrusted:WI-STATUS-UNKNOWN-HISTORY")
    );
}

#[test]
fn mismatched_recovery_edge_cannot_skip_unknown_historical_scope() {
    let (directory, _predecessor, successor, _) =
        historical_recovery_fixture_with_options(false, Some(&["**/*.md"]), &["src/**/*.rs"]);
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract).expect("successor contract"))
            .expect("successor contract JSON");
    contract["predecessorWorkItemId"] = json!("WI-STATUS-MISMATCHED-PREDECESSOR");
    fs::write(
        &successor_contract,
        serde_json::to_vec_pretty(&contract).expect("mismatched contract JSON"),
    )
    .expect("write mismatched recovery edge");
    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("preflight should report the mismatch as a decision");
    assert_eq!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(decision.blockers.iter().any(|blocker| {
        blocker == "archived_work_item_scope_untrusted:WI-STATUS-UNRELATED-UNKNOWN"
    }));
}

#[test]
fn malformed_recovery_receipt_cannot_authorize_archived_scope_overlap() {
    let (directory, predecessor, successor, _) = historical_recovery_fixture(false);
    let recovery_path = directory
        .path()
        .join(format!(".ai/decisions/{predecessor}.recovery.json"));
    fs::write(&recovery_path, b"{not-json").expect("corrupt recovery receipt");

    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let error = preflight_work_item(directory.path(), &successor_contract)
        .expect_err("malformed recovery must not authorize the scope exception");
    assert!(
        error.to_string().contains("candidate_json_invalid"),
        "unexpected fail-closed recovery error: {error}"
    );
}

#[test]
fn invalid_close_decision_never_promotes_archived_status() {
    let directory = repository();
    let work_item_id = "WI-STATUS-INVALID-CLOSE";
    start_work_item(
        directory.path(),
        work_item_id,
        "status invalid close",
        "reject invalid close projection",
        &["src/**".into()],
    )
    .expect("start");
    assert_no_resource_context(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true}),
        "0.1.0",
        &Digest::sha256_bytes(b"status-runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");
    let path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    fs::write(
        &path,
        serde_json::json!({
            "workItemId": work_item_id,
            "state": "closed",
            "decisionState": "confirmed",
            "humanDecision": "approved",
            "structuredDecision": {"decision": "approved"}
        })
        .to_string(),
    )
    .expect("invalid decision");
    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert_eq!(status.completion_domains["closure"], "archived");
    assert!(status.human_decisions.is_empty());
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn foreign_close_repository_identity_never_promotes_archived_status() {
    let directory = repository();
    let work_item_id = "WI-STATUS-FOREIGN-CLOSE";
    start_work_item(
        directory.path(),
        work_item_id,
        "status foreign close",
        "reject cross-repository close receipt",
        &["src/**".into()],
    )
    .expect("start");
    assert_no_resource_context(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true}),
        "0.1.0",
        &Digest::sha256_bytes(b"status-runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");
    close_work_item_with_structured_decision(
        directory.path(),
        work_item_id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "status-projection".into(),
            reason: "valid close before tamper".into(),
            evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
            policy_refs: vec!["status-projection".into()],
            decided_at: "2026-08-22T12:00:00Z".into(),
            resume_condition: Some("rerun verification".into()),
        },
    )
    .expect("close");
    let path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut decision: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("decision")).expect("decision JSON");
    decision["repositoryId"] = "sha256:foreign".into();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&decision).expect("decision bytes"),
    )
    .expect("tamper decision");
    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert_eq!(status.completion_domains["closure"], "archived");
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn legacy_closed_archive_does_not_block_new_work_item_entry() {
    let directory = repository();
    let work_item_id = "WI-LEGACY-CLOSED";
    let repository_id = repository_id(directory.path()).to_string();
    let archive = directory.path().join(".ai/work-items/archive");
    let decisions = directory.path().join(".ai/decisions");
    fs::write(
        archive.join(format!("{work_item_id}.contract.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "repositoryId": repository_id,
        })
        .to_string(),
    )
    .expect("legacy contract");
    fs::write(
        archive.join(format!("{work_item_id}.archive.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "state": "archived",
        })
        .to_string(),
    )
    .expect("legacy archive");
    fs::write(
        decisions.join(format!("{work_item_id}.close.json")),
        serde_json::json!({
            "decisionState": "confirmed",
            "humanDecision": "approved",
            "state": "closed",
            "structuredDecision": {
                "actor": "human:owner",
                "authoritySource": "historical-policy",
                "decidedAt": "2026-01-01T00:00:00Z",
                "decision": "approved",
                "evidenceRefs": [],
                "policyRefs": [],
                "reason": "Historical close record predates repository identity binding.",
                "resumeCondition": "none"
            },
            "timestamp": "2026-01-01T00:00:00Z",
            "workItemId": work_item_id,
        })
        .to_string(),
    )
    .expect("legacy close");

    start_work_item_with_options(
        directory.path(),
        "WI-AFTER-LEGACY",
        "start after a historical close",
        "ensure old close records do not deadlock new work",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("legacy closed archive must not block entry");
}

#[test]
fn historical_noncanonical_close_receipt_does_not_block_new_work_item_entry() {
    let directory = repository();
    let work_item_id = "WI-HISTORICAL-NONCANONICAL-CLOSE";
    start_work_item(
        directory.path(),
        work_item_id,
        "historical close compatibility",
        "accept an older complete close receipt without rewriting it",
        &["src/**".into()],
    )
    .expect("start");
    assert_no_resource_context(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true}),
        "0.1.0",
        &Digest::sha256_bytes(b"status-runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");
    close_work_item_with_structured_decision(
        directory.path(),
        work_item_id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "historical-compatibility-test".into(),
            reason: "record the complete close receipt before applying the legacy shape".into(),
            evidence_refs: vec![],
            policy_refs: vec![],
            decided_at: "2026-08-22T12:00:00Z".into(),
            resume_condition: None,
        },
    )
    .expect("close");

    let close_path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut close: serde_json::Value =
        serde_json::from_slice(&fs::read(&close_path).expect("close receipt")).expect("close JSON");
    close["humanDecision"] = "ready".into();
    close["structuredDecision"]["decision"] = "ready".into();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&close).expect("legacy close bytes"),
    )
    .expect("current-shape noncanonical close");

    let current_shape_status =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
            .expect("current-shape noncanonical close status");
    assert_eq!(current_shape_status.lifecycle_phase, "archived");
    assert!(current_shape_status.blocking);
    assert!(
        current_shape_status
            .unknowns
            .contains(&"close_decision_invalid".into())
    );

    close["structuredDecision"]["actor"] = "legacy-cli".into();
    close["structuredDecision"]["authoritySource"] = "explicit-cli".into();
    let valid_legacy_close = close.clone();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&close).expect("legacy close bytes"),
    )
    .expect("legacy close");

    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("historical close status");
    assert_eq!(status.lifecycle_phase, "closed");
    assert!(!status.blocking);

    close["finalReportDigest"] = Digest::sha256_bytes(b"tampered-final-report")
        .to_string()
        .into();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&close).expect("tampered close bytes"),
    )
    .expect("tampered close");
    let invalid_status =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
            .expect("invalid historical close status");
    assert_eq!(invalid_status.lifecycle_phase, "archived");
    assert!(invalid_status.blocking);
    assert!(
        invalid_status
            .unknowns
            .contains(&"close_decision_invalid".into())
    );

    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&valid_legacy_close).expect("restored legacy close bytes"),
    )
    .expect("restore legacy close");

    start_work_item_with_options(
        directory.path(),
        "WI-AFTER-HISTORICAL-NONCANONICAL-CLOSE",
        "start after historical noncanonical close",
        "ensure historical close compatibility does not deadlock entry",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("historical noncanonical close must not block entry");
}

#[test]
fn current_archive_without_close_blocks_new_work_item_entry() {
    let directory = repository();
    let work_item_id = "WI-CURRENT-UNCLOSED";
    let repository_id = repository_id(directory.path()).to_string();
    let archive = directory.path().join(".ai/work-items/archive");
    fs::write(
        archive.join(format!("{work_item_id}.contract.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "repositoryId": repository_id,
            "scope": ["src/**"],
        })
        .to_string(),
    )
    .expect("current contract");
    fs::write(
        archive.join(format!("{work_item_id}.archive.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "state": "archived",
            "closeRequired": true,
        })
        .to_string(),
    )
    .expect("current archive");

    let error = start_work_item_with_options(
        directory.path(),
        "WI-BLOCKED-BY-CURRENT",
        "start after an unclosed current archive",
        "preserve the close gate for new archives",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect_err("current archive without close must block entry");
    assert!(error.to_string().contains(work_item_id));
}

#[test]
fn status_progress_counts_array_acceptance_evidence_entries() {
    let directory = repository();
    let work_item_id = "WI-ACCEPTANCE-PROGRESS";
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "count acceptance evidence accurately",
        "project the number of acceptance IDs with evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "A01: first acceptance".into(),
                "A02: second acceptance".into(),
            ],
            ..Default::default()
        },
    )
    .expect("start Work Item");

    record_work_item_governance_controls(
        directory.path(),
        work_item_id,
        &json!({
            "acceptanceEvidence": [
                {
                    "acceptanceId": "A01",
                    "evidence": [{
                        "type": "test",
                        "path": "tests/first.rs",
                        "locator": "first_acceptance",
                        "verification": "passed"
                    }]
                },
                {
                    "acceptanceId": "A02",
                    "evidence": [{
                        "type": "test",
                        "path": "tests/second.rs",
                        "locator": "second_acceptance",
                        "verification": "passed"
                    }]
                }
            ]
        }),
    )
    .expect("record acceptance evidence projection");

    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status projection");
    assert_eq!(status.progress_facts["acceptanceCriteriaDeclared"], 2);
    assert_eq!(status.progress_facts["acceptanceEvidenceEntries"], 2);
}

#[test]
fn verified_checkpoint_requires_fresh_green_preflight_before_finish() {
    let current_runtime = runtime();
    for (index, preflight_case) in ["missing", "yellow", "stale"].into_iter().enumerate() {
        let work_item_id = format!("WI-STATUS-PREFLIGHT-ADMISSION-{index}");
        let directory = verified_checkpointed_item(&work_item_id);
        let root = directory.path();
        let active = root.join(".ai/work-items/active");
        let contract_path = active.join(format!("{work_item_id}.contract.json"));
        let summary_path = active.join(format!("{work_item_id}.summary.json"));
        let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
            .expect("Summary JSON");
        match preflight_case {
            "missing" => summary["preflightState"] = json!("not_run"),
            "yellow" => summary["preflightState"] = json!("yellow"),
            "stale" => summary["preflightRepositorySnapshotDigest"] = json!("sha256:stale"),
            _ => unreachable!("listed preflight case"),
        }
        fs::write(
            &summary_path,
            serde_json::to_vec_pretty(&summary).expect("serialized Summary"),
        )
        .expect("write simulated preflight state");

        let status = work_item_status_snapshot_with_runtime(root, &work_item_id, &current_runtime)
            .expect("status before preflight refresh");
        assert_eq!(status.verification, "verified", "case={preflight_case}");
        assert!(
            status
                .safe_actions
                .iter()
                .any(|action| action == "run_preflight"),
            "case={preflight_case} must admit preflight: {status:#?}"
        );
        assert!(
            !status.safe_actions.iter().any(|action| action == "finish"),
            "case={preflight_case} must withhold finish: {status:#?}"
        );
        cockpit_repository::require_current_action_admission(
            root,
            &work_item_id,
            "run_preflight",
            &current_runtime,
        )
        .expect("Runtime must admit preflight refresh");
        let finish_admission = cockpit_repository::require_current_action_admission(
            root,
            &work_item_id,
            "finish",
            &current_runtime,
        )
        .expect_err("Runtime must withhold finish before fresh green preflight");
        assert!(finish_admission.to_string().contains("finish"));

        preflight_work_item_with_runtime_report(root, &contract_path, &current_runtime)
            .expect("Runtime-admitted preflight refresh");
        let refreshed =
            work_item_status_snapshot_with_runtime(root, &work_item_id, &current_runtime)
                .expect("status after preflight refresh");
        assert!(
            refreshed
                .safe_actions
                .iter()
                .any(|action| action == "finish"),
            "fresh green preflight must admit finish: {refreshed:#?}"
        );
        cockpit_repository::require_current_action_admission(
            root,
            &work_item_id,
            "finish",
            &current_runtime,
        )
        .expect("Runtime must admit finish after fresh green preflight");
        finish_work_item_with_runtime(root, &work_item_id, &current_runtime)
            .expect("finish after green preflight");
    }
}

#[test]
fn status_does_not_admit_finish_when_required_scenario_controls_are_incomplete() {
    let directory = repository();
    let work_item_id = "WI-STATUS-INCOMPLETE-SCENARIO";
    let current_runtime = runtime();
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "keep finish admission aligned with governance controls",
        "a verified execution does not replace required scenario evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the required scenario is explicitly verified".into()],
            ..Default::default()
        },
    )
    .expect("start Work Item");
    amend_work_item_contract(
        directory.path(),
        work_item_id,
        &json!({
            "scenarioCoverageAppend": [{
                "scenario": "required scenario remains unverified",
                "required": true,
                "status": "unverified",
                "evidence": [],
                "expected": "the missing scenario keeps finish unavailable",
                "verificationPlan": "run the focused status-projection regression"
            }]
        }),
        "declare required scenario before preflight",
    )
    .expect("declare required scenario");
    let contract_path = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    record_human_preflight_review(directory.path(), work_item_id);
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "scenario-status-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("run verification");
    record_verification_with_runtime(
        directory.path(),
        work_item_id,
        &serde_json::to_value(&run.receipt).expect("verification receipt"),
        &current_runtime,
        &run.final_snapshot,
    )
    .expect("record verification");

    let controls = cockpit_repository::validate_work_item_governance_controls_with_runtime(
        directory.path(),
        work_item_id,
        &current_runtime,
    )
    .expect("governance controls");
    assert_eq!(controls.state, "unknown", "{controls:#?}");
    assert_eq!(controls.scenario_coverage, "unknown", "{controls:#?}");
    let incomplete_outcome =
        outcome_render_input_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("incomplete Outcome");
    assert!(
        render_human_outcome(&incomplete_outcome, "en")
            .contains("Scenario-coverage evidence is insufficient")
    );
    let status =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("status projection");
    let admission_digest = status
        .action_explanation
        .as_ref()
        .expect("action explanation")
        .admission_digest
        .to_string();
    let summary_path = directory
        .path()
        .join(format!(".ai/work-items/active/{work_item_id}.summary.json"));
    let summary_before_rejected_preflight =
        fs::read(&summary_path).expect("summary before rejected preflight");
    let preflight_error =
        preflight_work_item_with_runtime_report(directory.path(), &contract_path, &current_runtime)
            .expect_err("preflight is not an admitted action after verification is available");
    assert!(
        preflight_error
            .to_string()
            .contains("current action admission rejected requested action \"run_preflight\""),
        "preflight must return the shared Runtime admission refusal: {preflight_error}"
    );
    assert!(preflight_error.to_string().contains(&admission_digest));
    assert_eq!(
        fs::read(&summary_path).expect("summary after rejected preflight"),
        summary_before_rejected_preflight,
        "a rejected preflight must not write a replacement projection"
    );
    assert!(
        !status.safe_actions.iter().any(|action| action == "finish"),
        "finish must not be admitted while required scenario controls are blocked: {status:#?}"
    );
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "record_governance_controls")
    );
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification")
    );
    cockpit_repository::require_current_action_admission(
        directory.path(),
        work_item_id,
        "record_governance_controls",
        &current_runtime,
    )
    .expect("Runtime must admit the explicit controls write");
    assert_eq!(
        status
            .action_explanation
            .as_ref()
            .expect("action explanation")
            .recommended_action
            .as_deref(),
        Some("record_governance_controls")
    );
    let contract_bytes_before_finish = fs::read(&contract_path).expect("Contract bytes");
    let finish_error =
        finish_work_item_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect_err("finish must reject the same incomplete governance controls");
    assert_eq!(
        fs::read(&contract_path).expect("Contract after rejected finish"),
        contract_bytes_before_finish,
        "rejected finish must preserve the Contract"
    );
    assert!(
        finish_error
            .to_string()
            .contains("scenario_coverage_insufficient"),
        "unexpected finish rejection: {finish_error}"
    );
    assert!(
        finish_error
            .to_string()
            .contains("record_governance_controls")
    );
    assert!(finish_error.to_string().contains(&admission_digest));
    record_work_item_governance_controls(
        directory.path(),
        work_item_id,
        &json!({
            "scenarioCoverage": [{
                "scenario": "required scenario remains unverified",
                "required": true,
                "status": "verified",
                "evidence": ["tests/status_projection.rs::status_does_not_admit_finish_when_required_scenario_controls_are_incomplete"],
                "expected": "the missing scenario keeps finish unavailable",
                "verificationPlan": "run the focused status-projection regression"
            }]
        }),
    )
    .expect("record required scenario evidence");
    let resolved =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("resolved status projection");
    let resolved_outcome =
        outcome_render_input_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("resolved Outcome");
    assert!(
        !render_human_outcome(&resolved_outcome, "en")
            .contains("Scenario-coverage evidence is insufficient")
    );
    assert!(
        resolved
            .safe_actions
            .iter()
            .any(|action| action == "finish")
    );
    assert_eq!(
        resolved
            .action_explanation
            .as_ref()
            .expect("resolved action explanation")
            .recommended_action
            .as_deref(),
        Some("finish")
    );
    finish_work_item_with_runtime(directory.path(), work_item_id, &current_runtime)
        .expect("finish is admitted after required controls are recorded");
}

fn status_fixture_cli_digest(executable: &std::path::Path) -> String {
    use sha2::Digest as _;
    let mut file = fs::File::open(executable).expect("open fixture CLI for hashing");
    let mut sha = sha2::Sha256::new();
    std::io::copy(&mut file, &mut sha).expect("hash fixture CLI");
    format!("{:x}", sha.finalize())
}

fn status_fixture_executable_metadata(executable: &std::path::Path) -> fs::Metadata {
    let metadata = fs::symlink_metadata(executable).expect("fixture CLI metadata");
    assert!(metadata.is_file() && metadata.len() > 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(metadata.permissions().mode() & 0o111, 0);
    }
    metadata
}

fn pin_status_fixture_cli(
    cache: &std::path::Path,
    executable: &std::path::Path,
) -> (PathBuf, bool) {
    let permissions = status_fixture_executable_metadata(executable).permissions();
    let digest = status_fixture_cli_digest(executable);
    let pinned = cache.join(format!(
        "ai-cockpit-{digest}{}",
        std::env::consts::EXE_SUFFIX
    ));
    let reused = match fs::symlink_metadata(&pinned) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut staged = tempfile::NamedTempFile::new_in(cache).expect("stage fixture CLI");
            let mut source = fs::File::open(executable).expect("open built fixture CLI");
            std::io::copy(&mut source, staged.as_file_mut()).expect("stage fixture CLI bytes");
            staged
                .as_file()
                .set_permissions(permissions)
                .expect("preserve fixture CLI permissions");
            assert_eq!(status_fixture_cli_digest(staged.path()), digest);
            match staged.persist_noclobber(&pinned) {
                Ok(_) => false,
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => true,
                Err(error) => panic!("publish pinned fixture CLI: {error}"),
            }
        }
        Err(error) => panic!("inspect pinned fixture CLI: {error}"),
    };
    status_fixture_executable_metadata(&pinned);
    assert_eq!(
        pinned.canonicalize().expect("canonical pinned fixture CLI"),
        pinned
    );
    assert_eq!(status_fixture_cli_digest(&pinned), digest);
    (pinned, reused)
}

fn prepare_status_fixture_cli() -> PathBuf {
    let preparation = std::time::Instant::now();
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = || {
        let mut command = Command::new(env!("CARGO"));
        command.current_dir(&workspace);
        command
    };
    let metadata = cargo()
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .output()
        .expect("read Cargo fixture build metadata");
    assert!(metadata.status.success(), "{metadata:?}");
    let metadata: Value = serde_json::from_slice(&metadata.stdout).expect("Cargo metadata JSON");
    let build_dir = std::path::Path::new(
        metadata["build_directory"]
            .as_str()
            .expect("Cargo build directory"),
    );
    assert!(build_dir.is_absolute());
    let package_id = metadata["packages"]
        .as_array()
        .expect("workspace Cargo packages")
        .iter()
        .find(|package| package["name"] == "cockpit-cli")
        .and_then(|package| package["id"].as_str())
        .expect("cockpit-cli Cargo package identity");
    let scratch = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .canonicalize()
        .expect("Cargo fixture scratch");
    let cache = scratch.join("status-projection-cli");
    match fs::create_dir(&cache) {
        Ok(()) => (),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(error) => panic!("create fixture CLI cache: {error}"),
    }
    assert!(
        fs::symlink_metadata(&cache)
            .expect("fixture cache metadata")
            .is_dir()
    );
    assert_eq!(
        cache.canonicalize().expect("canonical fixture cache"),
        cache
    );
    let final_output = tempfile::tempdir_in(&cache).expect("private Cargo fixture final output");
    let started = std::time::Instant::now();
    let built = cargo()
        .env("CARGO_BUILD_BUILD_DIR", build_dir)
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--message-format=json",
            "--target-dir",
        ])
        .arg(final_output.path())
        .output()
        .expect("build fixture CLI");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut artifacts = String::from_utf8(built.stdout)
        .expect("Cargo artifact JSON UTF-8")
        .lines()
        .filter_map(|line| {
            let message: Value = serde_json::from_str(line).ok()?;
            (message["reason"] == "compiler-artifact"
                && message["package_id"] == package_id
                && message["target"]["name"] == "ai-cockpit"
                && message["target"]["kind"] == json!(["bin"]))
            .then(|| {
                (
                    PathBuf::from(
                        message["executable"]
                            .as_str()
                            .expect("fixture CLI artifact"),
                    ),
                    message["fresh"].as_bool().expect("Cargo fixture freshness"),
                )
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(artifacts.len(), 1, "expected exactly one fixture CLI");
    let (artifact, fresh) = artifacts.pop().unwrap();
    status_fixture_executable_metadata(&artifact);
    let artifact = artifact
        .canonicalize()
        .expect("canonical fixture CLI artifact");
    assert!(artifact.starts_with(final_output.path()));
    let cargo_elapsed = started.elapsed();
    let (pinned, reused) = pin_status_fixture_cli(&cache, &artifact);
    eprintln!(
        "status fixture CLI preparation: cargo_fresh={fresh} pinned_cache_hit={reused} cargo_ms={} preparation_ms={}",
        cargo_elapsed.as_millis(),
        preparation.elapsed().as_millis(),
    );
    pinned
}

fn status_fixture_cli() -> &'static std::path::Path {
    static CLI: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    CLI.get_or_init(prepare_status_fixture_cli)
}

#[test]
fn status_fixture_cli_survives_replacement_of_the_copied_alias() {
    let (first, second) = std::thread::scope(|scope| {
        let one = scope.spawn(status_fixture_cli);
        let two = scope.spawn(status_fixture_cli);
        (one.join().unwrap(), two.join().unwrap())
    });
    assert_eq!(first, second);
    let scratch = tempfile::tempdir().unwrap();
    let scratch_path = scratch.path().canonicalize().unwrap();
    let alias = scratch_path.join(format!("ai-cockpit{}", std::env::consts::EXE_SUFFIX));
    fs::copy(first, &alias).unwrap();
    let digest = status_fixture_cli_digest(&alias);
    let (pinned, reused) = pin_status_fixture_cli(&scratch_path, &alias);
    assert!(!reused);
    assert_ne!(pinned, alias);
    fs::remove_file(&alias).unwrap();
    fs::write(&alias, b"new Cargo output").unwrap();
    assert_eq!(status_fixture_cli_digest(&pinned), digest);
    let output = Command::new(&pinned).arg("--version").output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

pub(super) fn verify_current_lineage_fixture(root: &std::path::Path, id: &str) {
    let executable = status_fixture_cli();
    let started = std::time::Instant::now();
    let output = Command::new(executable)
        .args(["verify", "--repo"])
        .arg(root)
        .args(["--work-item", id, "--command", "true", "--fresh"])
        .output()
        .expect("run standard local verification");
    assert!(output.status.success(), "{output:?}");
    eprintln!(
        "status fixture CLI verify: elapsed_ms={}",
        started.elapsed().as_millis()
    );
}

fn write_governance_fixture_documents(root: &std::path::Path, ids: &[&str]) {
    let policy = root.join(".ai/project/documentation-policy.json");
    fs::create_dir_all(policy.parent().expect("policy directory"))
        .expect("create policy directory");
    fs::write(
        policy,
        serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "repositoryId": repository_id(root),
            "defaultProjection": "required",
            "requiredModes": [],
            "requiredOperations": [],
            "preserveExistingRegistrations": true,
        }))
        .expect("serialize documentation policy"),
    )
    .expect("write fixture documentation policy");
    let capabilities = root.join(".ai/project/capabilities.json");
    if !capabilities.exists() {
        fs::write(
            capabilities,
            serde_json::to_vec(&json!({
                "repositoryId": repository_id(root),
                "operationMappings": {"documentation.modify": ["docs"]},
            }))
            .expect("serialize fixture capabilities"),
        )
        .expect("write fixture capabilities");
    }
    fs::create_dir_all(root.join("docs/reference")).expect("create parity directory");
    fs::create_dir_all(root.join("docs/work-items")).expect("create Work Item document directory");
    for id in ids {
        for locale in ["", ".zh-CN", ".ja"] {
            fs::write(
                root.join(format!("docs/work-items/{id}{locale}.md")),
                format!("---\nworkItemId: {id}\n---\n\n# {id}\n"),
            )
            .expect("write Work Item document");
        }
    }
}

const HOSTED_GOVERNANCE_ENV: [&str; 7] = [
    "GITHUB_ACTIONS",
    "GITHUB_EVENT_NAME",
    "GITHUB_REF",
    "GITHUB_REF_NAME",
    "GITHUB_SHA",
    "GITHUB_EVENT_PATH",
    "GITHUB_BASE_REF",
];

fn local_governance_command(executable: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(executable);
    for name in HOSTED_GOVERNANCE_ENV {
        command.env_remove(name);
    }
    command
}

fn ran_local_archive_fixture_child(test: &str) -> bool {
    if !HOSTED_GOVERNANCE_ENV
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    {
        return false;
    }
    let output = local_governance_command(std::env::current_exe().expect("fixture test binary"))
        .args(["--exact", test])
        .output()
        .expect("run the local archive fixture independently of hosted event context");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.lines().any(|line| line == "running 1 test"),
        "{test}: {}\n{stdout}\n{stderr}",
        output.status
    );
    true
}

fn native_governance_archive_projection(root: &std::path::Path) -> Value {
    native_governance_archive_projection_at_requested_root(
        &root.canonicalize().expect("canonical fixture root"),
    )
}

fn native_governance_archive_projection_at_requested_root(root: &std::path::Path) -> Value {
    let mut query = local_governance_command(env!("CARGO_BIN_EXE_cockpit-retirement-projection"))
        .arg("--repo")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start native governance projection");
    serde_json::to_writer(
        query.stdin.take().expect("governance query input"),
        &json!({"governanceInventory": {
            "currentRelease": "9.8.7",
            "includePendingParity": true,
        }}),
    )
    .expect("request the ordinary attached archive projection");
    let output = query
        .wait_with_output()
        .expect("read native governance projection");
    assert!(output.status.success(), "{output:?}");
    let mut value: Value = serde_json::from_slice(&output.stdout).expect("projection JSON");
    value["governanceInventory"].take()
}

fn native_governance_archive_report(root: &std::path::Path) -> Value {
    let projection = native_governance_archive_projection(root);
    let report = &projection["ordinaryAttachedReport"];
    assert!(report.is_object(), "{projection:#}");
    report.clone()
}

fn governance_inventory_record<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["inventory"]
        .as_array()
        .expect("inventory records")
        .iter()
        .find(|row| row["workItemId"] == id)
        .expect("exact Work Item inventory record")
}

#[test]
fn missing_historical_cutoff_remains_blocking_in_the_compatibility_projection() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let directory = tempfile::tempdir().expect("isolated historical archive");
    let root = directory.path();
    let repository_id = "synthetic-historical-governance";
    fs::create_dir_all(root.join(".ai/work-items/archive")).expect("fixture archive directory");
    fs::write(
        root.join(".ai/project.json"),
        json!({"repositoryId": repository_id}).to_string(),
    )
    .expect("fixture project");
    fs::create_dir_all(root.join("docs/reference")).expect("fixture reference directory");
    for page in PARITY_PAGES {
        fs::write(root.join(page), "# Parity\n").expect("fixture parity page");
    }
    let id = "WI-931-prior-archive";
    let contract = format!(".ai/work-items/archive/{id}.contract.json");
    fs::write(
        root.join(&contract),
        json!({"workItemId": id, "repositoryId": repository_id, "createdAt": "2025-01-01T00:00:00Z"})
            .to_string(),
    )
    .expect("dated archive without a release cutoff");
    fs::write(
        root.join(format!(".ai/work-items/archive/{id}.archive.json")),
        json!({"workItemId": id, "repositoryId": repository_id, "state": "archived"}).to_string(),
    )
    .expect("ordinary historical archive manifest");
    let report = native_governance_archive_report(root);
    let record = governance_inventory_record(&report, id);
    assert_eq!(record["classification"], "historical");
    assert_eq!(record["lifecycleState"], "unknown");
    assert!(record.get("exemption").is_none());
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(1));
    let finding = &report["findings"][0];
    assert_eq!(finding["code"], "historical_archive_evidence_unavailable");
    assert_eq!(finding["path"], contract);
    assert_eq!(finding["severity"], "error");

    fs::write(
        root.join(".ai/work-items/archive/WI-931-unrelated.contract.json"),
        json!({"workItemId": "WI-931-unrelated", "repositoryId": repository_id}).to_string(),
    )
    .expect("unrelated same-prefix archive fixture");
    let report_with_unrelated = native_governance_archive_report(root);
    assert_eq!(
        governance_inventory_record(&report_with_unrelated, id),
        record
    );
    assert!(
        report_with_unrelated["findings"]
            .as_array()
            .is_some_and(|findings| findings.contains(finding))
    );
    for (page, status) in PARITY_PAGES
        .into_iter()
        .zip(["Implemented", "已实现", "実装済み"])
    {
        fs::write(root.join(page), format!("| WI-931 | {status} |\n"))
            .expect("give the two same-prefix archives an ambiguous published ledger row");
    }
    let compatibility = native_governance_archive_projection(root);
    assert!(compatibility.get("ordinaryAttachedReport").is_none());
    assert_eq!(governance_inventory_record(&compatibility, id), record);
    assert!(
        compatibility["workItemRecordFindings"]
            .as_array()
            .is_some_and(|findings| findings.contains(finding))
    );
}

#[test]
fn ordinary_archive_governance_reports_missing_records_locally_and_at_release() {
    use cockpit_protocol::ReleaseRequest;
    use cockpit_repository::{PromotionRead, hosted_ordinary_archived_governance_inventory};
    use cockpit_verification::{
        gate_plan::{GatePlanInput, load_manifest, plan_gate_route},
        parity_inputs::PARITY_PAGES,
    };

    let id = "WI-918025-v9-8-7-ordinary-release";
    let prior = "WI-918026-prior-cycle";
    for (closed, verified, manifest_present) in [
        (false, true, true),
        (true, false, true),
        (true, true, true),
        (true, true, false),
    ] {
        let directory = prepare_ordinary_archive(id, true);
        let root = directory
            .path()
            .canonicalize()
            .expect("canonical fixture root");
        if closed {
            close_work_item_with_structured_decision_and_runtime(
                &root,
                id,
                &approved_decision(id),
                &runtime(),
            )
            .expect("close the ordinary archive before tagging");
        }
        write_governance_fixture_documents(&root, &[id]);
        for (page, implemented) in
            PARITY_PAGES
                .into_iter()
                .zip(["Implemented", "已实现", "実装済み"])
        {
            fs::write(root.join(page), format!(
                "| {id} | {implemented} | `.ai/evidence/{id}.verification.json` `.ai/decisions/{id}.close.json` |\n"
            )).expect("write localized archive parity");
        }
        if !verified {
            fs::remove_file(root.join(format!(".ai/evidence/{id}.verification.json")))
                .expect("omit the required verification record");
        }
        if !manifest_present {
            fs::remove_file(root.join(format!(".ai/work-items/archive/{id}.archive.json")))
                .expect("omit the required archive manifest");
        }
        let assert_report = |report: &Value, tagged_source: bool| {
            let findings = report["findings"]
                .as_array()
                .expect("native governance findings");
            match (closed, verified, manifest_present) {
                (true, true, false) => {
                    let archive = governance_inventory_record(report, id);
                    assert_eq!(archive["lifecycleState"], "archive_incomplete");
                    assert!(archive.get("decisionPath").is_none());
                    let finding = findings
                        .iter()
                        .find(|finding| {
                            finding["workItemId"] == id && finding["code"] == "missing_archive"
                        })
                        .expect("native missing manifest diagnostic");
                    assert_eq!(finding["severity"], "error");
                    assert!(
                        finding["message"]
                            .as_str()
                            .is_some_and(|message| message.contains("Runtime"))
                    );
                }
                (false, true, true) => {
                    assert_eq!(
                        governance_inventory_record(report, id)["lifecycleState"],
                        "closure_missing"
                    );
                    assert!(
                        findings.iter().any(|finding| {
                            finding["workItemId"] == id
                                && finding["code"] == "missing_terminal_decision"
                                && finding["severity"] == "error"
                        }),
                        "{report:#}"
                    );
                }
                (true, false, true) => {
                    let archive = governance_inventory_record(report, id);
                    if tagged_source {
                        assert_eq!(archive["lifecycleState"], "closed", "{report:#}");
                        assert_eq!(
                            archive["decisionPath"],
                            format!(".ai/decisions/{id}.close.json")
                        );
                    } else {
                        assert_eq!(
                            archive["lifecycleState"], "archive_incomplete",
                            "{report:#}"
                        );
                        assert!(archive.get("decisionPath").is_none(), "{report:#}");
                    }
                    assert!(
                        findings.iter().any(|finding| {
                            finding["workItemId"] == id
                                && finding["code"] == "missing_evidence"
                                && finding["severity"] == "error"
                        }),
                        "{report:#}"
                    );
                }
                (true, true, true) => {
                    assert_eq!(
                        governance_inventory_record(report, id)["lifecycleState"],
                        "closed"
                    );
                    assert!(findings.is_empty(), "{report:#}");
                }
                _ => unreachable!(),
            }
        };
        let local_report = native_governance_archive_report(&root);
        assert_report(&local_report, false);
        #[cfg(unix)]
        if closed && verified && manifest_present {
            let alias_dir = tempfile::tempdir().expect("isolated repository alias");
            let alias = alias_dir.path().join("checkout");
            std::os::unix::fs::symlink(&root, &alias).expect("alias the same checkout");
            assert_eq!(alias.canonicalize().expect("resolve checkout alias"), root);
            let via_alias = native_governance_archive_projection_at_requested_root(&alias);
            assert_eq!(via_alias["ordinaryAttachedReport"], local_report);
            assert_eq!(
                governance_inventory_record(&via_alias["ordinaryAttachedReport"], id)["decisionPath"],
                format!(".ai/decisions/{id}.close.json")
            );
        }
        let independent = "WI-918027-v9-8-7-independent-retirement";
        let add_independent = manifest_present && verified && closed;
        if add_independent {
            commit_all(&root, "commit ordinary close and parity before retirement");
            integrated_retirement_fixture(&root, independent);
        }
        fs::write(
            root.join(format!(".ai/work-items/archive/{prior}.contract.json")),
            serde_json::to_vec(&json!({
                "workItemId": prior, "repositoryId": repository_id(&root),
                "createdAt": "2020-01-01T00:00:00Z",
            }))
            .expect("prior cycle fixture"),
        )
        .expect("record already exempt prior-cycle inventory");
        if add_independent {
            write_governance_fixture_documents(&root, &[independent]);
            let retirement = format!(".ai/decisions/{independent}.retirement.json");
            for (page, status) in PARITY_PAGES
                .into_iter()
                .zip(["Retired", "已退役", "Retired"])
            {
                use std::fs::OpenOptions;
                writeln!(
                    OpenOptions::new()
                        .append(true)
                        .open(root.join(page))
                        .unwrap(),
                    "| {independent} | {status} | `{retirement}` `not_verified` |"
                )
                .expect("append the committed independent retirement row");
            }
        }
        commit_all(&root, "commit the selected release source");
        git(
            &root,
            &["tag", "-a", "v9.8.7", "-m", "selected release fixture"],
        );
        let release_checkout = tempfile::tempdir().expect("isolated release checkout");
        let release_root = release_checkout.path().join("source");
        git(
            &root,
            &[
                "worktree",
                "add",
                "--detach",
                release_root.to_str().expect("release checkout path"),
                "refs/tags/v9.8.7",
            ],
        );
        let release_root = release_root
            .canonicalize()
            .expect("canonical release checkout");
        assert_eq!(
            git(
                &release_root,
                &["status", "--porcelain", "--ignored=matching"]
            ),
            "",
            "the release gate reads a clean checkout of the annotated tag"
        );
        let head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&root)
            .output()
            .expect("read fixture release revision");
        assert!(head.status.success(), "{head:?}");
        let head = std::str::from_utf8(&head.stdout)
            .expect("release revision")
            .trim();
        let contract = format!(".ai/work-items/archive/{id}.contract.json");
        let contract_bytes = fs::read(root.join(&contract)).expect("archived Contract");
        let body: Value = serde_json::from_slice(&contract_bytes).expect("archived Contract body");
        let base = body["baseRevision"].as_str().expect("Contract baseline");
        let digest = Digest::sha256_bytes(&contract_bytes);
        let manifest_bytes = fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/ci/repository_gate_manifest.json"),
        )
        .expect("registered manifest");
        let manifest = load_manifest(&manifest_bytes).expect("parse registered manifest");
        let changes = Command::new("git")
            .args(["diff", "--name-only", base, head, "--"])
            .current_dir(&root)
            .output()
            .expect("read release changes");
        assert!(changes.status.success(), "{changes:?}");
        let route = plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: base.to_owned(),
                head_revision: head.to_owned(),
                stage: "release".into(),
                risk: "high".into(),
                requested_profile: None,
                changed_paths: std::str::from_utf8(&changes.stdout)
                    .expect("changed paths")
                    .lines()
                    .map(str::to_owned)
                    .collect(),
                manifest_digest: Digest::sha256_bytes(&manifest_bytes).to_string(),
                contract_path: Some(contract.clone()),
                contract_digest: Some(digest.to_string()),
                contract_risk: Some(body["risk"].as_str().expect("Contract risk").to_owned()),
            },
        )
        .expect("plan full release source quality checks");
        assert_eq!(
            route
                .required_gate_ids
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            manifest
                .gates
                .iter()
                .map(|gate| gate.id.as_str())
                .collect::<Vec<_>>(),
        );
        let release: ReleaseRequest = serde_json::from_value(json!({
            "schemaVersion": 1, "mode": "normal_release", "repositoryId": repository_id(&root),
            "workItemId": id, "headRevision": head, "sourceRevision": head, "baseRevision": base,
            "contractPath": contract, "contractDigest": digest, "fromTag": "v9.8.6",
            "version": "9.8.7", "tag": "v9.8.7",
        }))
        .expect("typed selected release request");
        let projection = hosted_ordinary_archived_governance_inventory(
            &release_root,
            "9.8.7",
            &route,
            Some(&release),
            None,
        )
        .expect("read tagged source governance");
        let PromotionRead::Native(value) = projection else {
            panic!("ordinary release evidence and its absence must be reported by the native gate");
        };
        let report = &value["ordinaryAttachedReport"];
        assert_report(report, true);
        if add_independent {
            assert_eq!(
                governance_inventory_record(report, independent)["lifecycleState"],
                "retired"
            );
        }
        assert_eq!(
            governance_inventory_record(report, prior)["exemption"],
            "before_current_release_cycle"
        );
        fs::write(
            release_root.join("docs/release-local-note.md"),
            b"uncommitted note\n",
        )
        .expect("dirty the isolated release checkout");
        assert_eq!(
            hosted_ordinary_archived_governance_inventory(
                &release_root,
                "9.8.7",
                &route,
                Some(&release),
                None,
            )
            .err()
            .expect("the tagged source must remain clean"),
            "hosted archive records do not match the tested checkout"
        );
    }
}

pub(super) fn archive_gate_verifies_local_pending_finalization_and_detached_source() {
    if ran_local_archive_fixture_child(
        "archive_gate_verifies_local_pending_finalization_and_detached_source",
    ) {
        return;
    }
    use cockpit_repository::{PromotionRead, ordinary_archived_governance_inventory};
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let id = "WI-918028-v9-8-7-provider";
    for (kind, expected) in [
        ("full", "awaiting_merge_close"),
        ("abbreviated", "awaiting_merge_close"),
        ("different-heads", "closure_missing"),
        ("detached", "awaiting_merge_close"),
        ("detached-merge", "awaiting_merge_close"),
        ("detached-without-default", "closure_missing"),
        ("post-finalization-drift", "closure_missing"),
    ] {
        let directory = complete_resource_archive(id);
        let root = directory.path().canonicalize().unwrap();
        let contract_path = root.join(format!(".ai/work-items/archive/{id}.contract.json"));
        let contract_bytes = fs::read(contract_path).unwrap();
        let contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
        let base = contract["baseRevision"].as_str().unwrap();
        let context = &contract["resourceContext"];
        let branch = context["branch"].as_str().unwrap();
        git(&root, &["branch", "-M", branch]);
        git(&root, &["update-ref", "refs/remotes/origin/main", base]);
        git(
            &root,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        write_governance_fixture_documents(&root, &[id]);
        let evidence = format!(".ai/evidence/{id}.verification.json");
        let finalize = format!(".ai/decisions/{id}.finalize.json");
        let verification: Value =
            serde_json::from_slice(&fs::read(root.join(&evidence)).unwrap()).unwrap();
        let observer = RuntimeContext {
            protocol_version: 1,
            runtime_version: verification["runtimeVersion"].as_str().unwrap().to_owned(),
            runtime_digest: verification["runtimeDigest"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap(),
        };
        for (page, state) in PARITY_PAGES
            .into_iter()
            .zip(["In progress", "进行中", "進行中"])
        {
            fs::write(
                root.join(page),
                format!("| {id} | {state} | `{evidence}` `{finalize}` |\n"),
            )
            .unwrap();
        }
        commit_all(&root, "commit synthetic reviewed archive");
        let reviewed = Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        assert!(reviewed.status.success());
        let reviewed = std::str::from_utf8(&reviewed.stdout).unwrap().trim();
        let unmerged = json!({"branch":"present","worktree":"clean","pullRequest":"unmerged"});
        let mut receipt = json!({
            "schemaVersion": 1, "receiptId": "fixture-observation", "operationId": "fixture-operation",
            "repositoryId": repository_id(&root), "workItemId": id, "provider": "github",
            "runtimeDigest": observer.runtime_digest, "runtimeVersion": observer.runtime_version,
            "pullRequest": {"number": 1, "url": context["pullRequest"], "baseBranch": "main",
                "baseRemote": "origin", "baseRevision": base, "headRevision": reviewed},
            "branch": {"name": branch, "remote": "origin", "headRevision": reviewed},
            "worktree": {"worktreeId": id, "path": context["worktree"], "branch": branch, "headRevision": reviewed},
            "before": unmerged, "after": unmerged,
            "result": {"disposition":"blocked", "failureCodes":["unmerged_pull_request"], "unknownCodes":[]},
            "actor": "fixture-reviewer", "authoritySource": "isolated-fixture", "reason": "Awaiting review merge",
            "timestamp": "2026-10-01T12:00:00Z", "contractDigest": Digest::sha256_bytes(&contract_bytes),
            "resourceContext": context
        });
        let input = tempfile::NamedTempFile::new().unwrap();
        fs::write(input.path(), serde_json::to_vec(&receipt).unwrap()).unwrap();
        record_resource_finalization(&root, id, input.path(), &observer)
            .expect("record actual fixture receipt");
        let path = root.join(&finalize);
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["pullRequest"]["headRevision"], reviewed);
        if matches!(kind, "abbreviated" | "different-heads") {
            receipt = stored;
            for field in ["pullRequest", "branch", "worktree"] {
                receipt[field]["headRevision"] = json!(&reviewed[..7]);
            }
            if kind == "different-heads" {
                receipt["branch"]["headRevision"] = json!(&base[..7]);
            }
            fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        }
        commit_all(&root, "commit synthetic provider observation");
        match kind {
            "detached" | "detached-without-default" => {
                git(&root, &["checkout", "--detach", "-q"]);
            }
            "detached-merge" => {
                git(&root, &["checkout", "-qb", "fixture-tested-base", base]);
                git(
                    &root,
                    &[
                        "merge",
                        "--no-ff",
                        "-qm",
                        "test the verified provider source",
                        branch,
                    ],
                );
                git(&root, &["checkout", "--detach", "-q"]);
            }
            "post-finalization-drift" => {
                fs::write(
                    root.join("follow-up.txt"),
                    "ordinary implementation follow-up",
                )
                .unwrap();
                commit_all(&root, "record fixture drift");
            }
            _ => {}
        }
        if kind == "detached-without-default" {
            git(
                &root,
                &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
            );
        }
        let bytes = fs::read(&path).unwrap();
        let PromotionRead::Native(projected) =
            ordinary_archived_governance_inventory(&root, "9.8.7").unwrap()
        else {
            panic!("{kind}: expected a native report");
        };
        let report = &projected["ordinaryAttachedReport"];
        assert_eq!(
            governance_inventory_record(report, id)["lifecycleState"],
            expected,
            "{kind}: {report:#}"
        );
        let findings = report["findings"].as_array().unwrap();
        if expected == "awaiting_merge_close" {
            assert!(findings.is_empty(), "{kind}: {report:#}");
            assert_eq!(
                governance_inventory_record(report, id)["decisionPath"],
                finalize
            );
        } else {
            assert!(
                findings
                    .iter()
                    .any(|finding| finding["code"] == "invalid_premerge_finalize"),
                "{kind}: {report:#}"
            );
        }
        assert_eq!(
            fs::read(path).unwrap(),
            bytes,
            "{kind}: read-only observation"
        );
    }
}

pub(super) fn ordinary_archive_governance_keeps_the_selected_successor() {
    if ran_local_archive_fixture_child("ordinary_archive_governance_keeps_the_selected_successor") {
        return;
    }
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    for (archived, successor_closed, independent_close) in [
        (false, false, false),
        (false, false, true),
        (true, false, true),
        (true, true, true),
    ] {
        let (directory, predecessor, successor) = native_recovery_fixture(
            "WI-918022-v9-8-7-predecessor",
            "WI-918022-v9-8-7-successor",
            archived,
            true,
            None,
            &["src/**"],
            (independent_close.then_some(true), &[]),
        );
        let root = directory
            .path()
            .canonicalize()
            .expect("canonical fixture root");
        if archived && !successor_closed {
            fs::remove_file(root.join(format!(".ai/decisions/{successor}.close.json")))
                .expect("observe a verified archived successor before close");
        }
        write_governance_fixture_documents(&root, &[&predecessor, &successor]);
        let recovery = format!(".ai/decisions/{predecessor}.recovery.json");
        let successor_evidence = format!(".ai/evidence/{successor}.verification.json");
        for (page, implemented, recovered, pending, active) in [
            (
                PARITY_PAGES[0],
                "Implemented",
                "Recovered",
                "In progress",
                "In progress → Implemented after verified close",
            ),
            (
                PARITY_PAGES[1],
                "已实现",
                "已恢复",
                "进行中",
                "进行中 → 验证关闭后已实现",
            ),
            (
                PARITY_PAGES[2],
                "実装済み",
                "復旧済み",
                "進行中",
                "進行中 → 検証済みクローズ後に実装済み",
            ),
        ] {
            let parent_status = if successor_closed {
                recovered
            } else if independent_close {
                implemented
            } else {
                pending
            };
            let child_status = if successor_closed {
                implemented
            } else {
                active
            };
            fs::write(
                root.join(page),
                format!(
                    "| {predecessor} | {parent_status} | `.ai/evidence/{predecessor}.verification.json` `.ai/decisions/{predecessor}.close.json` `{recovery}` |\n\
                     | {successor} | {child_status} | `.ai/work-items/archive/{successor}.contract.json` `{successor_evidence}` `.ai/decisions/{successor}.finalize.json` `.ai/decisions/{successor}.close.json` |\n"
                ),
            )
            .expect("write parity rows for the exact Work Item IDs");
        }

        let report =
            || match cockpit_repository::ordinary_archived_governance_inventory(&root, "9.8.7")
                .expect("read the registered local archive scope")
            {
                cockpit_repository::PromotionRead::Native(mut projection) => {
                    projection["ordinaryAttachedReport"].take()
                }
                cockpit_repository::PromotionRead::Legacy(reason) => {
                    panic!("current archive fixture reached legacy fallback: {reason}")
                }
            };
        let result = report();
        let findings = result["findings"].as_array().expect("governance findings");
        if archived && !successor_closed {
            assert!(
                findings.iter().any(|finding| {
                    finding["workItemId"] == successor
                        && finding["code"] == "missing_terminal_decision"
                }),
                "{result:#}"
            );
            assert!(
                findings
                    .iter()
                    .all(|finding| finding["workItemId"] != predecessor),
                "{result:#}"
            );
        } else {
            assert!(findings.is_empty(), "{result:#}");
        }
        let parent = governance_inventory_record(&result, &predecessor);
        if successor_closed {
            assert_eq!(parent["lifecycleState"], "recovered");
            assert_eq!(parent["decisionPath"], recovery);
            assert_eq!(
                governance_inventory_record(&result, &successor)["lifecycleState"],
                "closed"
            );

            fs::remove_file(root.join(&successor_evidence))
                .expect("omit the successor verification record");
            let incomplete = report();
            assert_eq!(
                governance_inventory_record(&incomplete, &predecessor)["lifecycleState"],
                "closure_invalid"
            );
            assert_eq!(
                governance_inventory_record(&incomplete, &successor)["lifecycleState"],
                "closure_invalid"
            );
            let findings = incomplete["findings"].as_array().expect("findings");
            assert!(
                findings.iter().any(|finding| {
                    finding["workItemId"] == predecessor
                        && finding["code"] == "invalid_ordinary_successor_lineage"
                }),
                "{incomplete:#}"
            );
            assert!(
                findings.iter().any(|finding| {
                    finding["workItemId"] == successor && finding["code"] == "missing_evidence"
                }),
                "{incomplete:#}"
            );
        } else if independent_close {
            assert_eq!(parent["lifecycleState"], "closed");
            assert_eq!(parent["pendingSuccessorWorkItemId"], successor);
            assert_eq!(
                governance_inventory_record(&result, &successor)["lifecycleState"],
                if archived {
                    "closure_missing"
                } else {
                    "prearchive_parity_registered"
                }
            );

            let archive = format!(".ai/work-items/archive/{predecessor}");
            let evidence = format!(".ai/evidence/{predecessor}.verification.json");
            let finalize = format!(".ai/decisions/{predecessor}.finalize.json");
            let close = format!(".ai/decisions/{predecessor}.close.json");
            for (page, conditional) in PARITY_PAGES.into_iter().zip([
                "In progress → Implemented after verified close",
                "进行中 → 验证关闭后已实现",
                "進行中 → 検証済みクローズ後に実装済み",
            ]) {
                let path = root.join(page);
                let ledger = fs::read_to_string(&path).unwrap();
                let (_, child_row) = ledger.split_once('\n').unwrap();
                fs::write(&path, format!(
                    "| {predecessor} | {conditional} | `{archive}.contract.json` `{evidence}` `{finalize}` `{close}` |\n{child_row}"
                )).unwrap();
            }
            commit_all(&root, "record a late conditional parity entry");
            let before = PARITY_PAGES.map(|page| fs::read(root.join(page)).unwrap());
            let late = report();
            let parent = governance_inventory_record(&late, &predecessor);
            assert_eq!(parent["lifecycleState"], "closed", "{late:#}");
            assert_eq!(parent["pendingSuccessorWorkItemId"], successor);
            let mut paths: Vec<_> = late["findings"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|finding| {
                    finding["workItemId"] == predecessor
                        && finding["code"] == "stale_prearchive_parity_registration"
                        && finding["severity"] == "error"
                })
                .map(|finding| finding["path"].as_str().unwrap())
                .collect();
            paths.sort_unstable();
            let mut expected_paths = PARITY_PAGES;
            expected_paths.sort_unstable();
            assert_eq!(paths, expected_paths, "{late:#}");
            assert_eq!(
                PARITY_PAGES.map(|page| fs::read(root.join(page)).unwrap()),
                before
            );
            let evidence_path = root.join(&evidence);
            fs::write(&evidence_path, b"{").expect("invalidate predecessor verification JSON");
            let invalid = report();
            let parent = governance_inventory_record(&invalid, &predecessor);
            assert_eq!(parent["lifecycleState"], "closure_invalid", "{invalid:#}");
            assert!(parent.get("pendingSuccessorWorkItemId").is_none());
            assert!(
                invalid["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|finding| {
                        finding["workItemId"] == predecessor
                            && finding["code"] == "invalid_evidence"
                            && finding["path"] == evidence
                            && finding["severity"] == "error"
                    }),
                "{invalid:#}"
            );
            assert_eq!(fs::read(evidence_path).unwrap(), b"{");
        } else {
            assert_eq!(parent["lifecycleState"], "awaiting_successor_close");
            assert_eq!(parent["decisionPath"], recovery);
            assert_eq!(
                governance_inventory_record(&result, &successor)["lifecycleState"],
                "prearchive_parity_registered"
            );

            let canonical_receipt = root.join(&recovery);
            let mut previous: Value =
                serde_json::from_slice(&fs::read(&canonical_receipt).unwrap()).unwrap();
            previous["decidedAt"] = json!("2026-08-27T23:59:59Z");
            let write_previous = |receipt: &Value| {
                let digest = cockpit_protocol::digest_json(receipt).unwrap();
                let path = root.join(format!(
                    ".ai/decisions/{predecessor}.recovery.{}.json",
                    digest.as_str().strip_prefix("sha256:").unwrap()
                ));
                fs::write(&path, serde_json::to_vec(receipt).unwrap()).unwrap();
                path
            };
            let duplicate = write_previous(&previous);
            let repeated = report();
            assert_eq!(repeated["findings"], json!([]), "{repeated:#}");
            assert_eq!(
                governance_inventory_record(&repeated, &predecessor)["decisionPath"],
                recovery
            );
            assert_eq!(
                governance_inventory_record(&repeated, &predecessor)["lifecycleState"],
                "awaiting_successor_close"
            );
            fs::remove_file(duplicate).unwrap();

            previous["authoritySource"] = json!("different-fixture-authority");
            let different = write_previous(&previous);
            let unresolved = native_governance_archive_projection(&root);
            assert!(
                unresolved.get("ordinaryAttachedReport").is_none(),
                "{unresolved:#}"
            );
            fs::remove_file(different).unwrap();

            let assert_invalid_binding = || {
                let failed = report();
                assert_eq!(
                    governance_inventory_record(&failed, &predecessor)["lifecycleState"],
                    "closure_invalid"
                );
                assert!(
                    failed["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|finding| {
                            finding["workItemId"] == predecessor
                                && finding["code"] == "invalid_recovery_successor_binding"
                                && finding["path"] == recovery
                                && finding["severity"] == "error"
                        }),
                    "{failed:#}"
                );
            };
            let contract_path =
                root.join(format!(".ai/work-items/active/{successor}.contract.json"));
            let contract_bytes = fs::read(&contract_path).expect("bound successor Contract");
            let mut contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
            let other_repository = tempfile::tempdir().expect("independent fixture repository");
            contract["repositoryId"] = json!(repository_id(other_repository.path()));
            fs::write(&contract_path, serde_json::to_vec(&contract).unwrap()).unwrap();
            assert_invalid_binding();
            fs::write(&contract_path, contract_bytes).unwrap();

            let decision_path = root.join(&recovery);
            let mut decision: Value =
                serde_json::from_slice(&fs::read(&decision_path).unwrap()).unwrap();
            let absolute_label = root.join("successor-label");
            assert!(absolute_label.is_absolute());
            decision["successorWorkItemId"] = json!(absolute_label);
            fs::write(&decision_path, serde_json::to_vec(&decision).unwrap()).unwrap();
            assert_invalid_binding();
        }
    }
}

fn integrated_retirement_fixture(root: &std::path::Path, id: &str) -> Value {
    use cockpit_protocol::ActiveWorkItemRetirementRequest;
    use cockpit_repository::retire_active_work_item_with_runtime;

    start_work_item_with_options(
        root,
        id,
        "retire an integrated item",
        "record retirement without claiming verification",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["retirement records the disposition".into()],
            ..Default::default()
        },
    )
    .expect("start retirement fixture");
    retire_active_work_item_with_runtime(
        root,
        id,
        &ActiveWorkItemRetirementRequest {
            schema_version: 1,
            decision_id: "work-item-retirement".into(),
            disposition: "integrated".into(),
            successor_work_item_id: None,
            actor: "human:test".into(),
            authority_source: "explicit-user-authorization".into(),
            reason: "the changes are already on the base".into(),
            repository_id: None,
            contract_digest: None,
            summary_digest: None,
            repository_snapshot_digest: None,
        },
        &runtime(),
    )
    .expect("record retirement")
}

#[test]
fn ordinary_governance_checks_standalone_integrated_retirement() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let directory = repository();
    let root = directory.path();
    let id = "WI-918025-v9-8-7-integrated";
    let receipt = integrated_retirement_fixture(root, id);
    write_governance_fixture_documents(root, &[id]);
    let relative = format!(".ai/decisions/{id}.retirement.json");
    let receipt_path = root.join(&relative);
    for (page, status) in PARITY_PAGES
        .into_iter()
        .zip(["Retired", "已退役", "Retired"])
    {
        fs::write(
            root.join(page),
            format!("| {id} | {status} | `{relative}` `not_verified` |\n"),
        )
        .expect("write retirement parity");
    }

    let report = native_governance_archive_report(root);
    let row = governance_inventory_record(&report, id);
    assert_eq!(row["lifecycleState"], "retired", "{report:#}");
    assert_eq!(row["decisionPath"], relative);
    assert_eq!(report["findings"], json!([]), "{report:#}");

    let assert_finding = |code| {
        let report = native_governance_archive_report(root);
        assert!(
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| {
                    finding["workItemId"] == id
                        && finding["code"] == code
                        && finding["severity"] == "error"
                }),
            "{report:#}"
        );
    };
    fs::remove_file(&receipt_path).expect("remove fixture receipt");
    assert_finding("missing_retirement_receipt");

    let mut invalid = receipt;
    invalid["verificationClaim"] = json!("verified");
    fs::write(&receipt_path, serde_json::to_vec(&invalid).unwrap())
        .expect("write mismatched fixture receipt");
    assert_finding("invalid_retirement_receipt");
}

#[test]
fn ordinary_archive_governance_preserves_pending_supersession_in_all_parity_ledgers() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918023-v9-8-7-superseded",
        "WI-918024-v9-8-7-pending",
        false,
        false,
        None,
        &["src/**"],
    );
    let root = directory
        .path()
        .canonicalize()
        .expect("canonical fixture root");
    let original = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let mut decision: cockpit_protocol::RecoveryDecisionReceipt =
        serde_json::from_slice(&fs::read(original).expect("selected recovery receipt"))
            .expect("parse recovery receipt");
    decision.decision = "supersede".into();
    decision.decided_at = "2026-08-28T00:02:00Z".into();
    record_recovery_decision(
        &root,
        &predecessor,
        &serde_json::to_value(decision).expect("encode supersession request"),
        &runtime(),
    )
    .expect("record ordinary supersession");
    archive_work_item_with_runtime(&root, &predecessor, &runtime())
        .expect("archive superseded predecessor");
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/archive/{predecessor}.archive.json")))
            .expect("archived predecessor"),
    )
    .expect("archive manifest");
    let selected = manifest["supersessionDecisionPath"]
        .as_str()
        .expect("selected supersession");
    let mut earlier: Value =
        serde_json::from_slice(&fs::read(root.join(selected)).expect("selected receipt bytes"))
            .expect("selected receipt JSON");
    earlier["decidedAt"] = json!("2026-08-28T00:01:00Z");
    let digest = cockpit_protocol::digest_json(&earlier).unwrap();
    fs::write(
        root.join(format!(
            ".ai/decisions/{predecessor}.recovery.{}.json",
            digest.as_str().strip_prefix("sha256:").unwrap()
        )),
        serde_json::to_vec(&earlier).unwrap(),
    )
    .expect("write earlier supersession for the same bound successor");
    write_governance_fixture_documents(&root, &[&predecessor, &successor]);
    let write_parity = |premature_terminal| {
        for (page, pending, terminal, active) in [
            (
                PARITY_PAGES[0],
                "In progress",
                "Recovered",
                "In progress → Implemented after verified close",
            ),
            (
                PARITY_PAGES[1],
                "进行中",
                "已恢复",
                "进行中 → 验证关闭后已实现",
            ),
            (
                PARITY_PAGES[2],
                "進行中",
                "復旧済み",
                "進行中 → 検証済みクローズ後に実装済み",
            ),
        ] {
            let parent_status = if premature_terminal {
                terminal
            } else {
                pending
            };
            fs::write(root.join(page), format!(
                "| {predecessor} | {parent_status} | `.ai/evidence/{predecessor}.verification.json` `{selected}` |\n\
                 | {successor} | {active} | `.ai/work-items/archive/{successor}.contract.json` `.ai/evidence/{successor}.verification.json` `.ai/decisions/{successor}.finalize.json` `.ai/decisions/{successor}.close.json` |\n"
            )).expect("write localized parity for the bound successor");
        }
    };
    for premature_terminal in [false, true] {
        write_parity(premature_terminal);
        let report = native_governance_archive_report(&root);
        let parent = governance_inventory_record(&report, &predecessor);
        assert_eq!(
            parent["lifecycleState"], "awaiting_successor_close",
            "{report:#}"
        );
        assert_eq!(parent["decisionPath"], selected);
        assert!(parent.get("recoveredPredecessorProjection").is_none());
        assert_eq!(
            governance_inventory_record(&report, &successor)["lifecycleState"],
            "prearchive_parity_registered"
        );
        let stale = report["findings"]
            .as_array()
            .expect("governance findings")
            .iter()
            .filter(|finding| {
                finding["workItemId"] == predecessor && finding["code"] == "stale_parity_status"
            })
            .count();
        assert_eq!(stale, if premature_terminal { 3 } else { 0 }, "{report:#}");
    }
}

fn assert_retired_successor_governance(
    root: &std::path::Path,
    predecessor: &str,
    retired: &str,
    replacement: &str,
) {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    write_governance_fixture_documents(root, &[predecessor, replacement]);
    let retirement = format!(".ai/decisions/{retired}.retirement.json");
    let retired_evidence = format!(".ai/evidence/{retired}.verification.json");
    for misleading in [false, true] {
        for (page, closed, replaced, active) in [
            (
                PARITY_PAGES[0],
                "Implemented",
                "Replaced",
                "In progress → Implemented after verified close",
            ),
            (
                PARITY_PAGES[1],
                "已实现",
                "已替代",
                "进行中 → 验证关闭后已实现",
            ),
            (
                PARITY_PAGES[2],
                "実装済み",
                "Replaced",
                "進行中 → 検証済みクローズ後に実装済み",
            ),
        ] {
            let claim = if misleading {
                retired_evidence.as_str()
            } else {
                "not_verified"
            };
            fs::write(root.join(page), format!(
                "| {predecessor} | {closed} | `.ai/evidence/{predecessor}.verification.json` `.ai/decisions/{predecessor}.close.json` |\n\
                 | {retired} | {replaced} | `{retirement}` `{claim}` |\n\
                 | {replacement} | {active} | `.ai/work-items/archive/{replacement}.contract.json` `.ai/evidence/{replacement}.verification.json` `.ai/decisions/{replacement}.finalize.json` `.ai/decisions/{replacement}.close.json` |\n"
            )).expect("write localized retirement ledger with role-specific evidence");
        }
        let root = root.canonicalize().unwrap();
        let observed = cockpit_repository::ordinary_archived_governance_inventory(&root, "9.8.7")
            .expect("read the local archive gate for the verified retirement");
        let cockpit_repository::PromotionRead::Native(mut observed) = observed else {
            panic!("an independently verified retirement must not require the legacy gate");
        };
        let report = observed["ordinaryAttachedReport"].take();
        let parent = governance_inventory_record(&report, predecessor);
        assert_eq!(parent["lifecycleState"], "closed", "{report:#}");
        assert_eq!(parent["retiredSuccessorWorkItemId"], retired);
        let retired_row = governance_inventory_record(&report, retired);
        assert_eq!(retired_row["lifecycleState"], "replaced");
        assert_eq!(retired_row["decisionPath"], retirement);
        let findings = report["findings"].as_array().expect("governance findings");
        assert!(
            findings
                .iter()
                .all(|finding| finding["workItemId"] != predecessor),
            "{report:#}"
        );
        for code in [
            "missing_retirement_not_verified_projection",
            "retirement_projection_claims_verification_evidence",
        ] {
            assert_eq!(
                findings
                    .iter()
                    .filter(|finding| finding["workItemId"] == retired && finding["code"] == code)
                    .count(),
                if misleading { 3 } else { 0 },
                "{report:#}"
            );
        }
        assert!(
            !findings
                .iter()
                .any(|finding| finding["workItemId"] == retired
                    && finding["code"] == "missing_evidence"),
            "{report:#}"
        );
    }
}

pub(super) fn current_protocol_ordinary_successor_cli_matches_native_lineage() {
    if ran_local_archive_fixture_child(
        "current_protocol_ordinary_successor_cli_matches_native_lineage",
    ) {
        return;
    }
    use cockpit_protocol::ActiveWorkItemRetirementRequest;
    use cockpit_repository::{
        ordinary_successor_state::{OrdinarySuccessorState, read_direct_lineage},
        retire_active_work_item_with_runtime,
    };
    let external_citations: &[&str] = &[
        "https://example.invalid/historical-pr",
        "https://example.invalid/historical-run",
    ];
    for (expected, citations) in [
        (Some(OrdinarySuccessorState::Pending), &[][..]),
        (Some(OrdinarySuccessorState::Closed), &[][..]),
        (Some(OrdinarySuccessorState::Retired), &[][..]),
        (Some(OrdinarySuccessorState::Retired), external_citations),
        (None, &[][..]),
    ] {
        let (directory, predecessor, successor) = native_recovery_fixture(
            "WI-918019-v9-8-7-ORDINARY-PREDECESSOR",
            "WI-918020-v9-8-7-ORDINARY-SUCCESSOR",
            matches!(expected, Some(OrdinarySuccessorState::Closed) | None),
            true,
            None,
            &["src/**"],
            (Some(expected.is_some()), citations),
        );
        let root = directory.path();
        let retirement_successor = "WI-918021-RETIREMENT-SUCCESSOR";
        if expected == Some(OrdinarySuccessorState::Retired) {
            let read_active = |suffix: &str| -> Value {
                serde_json::from_slice(
                    &fs::read(
                        root.join(format!(".ai/work-items/active/{successor}.{suffix}.json")),
                    )
                    .unwrap(),
                )
                .unwrap()
            };
            let contract = read_active("contract");
            let summary = read_active("summary");
            let recovery = json!({
                "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "successor",
                "workItemId": successor, "predecessorWorkItemId": successor,
                "repositoryId": repository_id(root),
                "predecessorContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
                "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
                "successorWorkItemId": retirement_successor,
                "runtimeVersion": runtime().runtime_version, "runtimeDigest": runtime().runtime_digest,
                "actor": "human:test", "authoritySource": "explicit-user-authorization",
                "reason": "isolated replacement fixture", "evidenceRefs": [], "policyRefs": [],
                "decidedAt": "2026-09-21T00:00:00Z", "resumeCondition": "activate the bound successor"
            });
            record_recovery_decision(root, &successor, &recovery, &runtime())
                .expect("record replacement");
            let request = ActiveWorkItemRetirementRequest {
                schema_version: 1,
                decision_id: "work-item-retirement".into(),
                disposition: "replaced".into(),
                successor_work_item_id: Some(retirement_successor.into()),
                actor: "human:test".into(),
                authority_source: "explicit-user-authorization".into(),
                reason: "isolated replacement fixture".into(),
                repository_id: None,
                contract_digest: None,
                summary_digest: None,
                repository_snapshot_digest: None,
            };
            retire_active_work_item_with_runtime(root, &successor, &request, &runtime())
                .expect("retire isolated successor");
        }
        let edge = format!(".ai/decisions/{predecessor}.recovery.json");
        let recorded: Value = serde_json::from_slice(&fs::read(root.join(&edge)).unwrap()).unwrap();
        let references = recorded["evidenceRefs"].as_array().unwrap();
        for citation in citations {
            assert!(references.contains(&json!(citation)));
        }
        assert!(references.contains(&json!(format!(".ai/decisions/{predecessor}.close.json"))));
        let read = || {
            read_direct_lineage(
                root,
                &predecessor,
                &repository_id(root).to_string(),
                std::path::Path::new(&edge),
            )
        };
        let native_cli = || {
            let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let output = Command::new(env!("CARGO"))
                .current_dir(&workspace)
                .args([
                    "run",
                    "--quiet",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-repository",
                    "--bin",
                    "cockpit-ordinary-lineage",
                    "--",
                ])
                .arg(root)
                .arg(&predecessor)
                .arg(repository_id(root).to_string())
                .arg(&edge)
                .output()
                .unwrap();
            if output.status.success() {
                serde_json::from_slice::<Value>(&output.stdout).unwrap()
            } else {
                Value::Null
            }
        };
        let expected_legacy = expected.map(|state| {
            json!([
                match state {
                    OrdinarySuccessorState::Pending => "pending",
                    OrdinarySuccessorState::Closed => "closed",
                    OrdinarySuccessorState::Retired => "retired",
                },
                successor
            ])
        });
        assert_eq!(native_cli(), expected_legacy.unwrap_or(Value::Null));
        let observed = read();
        assert_eq!(observed, Ok(expected));
        if expected == Some(OrdinarySuccessorState::Retired) {
            assert_retired_successor_governance(
                root,
                &predecessor,
                &successor,
                retirement_successor,
            );
        }
        eprintln!("current protocol native lineage: {expected:?}");
        if expected == Some(OrdinarySuccessorState::Pending) {
            let summary = root.join(format!(".ai/work-items/active/{successor}.summary.json"));
            let original = fs::read(&summary).unwrap();
            let mut foreign: Value = serde_json::from_slice(&original).unwrap();
            foreign["predecessorWorkItemId"] = json!("WI-918099-FOREIGN");
            let negative = serde_json::to_vec(&foreign).unwrap();
            fs::write(&summary, &negative).unwrap();
            let rejected = read();
            assert!(
                rejected.as_ref().err().is_some_and(
                    |error| error.contains("reciprocal successor Contract and summary")
                ),
                "{rejected:?}"
            );
            assert_eq!(fs::read(&summary).unwrap(), negative);
            assert_eq!(native_cli(), Value::Null);
            eprintln!("current protocol native lineage rejects mismatched binding");
            fs::write(&summary, original).unwrap();
            assert_eq!(read(), Ok(Some(OrdinarySuccessorState::Pending)));

            let parent_close = root.join(format!(".ai/decisions/{predecessor}.close.json"));
            let original_close = fs::read(&parent_close).unwrap();
            let mut invalid_close: Value = serde_json::from_slice(&original_close).unwrap();
            invalid_close["repositoryId"] =
                json!(cockpit_core::Digest::sha256_bytes(b"foreign close fixture"));
            let invalid_close = serde_json::to_vec(&invalid_close).unwrap();
            fs::write(&parent_close, &invalid_close).unwrap();
            let rejected_close = read();
            assert!(rejected_close.is_err(), "{rejected_close:?}");
            assert_eq!(fs::read(&parent_close).unwrap(), invalid_close);
            assert_eq!(native_cli(), Value::Null);
            fs::write(&parent_close, original_close).unwrap();
            assert_eq!(read(), Ok(Some(OrdinarySuccessorState::Pending)));
        }
    }
}
