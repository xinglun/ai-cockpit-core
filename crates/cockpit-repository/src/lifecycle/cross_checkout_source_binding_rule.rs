macro_rules! current_closeout_source_binding {
    ($original:expr => $refreshed:expr, $left:ident, $right:ident => $exact_files:expr) => {{
        let $left = $original;
        let $right = $refreshed;
        current_closeout_source_binding!(
            $left.work_item_id == $right.work_item_id,
            $left.source_repository_id == $right.source_repository_id,
            $left.destination_repository_id == $right.destination_repository_id,
            $left.source_snapshot_digest == $right.source_snapshot_digest,
            $left.contract_digest == $right.contract_digest,
            $exact_files,
            $left.provider_facts == $right.provider_facts
        )
    }};
    ($original:expr => $refreshed:expr) => {
        current_closeout_source_binding!(
            $original => $refreshed, original, refreshed => original.files == refreshed.files
        )
    };
    (
        $work_item_matches:expr,
        $source_repository_matches:expr,
        $destination_repository_matches:expr,
        $source_snapshot_matches:expr,
        $contract_matches:expr,
        $file_bytes_match:expr,
        $provider_facts_match:expr
    ) => {
        $work_item_matches
            && $source_repository_matches
            && $destination_repository_matches
            && $source_snapshot_matches
            && $contract_matches
            && $file_bytes_match
            && $provider_facts_match
    };
}

macro_rules! historical_diagnostic_is_compared {
    ($exact_local_archive_observation:expr) => {
        !$exact_local_archive_observation
    };
}

pub(super) use current_closeout_source_binding;
pub(super) use historical_diagnostic_is_compared;

#[cfg(test)]
mod tests {
    use super::super::{CloseoutRecoveryFile, CloseoutRecoveryPlanFacts};
    use cockpit_core::Digest;
    use cockpit_protocol::{WorkItemEvidenceFreshness, WorkItemStatusSnapshot};
    use std::collections::{BTreeMap, BTreeSet};

    fn plan() -> CloseoutRecoveryPlanFacts {
        let source_snapshot_digest = Digest::sha256_bytes(b"source snapshot");
        CloseoutRecoveryPlanFacts {
            work_item_id: "WI-A".into(),
            source_repository_id: "source".into(),
            destination_repository_id: "destination".into(),
            source_status: WorkItemStatusSnapshot {
                schema_version: 1,
                repository_id: "source".into(),
                work_item_id: "WI-A".into(),
                base_commit: "base".into(),
                branch: None,
                lifecycle_phase: "closed".into(),
                governance_state: "verified".into(),
                activity_health: "stable".into(),
                blocking: false,
                human_decision_required: false,
                progress_facts: BTreeMap::new(),
                blockers: Vec::new(),
                missing_evidence: Vec::new(),
                dependencies: Vec::new(),
                human_decisions: Vec::new(),
                risks: Vec::new(),
                verification: "verified".into(),
                completion_domains: BTreeMap::new(),
                governance_permissions: Vec::new(),
                source_digests: BTreeMap::new(),
                unknowns: Vec::new(),
                raw_scanner_unknowns: Vec::new(),
                material_manifest_digest: None,
                review_receipt_digest: None,
                review_assurance: None,
                effective_unknowns: Vec::new(),
                diagnostics: Vec::new(),
                snapshot_digest: source_snapshot_digest.clone(),
                evidence_freshness: WorkItemEvidenceFreshness {
                    state: "current".into(),
                    reason: "fixture".into(),
                },
                last_verification_at: None,
                updated_at: None,
                safe_actions: Vec::new(),
                action_explanation: None,
                task_authorization: None,
                status_digest: Digest::sha256_bytes(b"source status"),
                historical: true,
            },
            source_snapshot_digest,
            destination_snapshot_digest: Digest::sha256_bytes(b"destination snapshot"),
            contract_digest: Digest::sha256_bytes(b"contract"),
            files: vec![CloseoutRecoveryFile {
                path: "file".into(),
                bytes: b"original bytes".to_vec(),
            }],
            existing_files: BTreeSet::new(),
            provider_facts: serde_json::json!({"provider":"github","revision":"original"}),
        }
    }

    #[test]
    fn exact_source_binding_requires_all_seven_fields_but_not_destination_state() {
        let original = plan();
        assert!(super::current_closeout_source_binding!(&original => &plan()));
        let changes: [fn(&mut CloseoutRecoveryPlanFacts); 8] = [
            |facts| facts.work_item_id = "WI-B".into(),
            |facts| facts.source_repository_id = "other source".into(),
            |facts| facts.destination_repository_id = "other destination".into(),
            |facts| facts.source_snapshot_digest = Digest::sha256_bytes(b"changed source snapshot"),
            |facts| facts.contract_digest = Digest::sha256_bytes(b"changed contract"),
            |facts| facts.files[0].path = "other file".into(),
            |facts| facts.files[0].bytes.push(0),
            |facts| facts.provider_facts["revision"] = serde_json::json!("changed"),
        ];
        for change in changes {
            let mut refreshed = plan();
            change(&mut refreshed);
            assert!(!super::current_closeout_source_binding!(&original => &refreshed));
        }
        let mut destination_changed = plan();
        destination_changed.destination_snapshot_digest =
            Digest::sha256_bytes(b"changed destination snapshot");
        destination_changed.existing_files.insert("file".into());
        assert!(super::current_closeout_source_binding!(&original => &destination_changed));
    }
}
