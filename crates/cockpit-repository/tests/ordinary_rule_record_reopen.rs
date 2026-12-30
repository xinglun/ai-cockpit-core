//! Only disposable, non-approving observations. No application writer or journal.
use cockpit_core::Digest;
use cockpit_protocol::HumanDecision;
use cockpit_repository::governance::rule_approval::{
    BudgetChange, DisplayedRule, RuleChangeRecord, RuleChangeRequest, RuleChangeState,
    rule_change_record,
};
use std::{fs, path::Path};

const WI: &str = "WI-REOPEN";
const FILE: &str = ".ai/decisions/WI-REOPEN.rule-change.json";

fn request(repository: &str) -> RuleChangeRequest {
    RuleChangeRequest {
        schema_version: 1,
        repository: repository.into(),
        work_item: WI.into(),
        endpoint: Digest::sha256_bytes(b"fixture endpoint").to_string(),
        reference: Digest::sha256_bytes(b"fixture reference").to_string(),
        prior_tip: "a".repeat(40),
        candidate: Digest::sha256_bytes(b"fixture candidate").to_string(),
        current_rules: vec![],
        proposed_rules: vec![DisplayedRule {
            id: "fixture-review".into(),
            effect: "fixture".into(),
            target: "sample".into(),
            destination: None,
            restriction: "Requires review".into(),
        }],
        removes_or_weakens: false,
        rules_removed_outside_approval: false,
        publication_budget: BudgetChange::Unchanged,
    }
}

fn write_fixture(root: &Path, repository: &str, rejected: bool) -> Vec<u8> {
    let change = request(repository);
    let id = Digest::sha256_bytes(&serde_json::to_vec(&change).unwrap()).to_string();
    let record = RuleChangeRecord {
        schema_version: 1,
        repository_id: repository.into(),
        work_item_id: WI.into(),
        state: if rejected {
            RuleChangeState::Rejected
        } else {
            RuleChangeState::AwaitingApproval
        },
        request: id.clone(),
        change,
        assurance: "self_declared".into(),
        independent_approval_verified: false,
        structured_decision: rejected.then(|| HumanDecision {
            decision: "reject_rule_change".into(),
            actor: "fictional reviewer".into(),
            authority_source: "unverified synthetic fixture".into(),
            reason: "Fixture needs revision".into(),
            evidence_refs: vec![id],
            policy_refs: vec![],
            decided_at: "2026-12-30T00:00:00Z".into(),
            resume_condition: None,
        }),
    };
    let bytes = serde_json::to_vec_pretty(&record).unwrap();
    fs::create_dir_all(root.join(".ai/decisions")).unwrap();
    fs::write(root.join(FILE), &bytes).unwrap();
    bytes
}

fn check_inventory(root: &Path, original: &[u8]) {
    for directory in ["", ".ai", ".ai/decisions"] {
        assert_eq!(fs::read_dir(root.join(directory)).unwrap().count(), 1);
    }
    assert_eq!(fs::read(root.join(FILE)).unwrap(), original);
}

#[test]
fn missing_rule_record_stays_absent_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    assert!(
        root.ancestors()
            .all(|p| !p.join(".git").try_exists().unwrap()),
        "fixture requires a temporary directory outside a checkout"
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    for _ in 0..2 {
        assert_eq!(rule_change_record(&root, WI).unwrap(), None);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }
}

fn check_reopen(rejected: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    assert!(
        root.ancestors()
            .all(|p| !p.join(".git").try_exists().unwrap()),
        "fixture requires a temporary directory outside a checkout"
    );
    let repository = cockpit_repository::repository_id(&root).to_string();
    let original = write_fixture(&root, &repository, rejected);
    check_inventory(&root, &original);
    for _ in 0..2 {
        let record = rule_change_record(&root, WI)
            .unwrap()
            .expect("current record");
        check_inventory(&root, &original);
        assert_eq!(record.repository_id, repository);
        assert_eq!(record.work_item_id, WI);
        assert_eq!(record.change, request(&repository));
        assert_eq!(
            record.request,
            Digest::sha256_bytes(&serde_json::to_vec(&record.change).unwrap()).as_str()
        );
        assert_eq!(record.assurance, "self_declared");
        assert!(!record.independent_approval_verified);
        if rejected {
            assert_eq!(record.state, RuleChangeState::Rejected);
            let decision = record.structured_decision.unwrap();
            assert_eq!(decision.decision, "reject_rule_change");
            assert_eq!(decision.actor, "fictional reviewer");
            assert_eq!(decision.authority_source, "unverified synthetic fixture");
            assert_eq!(decision.reason, "Fixture needs revision");
            assert_eq!(decision.evidence_refs, [record.request]);
        } else {
            assert_eq!(record.state, RuleChangeState::AwaitingApproval);
            assert!(record.structured_decision.is_none());
        }
    }
}

#[test]
fn waiting_rule_record_reopens_without_a_decision() {
    check_reopen(false);
}

#[test]
fn rejected_rule_record_reopens_with_unverified_provenance() {
    check_reopen(true);
}
