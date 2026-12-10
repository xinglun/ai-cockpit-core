use super::*;
use cockpit_protocol::EvidenceClassStage;
use serde_json::{Value, json};

fn persist_contract(root: &Path, contract: &Contract) -> Digest {
    for phase in ["active", "archive"] {
        let path = root.join(format!(".ai/work-items/{phase}/WI-STAGES.contract.json"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec(contract).unwrap()).unwrap();
    }
    contract_digest(&root.join(".ai/work-items/active/WI-STAGES.contract.json")).unwrap()
}

fn fixture() -> (tempfile::TempDir, Contract, Value) {
    let directory = tempfile::tempdir().unwrap();
    let contract: Contract = serde_json::from_value(json!({
            "protocolVersion":1,"repositoryId":"stage-fixture","workItemId":"WI-STAGES",
            "intent":{"businessGoal":"bounded verification","userGoal":"finish honestly",
                "problem":"final evidence is produced later","constraints":[],"nonGoals":[],"rationale":"staged evidence"},
            "goal":"preserve completion evidence","scope":["**"],"outOfScope":[],
            "risk":"low","authority":"authorized","acceptanceCriteria":["all final classes required"],
            "requiredEvidenceClasses":["inputs","adopter"],"baseRevision":"base",
            "projectProfileDigest":Digest::sha256_bytes(b"profile"),
            "repositorySnapshotDigest":Digest::sha256_bytes(b"snapshot"),
            "governanceProfile":{"evidenceClassStages":{"schemaVersion":1,"classes":[
                {"class":"adopter","requiredFrom":"finish"}]}},
            "requiredRuntimeCapabilities":[cockpit_protocol::EVIDENCE_CLASS_STAGES_CAPABILITY]
        })).unwrap();
    contract.validate().unwrap();
    let digest = persist_contract(directory.path(), &contract);
    fs::create_dir_all(directory.path().join(".ai/evidence")).unwrap();
    fs::write(
        directory.path().join(".ai/evidence/input.txt"),
        b"input checked\n",
    )
    .unwrap();
    let summary = json!({"evidenceClasses":{
        "schemaVersion":1,
        "contractDigest":digest,
        "items":[{"class":"inputs","evidence":[{
            "type":"fixture","path":".ai/evidence/input.txt","locator":"all",
            "verification":"passed","digest":Digest::sha256_bytes(b"input checked\n")
        }]}]
    }});
    (directory, contract, summary)
}

#[test]
fn evidence_stages_execution_projection_does_not_satisfy_completion() {
    let (directory, contract, mut summary) = fixture();
    let root = directory.path();
    require_verification_custom_evidence(root, &contract, &summary).unwrap();
    for archived in [false, true] {
        assert_eq!(
            evidence_class_projection_state(root, &contract, &summary, archived).unwrap(),
            EvidenceState::Missing
        );
    }
    let mut adopter = summary["evidenceClasses"]["items"][0].clone();
    adopter["class"] = json!("adopter");
    summary["evidenceClasses"]["items"]
        .as_array_mut()
        .unwrap()
        .push(adopter);
    for archived in [false, true] {
        assert_eq!(
            evidence_class_projection_state(root, &contract, &summary, archived).unwrap(),
            EvidenceState::Complete
        );
    }
    fs::write(root.join(".ai/evidence/input.txt"), b"changed\n").unwrap();
    assert_eq!(
        evidence_class_projection_state_at(
            root,
            &contract,
            &summary,
            false,
            EvidenceClassStage::Verification
        )
        .unwrap(),
        EvidenceState::Stale
    );
    assert_eq!(
        evidence_class_projection_state(root, &contract, &summary, false).unwrap(),
        EvidenceState::Stale
    );
}

#[test]
fn evidence_stages_prerequisite_faults_remain_fail_closed() {
    for (case, expected) in [
        ("absent", EvidenceState::Missing),
        ("missing_file", EvidenceState::Missing),
        ("stale_file", EvidenceState::Stale),
        ("foreign_contract", EvidenceState::Stale),
        ("foreign_class", EvidenceState::Contradictory),
        ("duplicate", EvidenceState::Contradictory),
        ("malformed", EvidenceState::Contradictory),
        ("not_passed", EvidenceState::Missing),
        ("escape", EvidenceState::Contradictory),
        ("directory", EvidenceState::Contradictory),
    ] {
        let (directory, contract, mut summary) = fixture();
        let path = directory.path().join(".ai/evidence/input.txt");
        match case {
            "absent" => summary = json!({}),
            "missing_file" => fs::remove_file(&path).unwrap(),
            "stale_file" => fs::write(&path, b"wrong").unwrap(),
            "foreign_contract" => {
                summary["evidenceClasses"]["contractDigest"] =
                    json!(Digest::sha256_bytes(b"foreign"))
            }
            "foreign_class" => summary["evidenceClasses"]["items"][0]["class"] = json!("foreign"),
            "duplicate" => {
                let item = summary["evidenceClasses"]["items"][0].clone();
                summary["evidenceClasses"]["items"]
                    .as_array_mut()
                    .unwrap()
                    .push(item);
            }
            "malformed" => summary["evidenceClasses"]["schemaVersion"] = json!(2),
            "not_passed" => {
                summary["evidenceClasses"]["items"][0]["evidence"][0]["verification"] =
                    json!("unverified")
            }
            "escape" => {
                summary["evidenceClasses"]["items"][0]["evidence"][0]["path"] = json!("../foreign")
            }
            "directory" => {
                fs::remove_file(&path).unwrap();
                fs::create_dir(&path).unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(
            evidence_class_projection_state_at(
                directory.path(),
                &contract,
                &summary,
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            expected,
            "{case}"
        );
        assert!(
            require_verification_custom_evidence(directory.path(), &contract, &summary).is_err(),
            "{case}"
        );
    }
}

#[test]
fn evidence_stages_missing_final_is_allowed_but_supplied_corruption_is_not() {
    let (directory, mut contract, mut summary) = fixture();
    contract.governance_profile.as_mut().unwrap()["evidenceClassStages"]["classes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"class":"inputs","requiredFrom":"finish"}));
    summary["evidenceClasses"]["contractDigest"] =
        json!(persist_contract(directory.path(), &contract));
    assert_eq!(
        evidence_class_projection_state_at(
            directory.path(),
            &contract,
            &json!({}),
            false,
            EvidenceClassStage::Verification
        )
        .unwrap(),
        EvidenceState::Complete
    );
    summary["evidenceClasses"]["items"][0]["evidence"][0]["digest"] =
        json!(Digest::sha256_bytes(b"tampered"));
    assert_eq!(
        evidence_class_projection_state_at(
            directory.path(),
            &contract,
            &summary,
            false,
            EvidenceClassStage::Verification
        )
        .unwrap(),
        EvidenceState::Stale
    );
    contract.governance_profile = None;
    contract.required_runtime_capabilities.clear();
    persist_contract(directory.path(), &contract);
    assert_eq!(
        evidence_class_projection_state_at(
            directory.path(),
            &contract,
            &json!({}),
            false,
            EvidenceClassStage::Verification
        )
        .unwrap(),
        EvidenceState::Missing,
        "undeclared legacy classes remain execution prerequisites"
    );
}

#[test]
fn evidence_stages_supplied_pending_final_is_not_an_integrity_claim() {
    for evidence in [
        json!([]),
        json!([{
            "type":"fixture","path":".ai/evidence/input.txt","locator":"all",
            "verification":"unverified","digest":Digest::sha256_bytes(b"input checked\n")
        }]),
    ] {
        let (directory, contract, mut summary) = fixture();
        require_verification_custom_evidence(directory.path(), &contract, &summary).unwrap();
        summary["evidenceClasses"]["items"]
            .as_array_mut()
            .unwrap()
            .push(json!({"class":"adopter","evidence":evidence}));
        for boundary in [EvidenceClassStage::Verification, EvidenceClassStage::Finish] {
            assert_eq!(
                evidence_class_projection_state_at(
                    directory.path(),
                    &contract,
                    &summary,
                    false,
                    boundary,
                )
                .unwrap(),
                EvidenceState::Missing
            );
        }
        assert!(
            require_verification_custom_evidence(directory.path(), &contract, &summary).is_err()
        );
    }
}

#[test]
fn evidence_stages_legacy_duplicate_requirement_is_not_silently_satisfied() {
    let (directory, mut contract, mut summary) = fixture();
    contract.governance_profile = None;
    contract.required_runtime_capabilities.clear();
    contract.required_evidence_classes = vec!["inputs".into(), "inputs".into()];
    summary["evidenceClasses"]["contractDigest"] =
        json!(persist_contract(directory.path(), &contract));
    assert_eq!(
        evidence_class_projection_state_at(
            directory.path(),
            &contract,
            &summary,
            false,
            EvidenceClassStage::Verification
        )
        .unwrap(),
        EvidenceState::Missing
    );
}

#[cfg(unix)]
#[test]
fn evidence_stages_symlink_prerequisite_remains_rejected() {
    let (directory, contract, summary) = fixture();
    let path = directory.path().join(".ai/evidence/input.txt");
    fs::rename(&path, path.with_extension("original")).unwrap();
    std::os::unix::fs::symlink("input.original", &path).unwrap();
    assert_eq!(
        evidence_class_projection_state_at(
            directory.path(),
            &contract,
            &summary,
            false,
            EvidenceClassStage::Verification
        )
        .unwrap(),
        EvidenceState::Contradictory
    );
}
