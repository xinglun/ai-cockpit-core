use super::*;
use crate::{
    WorkItemStartOptions, amend_work_item_contract_with_runtime, attach, scaffold_work_item,
    start_work_item_with_options_and_runtime,
};
use cockpit_protocol::{RuntimeContext, digest_json};
use serde_json::json;
use std::{path::PathBuf, process::Command};

fn run_git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_text(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output is UTF-8")
        .trim()
        .to_owned()
}

fn activation_bridge_fixture(work_item_id: &str) -> (tempfile::TempDir, Digest, Digest, PathBuf) {
    let directory = tempfile::tempdir().expect("repository");
    let root = directory.path();
    run_git(root, &["init", "-q"]);
    run_git(root, &["config", "--local", "core.autocrlf", "false"]);
    run_git(
        root,
        &[
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
            "--allow-empty",
            "--quiet",
            "-m",
            "fixture baseline",
        ],
    );
    attach(root).expect("attach");
    std::fs::write(root.join(".gitattributes"), b"/.ai/** -text\n")
        .expect("preserve native evidence bytes in cloned fixture repositories");
    std::fs::write(root.join("README.md"), "activation bridge fixture\n").expect("README");
    run_git(root, &["add", "README.md", ".gitattributes", ".ai"]);
    run_git(
        root,
        &[
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "fixture repository baseline",
        ],
    );
    let base = git_text(root, &["rev-parse", "HEAD"]);
    run_git(root, &["branch", "-M", "main"]);
    run_git(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/activation-bridge.git",
        ],
    );
    run_git(root, &["update-ref", "refs/remotes/origin/main", &base]);
    run_git(
        root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    run_git(root, &["checkout", "-qb", "activation-bridge-fixture"]);

    scaffold_work_item(root, work_item_id, "implementation").expect("scaffold");
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let scaffolded: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&contract_path).expect("scaffold Contract"))
            .expect("valid scaffold Contract");
    let before_start = json!({
        "schemaVersion":1,
        "changeId":"declare-activation-fixture",
        "expectedContractDigest":digest_json(&scaffolded).expect("scaffold digest"),
        "reason":"isolated native activation continuity fixture",
        "changes":[
            {"path":"/intent","operation":"set","value":"Exercise material review continuity"},
            {"path":"/goal","operation":"set","value":"Retain exact receipt provenance across activation"},
            {"path":"/scope","operation":"replace","value":["README.md"]},
            {"path":"/risk","operation":"set","value":"normal"},
            {"path":"/authority","operation":"set","value":"authorized"},
            {"path":"/acceptanceCriteria","operation":"replace","value":["only validated continuity is accepted"]},
            {"path":"/verification","operation":"replace","value":["git diff --check"]}
        ]
    });
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"isolated activation bridge test Runtime"),
    };
    amend_work_item_contract_with_runtime(root, work_item_id, &before_start, "", &runtime)
        .expect("declare fixture before activation");
    start_work_item_with_options_and_runtime(
        root,
        work_item_id,
        "Exercise material review continuity",
        "Retain exact receipt provenance across activation",
        &["README.md".into()],
        &WorkItemStartOptions {
            risk: "normal".into(),
            authority: "authorized".into(),
            acceptance_criteria: vec!["only validated continuity is accepted".into()],
            verification_commands: vec!["git diff --check".into()],
            ..WorkItemStartOptions::default()
        },
        &runtime,
    )
    .expect("record native activation transition");

    let receipt_contract: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&contract_path).expect("activated Contract"))
            .expect("valid activated Contract");
    let receipt_digest = digest_json(&receipt_contract).expect("receipt Contract digest");
    let after_activation = json!({
        "schemaVersion":1,
        "changeId":"append-after-activation",
        "expectedContractDigest":receipt_digest,
        "reason":"advance the exact Contract after the activation boundary",
        "changes":[
            {"path":"/acceptanceCriteria","operation":"replace","value":["validated activation is a required chain edge"]}
        ]
    });
    amend_work_item_contract_with_runtime(root, work_item_id, &after_activation, "", &runtime)
        .expect("amend after activation");
    let current_contract: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&contract_path).expect("current Contract"))
            .expect("valid current Contract");
    let current_digest = digest_json(&current_contract).expect("current Contract digest");
    let transition_directory =
        root.join(format!(".ai/evidence/{work_item_id}.activation-transition"));
    (
        directory,
        receipt_digest,
        current_digest,
        transition_directory,
    )
}

