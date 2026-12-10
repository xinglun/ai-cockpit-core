use cockpit_core::Digest;
use cockpit_protocol::{ActiveWorkItemRetirementRequest, RecoveryDecisionReceipt, RuntimeContext};
use cockpit_repository::{
    WorkItemStartOptions, attach, check_documentation_status_consistency, outcome_v2_with_runtime,
    record_recovery_decision, retire_active_work_item_with_runtime, start_work_item_with_options,
    status_with_runtime,
};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;

fn run(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("repository");
    run(directory.path(), &["init", "-q"]);
    attach(directory.path()).expect("attach");
    directory
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"test-runtime"),
    }
}

fn start_options() -> WorkItemStartOptions {
    WorkItemStartOptions {
        authority: "authorized".into(),
        acceptance_criteria: vec!["retirement remains explicit".into()],
        ..Default::default()
    }
}

fn request(disposition: &str) -> ActiveWorkItemRetirementRequest {
    ActiveWorkItemRetirementRequest {
        schema_version: 1,
        decision_id: "work-item-retirement".into(),
        disposition: disposition.into(),
        successor_work_item_id: None,
        actor: "human:test".into(),
        authority_source: "explicit-user-authorization".into(),
        reason: "delivery is already represented on the synchronized base".into(),
        repository_id: None,
        contract_digest: None,
        summary_digest: None,
        repository_snapshot_digest: None,
    }
}

fn write_retirement_projection(root: &Path, work_item: &str, status: &str) {
    let documents = root.join("docs/work-items");
    let ledgers = root.join("docs/reference");
    fs::create_dir_all(&documents).expect("create test documentation");
    fs::create_dir_all(&ledgers).expect("create test parity ledgers");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            documents.join(format!("{work_item}{suffix}.md")),
            format!(
                "---\nworkItemId: {work_item}\nstatus: {status}\nlastVerifiedBy: {work_item}\n---\n"
            ),
        )
        .expect("write test projection");
        fs::write(
            ledgers.join(format!("reference-parity{suffix}.md")),
            format!("| Work Item | Status |\n| --- | --- |\n| {work_item} | Historical |\n"),
        )
        .expect("write test ledger");
    }
}

