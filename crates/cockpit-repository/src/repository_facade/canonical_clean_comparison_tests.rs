use super::*;
use crate::material_review::{
    MaterialReviewEntry, MaterialReviewRequest, MaterialScannerAssessment,
};
use crate::rust_material::MaterialUnknownCause;
use cockpit_git::{ChangeContentState, ChangeEvidence, ChangeKind};
const SCANNER_SEMANTIC_VERSION: &str = "isolated-fixture";
const ANALYSIS_TARGET_SEMANTIC_PROFILE: &str = "isolated-fixture";
#[test]
fn canonical_clean_comparison_discharge_keeps_exact_proof_boundaries() {
    let change = ChangeEvidence {
        path: "crates/material.rs".into(),
        kind: ChangeKind::Modified,
        added_lines: Vec::from(["    let token_count = 2;".into()]),
        added_line_origins: vec![cockpit_git::AddedLineOrigin {
            after_line: 2,
            hunk_index: 0,
        }],
        removed_lines: vec!["    let count = 1;".into()],
        after_text: None,
        content_state: ChangeContentState::Text,
    };
    assert_eq!(
        rust_material::diagnose_rust_material(&change).unknown_cause,
        Some(MaterialUnknownCause::MissingCompleteSource)
    );
    let digest = Digest::sha256_bytes(b"isolated canonical inspection fixture");
    let request = MaterialReviewRequest {
        schema_version: 1,
        repository_id: "fixture-repository".into(),
        work_item_id: "WI-CLEAN-COMPARISON-FIXTURE".into(),
        contract_digest: digest.clone(),
        immutable_contract_base_revision: "base".into(),
        source_snapshot_digest: digest.clone(),
        material_manifest_digest: digest.clone(),
        scanner_semantic_version: SCANNER_SEMANTIC_VERSION.into(),
        analysis_implementation_digest: digest.clone(),
        analysis_target_semantic_profile: ANALYSIS_TARGET_SEMANTIC_PROFILE.into(),
        material_inspection_review_profile_digest: None,
        effective_policy_digest: digest.clone(),
        entries: vec![MaterialReviewEntry {
            path: change.path.clone(),
            kind: "modified".into(),
            content_state: "text".into(),
            scanner_assessment: MaterialScannerAssessment::Clean,
            unknown_cause: None,
            reviewable: false,
            changed_hunk_digest: cockpit_protocol::digest_json(&(
                &change.added_lines,
                change
                    .added_line_origins
                    .iter()
                    .map(|origin| (origin.after_line, origin.hunk_index))
                    .collect::<Vec<_>>(),
                &change.removed_lines,
            ))
            .unwrap(),
            after_blob_digest: Some(digest.clone()),
        }],
        raw_unknown_codes: Vec::new(),
        finding_codes: Vec::new(),
        test_finding_review_receipt: None,
        test_finding_review_plan: None,
        blocked_by_finding: false,
        review_enabled: false,
        review_diagnostic: None,
        request_digest: digest.clone(),
        reviewed_source_head: "a".repeat(40),
    };
    let snapshot = RepositorySnapshot {
        root: ".".into(),
        git_root: ".".into(),
        head: Some(request.reviewed_source_head.clone()),
        changed_paths: vec![change.path.clone()],
        change_evidence: vec![change],
        git_calls: 0,
        tree_digest: digest.to_string(),
        diff_digest: digest.to_string(),
        dependency_fingerprint: digest.to_string(),
        files_read: 0,
        files_hashed: 0,
        bytes_read: 0,
        bytes_hashed: 0,
        source_tree_digest: None,
    };
    assert!(comparison_material_is_completely_inspected(
        &snapshot, &request
    ));
    let mut foreign = snapshot.clone();
    foreign.head = Some("b".repeat(40));
    assert!(!comparison_material_is_completely_inspected(
        &foreign, &request
    ));
    for field in ["missing", "path", "kind", "hunk", "cause", "blob"] {
        let mut invalid = request.clone();
        match field {
            "missing" => invalid.entries.clear(),
            "path" => invalid.entries[0].path = "crates/other.rs".into(),
            "kind" => invalid.entries[0].kind = "added".into(),
            "hunk" => invalid.entries[0].changed_hunk_digest = Digest::sha256_bytes(b"other hunk"),
            "cause" => {
                invalid.entries[0].unknown_cause = Some(MaterialUnknownCause::ParseUnavailable)
            }
            "blob" => invalid.entries[0].after_blob_digest = None,
            _ => unreachable!(),
        }
        assert!(
            !comparison_material_is_completely_inspected(&snapshot, &invalid),
            "{field}"
        );
    }
    for assessment in [
        MaterialScannerAssessment::Finding,
        MaterialScannerAssessment::Unknown,
    ] {
        let mut invalid = request.clone();
        invalid.entries[0].scanner_assessment = assessment;
        assert!(!comparison_material_is_completely_inspected(
            &snapshot, &invalid
        ));
    }
    for state in [
        ChangeContentState::Binary,
        ChangeContentState::TooLarge,
        ChangeContentState::Unavailable,
    ] {
        let mut invalid = snapshot.clone();
        invalid.change_evidence[0].content_state = state;
        assert!(!comparison_material_is_completely_inspected(
            &invalid, &request
        ));
    }
    let mut wrong_origin = snapshot.clone();
    wrong_origin.change_evidence[0].added_line_origins[0].after_line += 1;
    assert!(!comparison_material_is_completely_inspected(
        &wrong_origin,
        &request
    ));
    let mut extra = snapshot.clone();
    let mut extra_change = extra.change_evidence[0].clone();
    extra_change.path = "crates/uninspected.rs".into();
    extra.change_evidence.push(extra_change);
    assert!(!comparison_material_is_completely_inspected(
        &extra, &request
    ));
    let mut unknown = request.clone();
    unknown
        .raw_unknown_codes
        .push("repository_material_inspection_unavailable".into());
    assert!(!comparison_material_is_completely_inspected(
        &snapshot, &unknown
    ));
    let mut finding = request.clone();
    finding.blocked_by_finding = true;
    assert!(!comparison_material_is_completely_inspected(
        &snapshot, &finding
    ));
}