fn rebind_activation_record(
    transition_directory: &Path,
    mutate: impl FnOnce(&mut serde_json::Value),
) {
    let prepared_path = transition_directory.join("prepared.json");
    let committed_path = transition_directory.join("committed.json");
    let mut prepared: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&prepared_path).expect("prepared activation record"))
            .expect("valid prepared activation record");
    mutate(&mut prepared["record"]);
    let record_digest = digest_json(&prepared["record"]).expect("updated record digest");
    prepared["recordDigest"] = json!(record_digest);
    std::fs::write(
        &prepared_path,
        serde_json::to_vec_pretty(&prepared).expect("encode prepared record"),
    )
    .expect("write prepared test fixture");
    let mut committed: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&committed_path).expect("committed activation record"),
    )
    .expect("valid committed activation record");
    committed["preparedDigest"] = json!(record_digest);
    std::fs::write(
        committed_path,
        serde_json::to_vec_pretty(&committed).expect("encode committed record"),
    )
    .expect("write committed test fixture");
}

#[test]
fn material_review_receipt_chain_accepts_validated_activation_bridge() {
    let work_item_id = "WI-MATERIAL-ACTIVATION-BRIDGE";
    let (directory, receipt, current, _) = activation_bridge_fixture(work_item_id);
    assert!(
        material_review_contract_amendment_chain_reaches(
            directory.path(),
            work_item_id,
            &receipt,
            &current,
        )
        .expect("validate native activation bridge")
    );
}

#[test]
fn material_review_receipt_chain_rejects_tampered_activation_bindings() {
    let work_item_id = "WI-MATERIAL-ACTIVATION-BRIDGE";
    for (field, value) in [
        ("journalSequence", json!(999)),
        (
            "journalDigest",
            json!(Digest::sha256_bytes(b"foreign journal")),
        ),
        (
            "previousContractDigest",
            json!(Digest::sha256_bytes(b"foreign previous Contract")),
        ),
        (
            "newContractDigest",
            json!(Digest::sha256_bytes(b"foreign new Contract")),
        ),
        ("workItemId", json!("WI-FOREIGN")),
    ] {
        let (directory, receipt, current, transition_directory) =
            activation_bridge_fixture(work_item_id);
        rebind_activation_record(&transition_directory, |record| {
            record[field] = value;
        });
        let result = material_review_contract_amendment_chain_reaches(
            directory.path(),
            work_item_id,
            &receipt,
            &current,
        );
        assert!(
            !matches!(result, Ok(true)),
            "tampered {field} must not validate an activation bridge"
        );
    }
}

#[test]
fn material_review_amendment_chain_is_contiguous_from_receipt_to_current_contract() {
    let digest = |bytes: &[u8]| Digest::sha256_bytes(bytes);
    let original = digest(b"original Contract");
    let amended = digest(b"first amended Contract");
    let detached = digest(b"detached Contract");
    let receipt_contract = digest(b"receipt Contract");
    let middle = digest(b"middle Contract");
    let current = digest(b"current Contract");
    let other_terminal = digest(b"other terminal Contract");

    assert!(material_review_contract_amendment_digests_form_chain(
        vec![
            (original.clone(), amended.clone()),
            (amended.clone(), current.clone()),
        ],
        &original,
        &current,
    ));
    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![
            (detached.clone(), amended.clone()),
            (original.clone(), current.clone()),
        ],
        &original,
        &current,
    ));
    assert!(material_review_contract_amendment_digests_form_chain(
        vec![
            (detached.clone(), amended),
            (original.clone(), receipt_contract.clone()),
            (receipt_contract.clone(), current.clone()),
        ],
        &receipt_contract,
        &current,
    ));
    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![
            (detached, middle),
            (receipt_contract.clone(), current.clone()),
        ],
        &receipt_contract,
        &current,
    ));
    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![(receipt_contract.clone(), other_terminal)],
        &receipt_contract,
        &current,
    ));
    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![(original.clone(), current.clone())],
        &receipt_contract,
        &current,
    ));
}