#[test]
fn integrated_retirement_preserves_bytes_without_claiming_verification() {
    let directory = repository();
    let id = "WI-918001-RETIRE-INTEGRATED";
    start_work_item_with_options(
        directory.path(),
        id,
        "retire an already integrated work item",
        "remove stale active state without claiming verification",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start");
    let active_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    let original_contract = fs::read(&active_contract).expect("active contract");

    let receipt = retire_active_work_item_with_runtime(
        directory.path(),
        id,
        &request("integrated"),
        &runtime(),
    )
    .expect("retire");

    assert_eq!(receipt["disposition"], json!("integrated"));
    assert_eq!(receipt["verificationClaim"], json!("not_verified"));
    assert!(!active_contract.exists());
    let archived_contract = directory
        .path()
        .join(format!(".ai/work-items/archive/{id}.contract.json"));
    assert_eq!(
        fs::read(archived_contract).expect("archive"),
        original_contract
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/work-items/archive/{id}.archive.json")),
        )
        .expect("manifest"),
    )
    .expect("manifest JSON");
    assert_eq!(manifest["state"], json!("retired"));
    assert_eq!(manifest["retirementDisposition"], json!("integrated"));
    let outcome = outcome_v2_with_runtime(directory.path(), id, &runtime()).expect("outcome");
    assert_eq!(outcome.historical_status.as_deref(), Some("retired"));
    assert_eq!(
        outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    let repository_status =
        status_with_runtime(directory.path(), Some(&runtime())).expect("status");
    assert!(
        !repository_status
            .readiness
            .blockers
            .iter()
            .any(|reason| reason == "active_work_items_present")
    );
    write_retirement_projection(directory.path(), id, "historical");
    check_documentation_status_consistency(directory.path())
        .expect("native retirement may retain historical documentation");
    let receipt_path = directory
        .path()
        .join(format!(".ai/decisions/{id}.retirement.json"));
    let receipt_bytes = fs::read(&receipt_path).expect("generated retirement receipt");
    fs::remove_file(&receipt_path).expect("remove receipt in negative case");
    let error = check_documentation_status_consistency(directory.path())
        .expect_err("retirement projection requires its bound receipt");
    assert!(error.contains("retirement"), "{error}");
    fs::write(&receipt_path, receipt_bytes).expect("restore generated receipt");

    write_retirement_projection(directory.path(), id, "implemented");
    let error = check_documentation_status_consistency(directory.path())
        .expect_err("retirement does not establish verified implementation");
    assert!(error.contains("verification"), "{error}");
}

#[test]
fn stale_binding_is_rejected_before_any_archive_write() {
    let directory = repository();
    let id = "WI-RETIRE-STALE";
    start_work_item_with_options(
        directory.path(),
        id,
        "reject stale retirement input",
        "do not partially retire a stale active item",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start");
    let active = directory.path().join(".ai/work-items/active");
    let before = fs::read_dir(&active).expect("active directory").count();
    let mut stale = request("integrated");
    stale.repository_id = Some("sha256:foreign".into());

    let error = retire_active_work_item_with_runtime(directory.path(), id, &stale, &runtime())
        .expect_err("foreign binding must fail closed");
    assert!(error.to_string().contains("repository identity"));
    assert_eq!(
        fs::read_dir(&active).expect("active directory").count(),
        before
    );
    assert!(
        !directory
            .path()
            .join(format!(".ai/work-items/archive/{id}.archive.json"))
            .exists()
    );
}

#[test]
fn replacement_requires_an_existing_explicit_successor() {
    let directory = repository();
    let id = "WI-RETIRE-REPLACED";
    start_work_item_with_options(
        directory.path(),
        id,
        "require a real replacement",
        "do not silently create a successor while retiring",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start");
    let mut replacement = request("replaced");
    replacement.successor_work_item_id = Some("WI-REPLACEMENT".into());

    let error =
        retire_active_work_item_with_runtime(directory.path(), id, &replacement, &runtime())
            .expect_err("missing successor must fail closed");
    assert!(error.to_string().contains("successor"));
    assert!(
        directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json"))
            .exists()
    );
}

#[test]
fn replacement_outcome_allows_only_its_bound_successor_to_activate() {
    check_replacement_closeout(None);
}

#[test]
fn replacement_closeout_uses_the_configured_github_or_gitlab_base() {
    check_replacement_closeout(Some((
        "github",
        "https://github.com/example/synthetic",
        "pull",
        "master",
    )));
    check_replacement_closeout(Some((
        "gitlab",
        "https://git.example.test/example/group/synthetic",
        "-/merge_requests",
        "develop",
    )));
}

fn check_replacement_closeout(host: Option<(&str, &str, &str, &str)>) {
    let directory = repository();
    let predecessor = "WI-918002-RETIRE-BOUND-PREDECESSOR";
    let successor = "WI-RETIRE-BOUND-SUCCESSOR";
    start_work_item_with_options(
        directory.path(),
        predecessor,
        "replace stale setup",
        "preserve predecessor",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start predecessor");
    let context = |branch: &str, number| {
        host.map(|(provider, project, marker, base)| {
            cockpit_protocol::ResourceFinalizationContext {
                branch: branch.into(),
                worktree: directory.path().display().to_string(),
                base_branch: base.into(),
                base_remote: "upstream".into(),
                provider: provider.into(),
                pull_request: format!("{project}/{marker}/{number}"),
            }
        })
    };
    if let Some(context) = context("topic/previous", 17) {
        cockpit_repository::plan_resource_finalization_with_runtime(
            directory.path(),
            predecessor,
            &context,
            &runtime(),
        )
        .expect("bind predecessor review");
    }
    let active = directory.path().join(".ai/work-items/active");
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{predecessor}.contract.json"))).expect("contract"),
    )
    .expect("contract JSON");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{predecessor}.summary.json"))).expect("summary"),
    )
    .expect("summary JSON");
    let recovery = RecoveryDecisionReceipt {
        schema_version: 1,
        decision_id: "work-item-recovery".into(),
        decision: "successor".into(),
        work_item_id: predecessor.into(),
        repository_id: cockpit_repository::repository_id(directory.path()).to_string(),
        predecessor_work_item_id: predecessor.into(),
        predecessor_contract_digest: cockpit_protocol::digest_json(&contract)
            .expect("contract digest"),
        predecessor_summary_digest: cockpit_protocol::digest_json(&summary)
            .expect("summary digest"),
        predecessor_outcome_digest: None,
        predecessor_events_digest: None,
        predecessor_archive_manifest_digest: None,
        successor_work_item_id: Some(successor.into()),
        successor_binding_mode: None,
        current_contract_digest: None,
        predecessor_verification_evidence_digest: None,
        predecessor_finalization_contract_digest: None,
        runtime_version: runtime().runtime_version,
        runtime_digest: runtime().runtime_digest,
        actor: "human:test".into(),
        authority_source: "explicit-user-authorization".into(),
        reason: "replace before verification".into(),
        evidence_refs: Vec::new(),
        policy_refs: Vec::new(),
        decided_at: "2026-09-21T00:00:00Z".into(),
        resume_condition: "activate the bound successor".into(),
    };
    record_recovery_decision(
        directory.path(),
        predecessor,
        &serde_json::to_value(recovery).expect("recovery JSON"),
        &runtime(),
    )
    .expect("record successor");
    let mut replacement = request("replaced");
    replacement.successor_work_item_id = Some(successor.into());
    retire_active_work_item_with_runtime(directory.path(), predecessor, &replacement, &runtime())
        .expect("retire predecessor");
    let outcome_path = directory
        .path()
        .join(format!(".ai/work-items/archive/{predecessor}.outcome.json"));
    let outcome = fs::read(&outcome_path).expect("retirement outcome");
    fs::write(&outcome_path, br#"{"state":"foreign"}"#).expect("tamper outcome");
    let plan = cockpit_repository::superseded_review::superseded_review_plan(
        directory.path(),
        predecessor,
    )
    .unwrap();
    assert_eq!(
        plan.reason(),
        cockpit_repository::superseded_review::ReviewPlanReason::ReplacementRecordInvalid
    );
    assert!(plan.targets().is_none());
    let error = start_work_item_with_options(
        directory.path(),
        successor,
        "repair lifecycle boundary",
        "reject foreign outcome",
        &["src/**".into()],
        &start_options(),
    )
    .expect_err("unbound replacement Outcome must not activate the successor");
    assert!(
        error
            .to_string()
            .contains("predecessor_outcome_presence_mismatch")
    );
    fs::write(&outcome_path, outcome).expect("restore outcome");
    let start = start_work_item_with_options(
        directory.path(),
        successor,
        "repair lifecycle boundary",
        "activate bound successor",
        &["src/**".into()],
        &start_options(),
    )
    .expect("activate successor after bound retirement Outcome");
    let started = serde_json::to_value(start).expect("start receipt");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let preflight = cockpit_repository::preflight_work_item_with_runtime_report(
        directory.path(),
        &contract,
        &runtime(),
    )
    .expect("successor preflight");
    let preflight = serde_json::to_value(preflight).expect("preflight receipt");
    let entry = &preflight["executionChecklist"]["supersededReviewCloseout"];
    assert_eq!(entry["predecessorWorkItemId"], predecessor);
    assert_eq!(entry["reason"], "provider_context_missing");
    assert!(entry.get("oldReviewUrl").is_none());
    assert_eq!(
        entry,
        &started["startAdvisory"]["executionChecklist"]["supersededReviewCloseout"]
    );
    let plan = cockpit_repository::superseded_review::visible_superseded_review_plan(
        directory.path(),
        predecessor,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        plan.reason(),
        cockpit_repository::superseded_review::ReviewPlanReason::ProviderContextMissing
    );
    assert!(plan.targets().is_none());
    if let Some((_, project, marker, _)) = host {
        let context = context("topic/replacement", 18).unwrap();
        cockpit_repository::plan_resource_finalization_with_runtime(
            directory.path(),
            successor,
            &context,
            &runtime(),
        )
        .expect("bind successor review");
        let read_plan = || {
            cockpit_repository::superseded_review::superseded_review_plan(
                directory.path(),
                predecessor,
            )
            .unwrap()
        };
        use cockpit_repository::superseded_review::ReviewPlanReason;
        assert_eq!(
            read_plan().reason(),
            ReviewPlanReason::RemoteBindingUnavailable
        );
        run(
            directory.path(),
            &["remote", "add", "upstream", &format!("{project}.git")],
        );
        let candidate = read_plan();
        let caller = cockpit_protocol::TaskAuthorizationCaller {
            schema_version: 1,
            actor: "agent:synthetic-review".into(),
            authority_source: "repository_fixture".into(),
            assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
        };
        let permit = cockpit_repository::superseded_review::authorize_superseded_review_close(
            directory.path(),
            &candidate,
            &runtime(),
            &caller,
        )
        .expect("evaluate authorization independently from local readiness");
        assert!(permit.is_none());
        assert!(
            !directory
                .path()
                .join(".git/cockpit-review-close-attempts")
                .exists()
        );
        let (old, new) = candidate
            .targets()
            .expect("verified repository-bound review identities");
        assert_eq!(old.url(), format!("{project}/{marker}/17"));
        assert_eq!(new.url(), format!("{project}/{marker}/18"));
        let preflight = cockpit_repository::preflight_work_item_with_runtime_report(
            directory.path(),
            &contract,
            &runtime(),
        )
        .unwrap();
        let preflight = serde_json::to_value(preflight).unwrap();
        let row = &preflight["executionChecklist"]["supersededReviewCloseout"];
        assert_eq!(row["reason"], "check_provider_status");
        assert_eq!(row["oldReviewUrl"], old.url());
        assert_eq!(row["replacementReviewUrl"], new.url());
        run(
            directory.path(),
            &[
                "remote",
                "set-url",
                "upstream",
                "https://foreign.example.test/sample/other.git",
            ],
        );
        let invalid = read_plan();
        assert_eq!(invalid.reason(), ReviewPlanReason::RemoteBindingUnavailable);
        assert!(invalid.targets().is_none());
    }
    write_retirement_projection(directory.path(), predecessor, "historical");
    check_documentation_status_consistency(directory.path())
        .expect("native replacement may retain historical documentation");
}

#[test]
fn replacement_rejects_duplicate_active_and_archived_successors() {
    let directory = repository();
    let id = "WI-RETIRE-DUPLICATE";
    let successor_id = "WI-RETIRE-SUCCESSOR";
    start_work_item_with_options(
        directory.path(),
        id,
        "reject duplicate successors",
        "do not choose one successor when active and archived copies exist",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start predecessor");
    start_work_item_with_options(
        directory.path(),
        successor_id,
        "successor",
        "successor is explicitly linked",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start successor");
    let successor_active = directory.path().join(format!(
        ".ai/work-items/active/{successor_id}.contract.json"
    ));
    let mut successor: serde_json::Value =
        serde_json::from_slice(&fs::read(&successor_active).expect("successor contract"))
            .expect("successor JSON");
    successor["predecessorWorkItemId"] = json!(id);
    fs::write(
        &successor_active,
        serde_json::to_vec_pretty(&successor).expect("successor bytes"),
    )
    .expect("rewrite successor");
    let successor_archive = directory.path().join(format!(
        ".ai/work-items/archive/{successor_id}.contract.json"
    ));
    fs::create_dir_all(successor_archive.parent().expect("archive parent"))
        .expect("archive directory");
    fs::copy(&successor_active, &successor_archive).expect("duplicate successor");

    let mut replacement = request("replaced");
    replacement.successor_work_item_id = Some(successor_id.into());
    let error =
        retire_active_work_item_with_runtime(directory.path(), id, &replacement, &runtime())
            .expect_err("duplicate successor must fail closed");
    assert!(error.to_string().contains("duplicate"));
    assert!(
        directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json"))
            .exists()
    );
    assert!(
        !directory
            .path()
            .join(format!(".ai/work-items/archive/{id}.archive.json"))
            .exists()
    );
}

#[cfg(unix)]
#[test]
fn replacement_rejects_a_symlinked_successor_contract() {
    use std::os::unix::fs::symlink;

    let directory = repository();
    let id = "WI-RETIRE-SYMLINK";
    let successor_id = "WI-RETIRE-SYMLINK-SUCCESSOR";
    start_work_item_with_options(
        directory.path(),
        id,
        "reject symlink successor",
        "do not follow a successor Contract outside the repository",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start predecessor");
    let successor_path = directory.path().join(format!(
        ".ai/work-items/active/{successor_id}.contract.json"
    ));
    symlink("/tmp/foreign-successor-contract.json", &successor_path).expect("symlink successor");
    let mut replacement = request("replaced");
    replacement.successor_work_item_id = Some(successor_id.into());

    let error =
        retire_active_work_item_with_runtime(directory.path(), id, &replacement, &runtime())
            .expect_err("symlink successor must fail closed");
    assert!(error.to_string().contains("regular non-symlink"));
    assert!(
        directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json"))
            .exists()
    );
}

#[test]
fn retirement_does_not_move_another_work_items_variant_artifact() {
    let directory = repository();
    let retired_id = "WI-RETIRE-VARIANT-A";
    let retained_id = "WI-RETIRE-VARIANT-B";
    for id in [retired_id, retained_id] {
        start_work_item_with_options(
            directory.path(),
            id,
            "retire an explicitly selected Work Item",
            "preserve unrelated active evidence",
            &["src/**".into()],
            &start_options(),
        )
        .expect("start");
    }
    let unrelated_variant = directory.path().join(format!(
        ".ai/work-items/active/{retained_id}.outcome.attempt.json"
    ));
    fs::write(&unrelated_variant, br#"{"state":"failed"}"#).expect("variant artifact");

    retire_active_work_item_with_runtime(
        directory.path(),
        retired_id,
        &request("integrated"),
        &runtime(),
    )
    .expect("retire selected Work Item");

    assert!(unrelated_variant.is_file());
    assert!(
        !directory
            .path()
            .join(format!(
                ".ai/work-items/archive/{retired_id}.outcome.attempt.json"
            ))
            .exists()
    );
}

#[test]
fn legacy_unjournaled_retirement_preserves_fragment_for_evidence_review() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RETIRE-INTERRUPTION";
    start_work_item_with_options(
        root,
        id,
        "retire an integrated synthetic Work Item",
        "retry after an interrupted retirement write",
        &["src/**".into()],
        &start_options(),
    )
    .expect("start synthetic Work Item");
    let independent = "WI-RETIRE-UNRELATED-DOCS";
    start_work_item_with_options(
        root,
        independent,
        "retire independent documentation work",
        "confirm unrelated existing work can still finish",
        &["docs/**".into()],
        &start_options(),
    )
    .expect("start independently scoped synthetic Work Item");
    let active = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let archived = root.join(format!(".ai/work-items/archive/{id}.contract.json"));
    let original = fs::read(&active).expect("original Contract");
    fs::create_dir_all(archived.parent().unwrap()).expect("archive directory");
    fs::rename(&active, &archived).expect("model the first durable move before interruption");
    let summary = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let original_summary = fs::read(&summary).expect("original Summary");
    for _ in 0..2 {
        let error =
            retire_active_work_item_with_runtime(root, id, &request("integrated"), &runtime())
                .expect_err("unbound split cannot become a completed archive");
        let diagnostic = error.to_string();
        assert!(
            diagnostic.contains("archive_unjournaled_fragment_preserved"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains("git --no-optional-locks status --short"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains(&format!(".ai/work-items/archive/{id}.contract.json")),
            "{diagnostic}"
        );
        assert_eq!(fs::read(&archived).expect("retained Contract"), original);
        assert_eq!(
            fs::read(&summary).expect("retained Summary"),
            original_summary
        );
        assert!(
            !active.exists(),
            "must not overwrite or fabricate the old active Contract"
        );
        assert!(
            !root
                .join(format!(".ai/work-items/archive/{id}.archive.json"))
                .exists()
        );
        assert!(
            !root
                .join(format!(".ai/decisions/{id}.retirement.json"))
                .exists()
        );
    }
    retire_active_work_item_with_runtime(root, independent, &request("integrated"), &runtime())
        .expect("independent existing Work Item can retire while the legacy fragment is held");
}