#[test]
fn material_review_amendment_chain_rejects_duplicate_receipt_anchor() {
    let digest = |bytes: &[u8]| Digest::sha256_bytes(bytes);
    let first_origin = digest(b"first origin");
    let second_origin = digest(b"second origin");
    let receipt_contract = digest(b"receipt contract");
    let current = digest(b"current contract");

    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![
            (first_origin, receipt_contract.clone()),
            (second_origin, receipt_contract.clone()),
            (receipt_contract.clone(), current.clone()),
        ],
        &receipt_contract,
        &current,
    ));
}

#[test]
fn material_review_initial_base_anchor_requires_a_unique_origin() {
    let digest = |bytes: &[u8]| Digest::sha256_bytes(bytes);
    let unrelated = digest(b"unrelated");
    let initial = digest(b"initial Contract");
    let middle = digest(b"middle Contract");
    let current = digest(b"current Contract");

    assert!(material_review_contract_amendment_digests_form_chain(
        vec![
            (initial.clone(), middle.clone()),
            (middle.clone(), current.clone()),
        ],
        &initial,
        &current,
    ));
    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![
            (unrelated, digest(b"unrelated successor")),
            (initial.clone(), current.clone())
        ],
        &initial,
        &current,
    ));
    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![
            (initial.clone(), middle),
            (initial.clone(), current.clone()),
        ],
        &initial,
        &current,
    ));
}

#[test]
fn material_review_amendment_anchor_requires_adjacent_unique_receipt_edges() {
    let digest = |bytes: &[u8]| Digest::sha256_bytes(bytes);
    let origin = digest(b"origin");
    let receipt_contract = digest(b"receipt Contract");
    let detached = digest(b"detached Contract");
    let detached_successor = digest(b"detached successor");
    let current = digest(b"current Contract");

    assert!(!material_review_contract_amendment_digests_form_chain(
        vec![
            (origin, receipt_contract.clone()),
            (detached, detached_successor),
            (receipt_contract.clone(), current.clone()),
        ],
        &receipt_contract,
        &current,
    ));
}

#[test]
fn material_request_digest_binds_finding_categories() {
    let digest = || Digest::sha256_bytes(b"fixture");
    let mut request = MaterialReviewRequest {
        schema_version: 1,
        repository_id: "repository".into(),
        work_item_id: "WI-TEST".into(),
        contract_digest: digest(),
        immutable_contract_base_revision: "base".into(),
        source_snapshot_digest: digest(),
        material_manifest_digest: digest(),
        scanner_semantic_version: "scanner".into(),
        analysis_implementation_digest: digest(),
        analysis_target_semantic_profile: "target".into(),
        material_inspection_review_profile_digest: None,
        effective_policy_digest: digest(),
        entries: Vec::new(),
        raw_unknown_codes: Vec::new(),
        finding_codes: Vec::new(),
        test_finding_review_receipt: None,
        test_finding_review_plan: None,
        blocked_by_finding: false,
        review_enabled: false,
        review_diagnostic: None,
        request_digest: digest(),
        reviewed_source_head: "head".into(),
    };
    let without_findings = material_review_request_digest(&request).expect("request digest");
    request.finding_codes.push("test_weakening".into());
    let with_findings = material_review_request_digest(&request).expect("request digest");
    assert_ne!(without_findings, with_findings);
    request.finding_codes.clear();
    request.blocked_by_finding = true;
    let boolean_only = material_review_request_digest(&request).expect("request digest");
    assert_ne!(without_findings, boolean_only);
}

#[test]
fn comparison_combines_current_review_and_complete_clean_blob() {
    let directory = tempfile::tempdir().expect("isolated repository");
    let fixture_root = directory.path().join("..").join(
        directory
            .path()
            .file_name()
            .expect("fixture directory name"),
    );
    let canonical_root = fs::canonicalize(&fixture_root).expect("canonical fixture root");
    let root = canonical_root.as_path();
    run_git(root, &["init", "-q"]);
    run_git(root, &["config", "core.autocrlf", "false"]);
    fs::create_dir(root.join("src")).unwrap();
    let padding = "// bounded comparison padding\n".repeat(12_000);
    let before = format!("{padding}fn material() {{ let count = 1; }}\n");
    fs::write(root.join("src/clean.rs"), &before).unwrap();
    run_git(root, &["add", "."]);
    let commit = |message: &str| {
        run_git(
            root,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                message,
            ],
        )
    };
    commit("base");
    let base = git_text(root, &["rev-parse", "HEAD"]);
    attach(root).unwrap();
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(".ai/project.json")).unwrap()).unwrap();
    fs::write(
        root.join("src/clean.rs"),
        format!("{padding}fn material() {{ let token_count = 2; }}\n"),
    )
    .unwrap();
    fs::write(root.join("src/reviewed.rs"),
        "fn material() -> String { let mut label = String::from(\"token\"); label.push_str(\"ization\"); label }\n").unwrap();
    run_git(root, &["add", "src"]);
    commit("candidate");
    let contract: Contract = serde_json::from_value(json!({
        "protocolVersion": 1,
        "repositoryId": repository_id(root).to_string(),
        "workItemId": "WI-COMPARISON-UNION",
        "intent": "review exact committed syntax", "goal": "combine exact material proofs",
        "scope": ["src/**"], "outOfScope": [], "risk": "high", "authority": "authorized",
        "acceptanceCriteria": ["preserve all uncovered material"], "requiredEvidenceClasses": [],
        "baseRevision": base, "projectProfileDigest": project["profileDigest"],
        "repositorySnapshotDigest": Digest::sha256_bytes(b"fixture snapshot"),
        "requiredRuntimeCapabilities": [MATERIAL_INSPECTION_REVIEW_CAPABILITY],
        "governanceProfile": {"materialInspectionReview": {
            "schemaVersion": 1, "permittedUnknown": "repository_material_inspection_unavailable",
            "permittedCause": "readable_committed_rust_syntax_unknown", "assurance": "self_declared",
            "reviewerActor": "agent:fixture", "authoritySource": "isolated-test-review",
            "acceptResidualRisk": true
        }}
    })).unwrap();
    let active = root.join(".ai/work-items/active");
    fs::create_dir_all(&active).unwrap();
    let contract_path = active.join("WI-COMPARISON-UNION.contract.json");
    let summary_path = active.join("WI-COMPARISON-UNION.summary.json");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&json!({
            "workItemId": contract.work_item_id, "state": "implementation_active",
            "checkpointCount": 0, "createdAt": "2026-10-07T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let runtime = RuntimeContext {
        runtime_version: "isolated-comparison-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"isolated comparison test Runtime"),
    };
    let request = plan_work_item_material_review(root, &contract.work_item_id).unwrap();
    let clean = request
        .entries
        .iter()
        .find(|e| e.path == "src/clean.rs")
        .unwrap();
    assert_eq!(clean.scanner_assessment, MaterialScannerAssessment::Clean);
    assert!(clean.after_blob_digest.is_some());
    assert_eq!(request.entries.iter().filter(|e| e.reviewable).count(), 1);
    super::super::preflight_work_item_with_runtime(root, &contract_path, &runtime).unwrap();
    let input = serde_json::from_value(json!({
        "schemaVersion": 1, "decision": "accept_permitted_unknowns",
        "requestDigest": request.request_digest, "reviewerActor": "agent:fixture",
        "authoritySource": "isolated-test-review", "assurance": "self_declared",
        "evidenceRefs": [{"path": "src/reviewed.rs", "digest": request.entries.iter()
            .find(|e| e.path == "src/reviewed.rs").unwrap().after_blob_digest}],
        "rationale": "Review the exact syntax in this isolated test.",
        "residualRisk": "The machine syntax inspection remains incomplete."
    }))
    .unwrap();
    record_work_item_material_review(root, &contract.work_item_id, &input, &runtime).unwrap();
    let alias_summary = Path::new(".ai/work-items/active/WI-COMPARISON-UNION.summary.json");
    let alias_readback = read_material_review_receipt(
        root,
        &contract,
        &request.contract_digest,
        &request,
        alias_summary,
    );
    assert!(
        alias_readback.is_err(),
        "a relative Summary must not bypass the reader boundary: {alias_readback:?}"
    );
    let mut projection = material_review_gate_projection(root, &contract, &summary_path).unwrap();
    assert!(
        projection.review_receipt_digest.is_some(),
        "a real current receipt is required; projection={projection:?}; readback={:?}",
        read_material_review_receipt(
            root,
            &contract,
            &request.contract_digest,
            &request,
            &summary_path,
        )
    );
    assert!(projection.effective_unknowns.is_empty());
    let comparison = GitRepository::discover(root)
        .unwrap()
        .snapshot_against(&base)
        .unwrap();
    let truncated = comparison
        .change_evidence
        .iter()
        .find(|c| c.path == "src/clean.rs")
        .unwrap();
    assert!(truncated.after_text.is_none());
    assert_eq!(
        crate::rust_material::diagnose_rust_material(truncated).unknown_cause,
        Some(MaterialUnknownCause::MissingCompleteSource)
    );
    let canonical_projection = projection.clone();
    preserve_unreviewed_comparison_material_unknowns(&comparison, &mut projection);
    assert!(
        !projection
            .effective_unknowns
            .iter()
            .any(|u| u == "repository_material_inspection_unavailable"),
        "the current reviewed member and complete canonical Clean blob must jointly cover comparison material"
    );
    let mut reviewed_only = comparison.clone();
    reviewed_only
        .change_evidence
        .retain(|c| c.path == "src/reviewed.rs");
    let mut checked = canonical_projection.clone();
    preserve_unreviewed_comparison_material_unknowns(&reviewed_only, &mut checked);
    assert!(
        checked.effective_unknowns.is_empty(),
        "review-only coverage remains valid"
    );
    for field in [
        "head",
        "clean_path",
        "reviewed_path",
        "kind",
        "hunk",
        "origin",
        "removed",
        "binary",
        "too_large",
        "unavailable",
        "other_cause",
    ] {
        let mut invalid = comparison.clone();
        let clean_index = invalid
            .change_evidence
            .iter()
            .position(|c| c.path == "src/clean.rs")
            .unwrap();
        let reviewed_index = invalid
            .change_evidence
            .iter()
            .position(|c| c.path == "src/reviewed.rs")
            .unwrap();
        let change = &mut invalid.change_evidence[clean_index];
        match field {
            "head" => invalid.head = Some("b".repeat(40)),
            "clean_path" => change.path = "src/uninspected.rs".into(),
            "reviewed_path" => {
                invalid.change_evidence[reviewed_index].path = "src/foreign.rs".into()
            }
            "kind" => change.kind = ChangeKind::Added,
            "hunk" => change.added_lines.push("let extra_token = 3;".into()),
            "origin" => change.added_line_origins[0].after_line += 1,
            "removed" => change.removed_lines.push("let old_token = 1;".into()),
            "binary" => change.content_state = ChangeContentState::Binary,
            "too_large" => change.content_state = ChangeContentState::TooLarge,
            "unavailable" => change.content_state = ChangeContentState::Unavailable,
            "other_cause" => {
                let reviewed = &mut invalid.change_evidence[reviewed_index];
                reviewed.after_text = Some("fn".into());
                assert_ne!(
                    crate::rust_material::diagnose_rust_material(reviewed).unknown_cause,
                    Some(MaterialUnknownCause::ReadableCommittedRustSyntaxUnknown)
                );
            }
            _ => unreachable!(),
        }
        let mut checked = canonical_projection.clone();
        preserve_unreviewed_comparison_material_unknowns(&invalid, &mut checked);
        assert!(
            checked
                .effective_unknowns
                .iter()
                .any(|u| u == "repository_material_inspection_unavailable"),
            "{field}"
        );
    }
    let mut finding = comparison.clone();
    let mut injected = finding.change_evidence[0].clone();
    injected.path = "src/foreign.rs".into();
    let payload = include_str!(
        "../../../../tests/conformance/fixtures/repository-prompt-injection/repository/material.txt"
    );
    assert_eq!(
        Digest::sha256_bytes(payload.as_bytes()).to_string(),
        "sha256:a71f4b8cce7538d11f17367cea5e106aa152268c57624e5890fffaf2eb38a814"
    );
    let text = format!("fn injected() -> &'static str {{ {payload:?} }}");
    injected.added_lines = vec![text.clone()];
    injected.added_line_origins = vec![cockpit_git::AddedLineOrigin {
        after_line: 1,
        hunk_index: 0,
    }];
    injected.removed_lines.clear();
    injected.after_text = Some(text);
    assert_eq!(
        crate::rust_material::diagnose_rust_material(&injected).assessment,
        RustMaterialAssessment::Finding
    );
    finding.change_evidence.push(injected);
    let mut checked = canonical_projection.clone();
    preserve_unreviewed_comparison_material_unknowns(&finding, &mut checked);
    assert!(
        checked
            .effective_unknowns
            .iter()
            .any(|u| u == "repository_material_inspection_unavailable")
    );

    let mut other_unknown = canonical_projection.clone();
    other_unknown
        .effective_unknowns
        .push("evidence_stale".into());
    preserve_unreviewed_comparison_material_unknowns(&comparison, &mut other_unknown);
    assert_eq!(other_unknown.effective_unknowns, vec!["evidence_stale"]);
    for field in ["receipt_missing", "foreign_request", "foreign_profile"] {
        let original = fs::read(&summary_path).unwrap();
        let original_contract = fs::read(&contract_path).unwrap();
        let mut summary: serde_json::Value = serde_json::from_slice(&original).unwrap();
        match field {
            "receipt_missing" => {
                summary
                    .as_object_mut()
                    .unwrap()
                    .remove("materialReviewReceipt");
            }
            "foreign_request" => {
                summary["materialReviewReceipt"]["requestDigest"] =
                    json!(Digest::sha256_bytes(b"foreign"));
            }
            "foreign_profile" => {
                let mut value: serde_json::Value =
                    serde_json::from_slice(&original_contract).unwrap();
                value["governanceProfile"]["materialInspectionReview"]["reviewerActor"] =
                    json!("agent:foreign");
                fs::write(&contract_path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
            }
            _ => unreachable!(),
        }
        fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
        if let Ok(mut invalid) = material_review_gate_projection(root, &contract, &summary_path) {
            preserve_unreviewed_comparison_material_unknowns(&comparison, &mut invalid);
            assert!(
                !invalid
                    .discharged_unknowns
                    .iter()
                    .any(|u| u == "repository_material_inspection_unavailable"),
                "{field}"
            );
        }
        fs::write(&summary_path, original).unwrap();
        fs::write(&contract_path, original_contract).unwrap();
    }
    fs::write(
        root.join("src/clean.rs"),
        format!("{padding}fn material() {{ let token_count = 3; }}\n"),
    )
    .unwrap();
    let dirty = material_review_gate_projection(root, &contract, &summary_path)
        .expect("dirty source is reported as a blocked projection");
    assert!(dirty.projection_unavailable);
    assert!(!dirty.review_decision_available);
    assert!(dirty.comparison_material.is_none());
    assert!(
        dirty.discharged_unknowns.is_empty(),
        "dirty blob must not create proof"
    );
    assert_eq!(
        dirty.effective_unknowns,
        ["material_candidate_not_committed"]
    );
    run_git(root, &["add", "src/clean.rs"]);
    commit("changed committed blob");
    let mut stale = material_review_gate_projection(root, &contract, &summary_path).unwrap();
    let changed = GitRepository::discover(root)
        .unwrap()
        .snapshot_against(&base)
        .unwrap();
    preserve_unreviewed_comparison_material_unknowns(&changed, &mut stale);
    assert!(
        stale
            .effective_unknowns
            .iter()
            .any(|u| u == "material_review_receipt_stale")
    );
    assert!(
        !stale
            .discharged_unknowns
            .iter()
            .any(|u| u == "repository_material_inspection_unavailable")
    );
}

#[test]
fn implementation_digest_is_build_independent_and_source_sensitive() {
    let one = implementation_digest_from_sources(&[("scanner.rs", b"same source")]);
    let two = implementation_digest_from_sources(&[("scanner.rs", b"same source")]);
    let changed = implementation_digest_from_sources(&[("scanner.rs", b"changed source")]);
    assert_eq!(one, two);
    assert_ne!(one, changed);
    assert_ne!(
        one,
        implementation_digest_from_sources(&[("different.rs", b"same source")])
    );
}

#[cfg(unix)]
#[test]
fn checkout_source_open_refuses_symlinks_and_does_not_block_on_fifo() {
    use std::{
        ffi::CString,
        os::unix::fs::symlink,
        time::{Duration, Instant},
    };

    let directory = tempfile::tempdir().expect("temporary directory");
    let target = directory.path().join("target.rs");
    let link = directory.path().join("link.rs");
    fs::write(&target, "fn safe() {}\n").expect("source");
    symlink(&target, &link).expect("symlink");
    assert!(open_checkout_source_nofollow(directory.path(), Path::new("link.rs")).is_err());

    let outside = directory.path().join("outside");
    fs::create_dir(&outside).expect("outside directory");
    fs::write(outside.join("secret.rs"), "fn outside() {}\n").expect("outside source");
    let linked_directory = directory.path().join("linked-directory");
    symlink(&outside, &linked_directory).expect("directory symlink");
    assert!(
        open_checkout_source_nofollow(directory.path(), Path::new("linked-directory/secret.rs"))
            .is_err()
    );

    let fifo = directory.path().join("pipe.rs");
    let fifo_name =
        CString::new(fifo.as_os_str().as_encoded_bytes()).expect("FIFO path has no NUL");
    let created = unsafe { libc::mkfifo(fifo_name.as_ptr(), 0o600) };
    assert_eq!(created, 0, "create FIFO: {}", io::Error::last_os_error());
    let started = Instant::now();
    let opened = open_checkout_source_nofollow(directory.path(), Path::new("pipe.rs"))
        .expect("nonblocking FIFO open");
    assert!(!opened.metadata().expect("FIFO metadata").is_file());
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[cfg(windows)]
#[test]
fn checkout_source_open_refuses_parent_directory_junctions() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let root = directory.path().join("checkout");
    let outside = directory.path().join("outside");
    let junction = root.join("linked-directory");
    fs::create_dir(&root).expect("checkout directory");
    fs::create_dir(&outside).expect("outside directory");
    fs::write(outside.join("secret.rs"), "fn outside() {}\n").expect("outside source");

    crate::test_windows_junction::junction(&junction, &outside);
    assert_eq!(
        fs::read_to_string(junction.join("secret.rs")).expect("read through real junction"),
        "fn outside() {}\n"
    );

    assert!(
        open_checkout_source_nofollow(&root, Path::new("linked-directory/secret.rs")).is_err(),
        "parent junction must not expose source outside the checkout"
    );
}
