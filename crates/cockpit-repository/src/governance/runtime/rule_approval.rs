use cockpit_core::{Digest, governance::governance_rule_change::rule_change_permitted};
use cockpit_protocol::HumanDecision;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const APPROVE: &str = "approve_rule_change";
const REJECT: &str = "reject_rule_change";
const ASSURANCE: &str = "self_declared";
pub(crate) const AWAITING_BLOCKER: &str = "rule_change_awaits_approval";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleChangeRequest {
    pub schema_version: u32,
    pub repository: String,
    pub work_item: String,
    pub endpoint: String,
    pub reference: String,
    pub prior_tip: String,
    pub candidate: String,
    pub current_rules: Vec<DisplayedRule>,
    pub proposed_rules: Vec<DisplayedRule>,
    pub removes_or_weakens: bool,
    pub rules_removed_outside_approval: bool,
    pub publication_budget: BudgetChange,
}

impl RuleChangeRequest {
    fn relaxes_budget(&self) -> bool {
        !matches!(
            self.publication_budget,
            BudgetChange::Unchanged | BudgetChange::Added
        )
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayedRule {
    pub id: String,
    pub effect: String,
    pub target: String,
    pub destination: Option<String>,
    pub restriction: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetChange {
    Unchanged,
    Added,
    Changed,
    Removed,
    EnrollmentDisappeared,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleChangeState {
    AwaitingApproval,
    Approved,
    Rejected,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleChangeRecord {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub state: RuleChangeState,
    pub request: String,
    pub change: RuleChangeRequest,
    pub assurance: String,
    pub independent_approval_verified: bool,
    pub structured_decision: Option<HumanDecision>,
}

#[derive(Debug)]
pub struct RuleChangePermit {
    change: RuleChangeRequest,
}

impl RuleChangePermit {
    pub(crate) fn covers(
        &self,
        endpoint: &Digest,
        reference: &Digest,
        prior_tip: &str,
        candidate: &Digest,
    ) -> bool {
        self.change.endpoint == endpoint.as_str()
            && self.change.reference == reference.as_str()
            && self.change.prior_tip == prior_tip
            && self.change.candidate == candidate.as_str()
    }

    pub(crate) fn is_current(&self, root: &Path) -> bool {
        matches!(permit_for(root, &self.change), Ok(Some(_)))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RuleApprovalError {
    #[error("the rule change record is unavailable or does not belong to this Work Item")]
    Unavailable,
    #[error("this Work Item is not waiting on that rule change request")]
    UnknownRequest,
    #[error("this rule change request already has a different decision")]
    AlreadyDecided,
    #[error(
        "the decision must be approve_rule_change or reject_rule_change with an actor, source and reason"
    )]
    IncompleteDecision,
}

fn record_path(work_item: &str) -> PathBuf {
    PathBuf::from(format!(".ai/decisions/{work_item}.rule-change.json"))
}

fn request_digest(change: &RuleChangeRequest) -> Result<Digest, RuleApprovalError> {
    serde_json::to_vec(change)
        .map(|body| Digest::sha256_bytes(&body))
        .map_err(|_| RuleApprovalError::Unavailable)
}

pub fn rule_change_record(
    root: &Path,
    work_item: &str,
) -> Result<Option<RuleChangeRecord>, RuleApprovalError> {
    use RuleApprovalError::Unavailable;
    crate::validate_work_item_id(work_item).map_err(|_| Unavailable)?;
    let root = root.canonicalize().map_err(|_| Unavailable)?;
    let Some(bytes) = read_decision_record(&root, &record_path(work_item))? else {
        return Ok(None);
    };
    let record: RuleChangeRecord = serde_json::from_slice(&bytes).map_err(|_| Unavailable)?;
    let repository = crate::repository_id(&root).to_string();
    if record.schema_version != 1
        || record.work_item_id != work_item
        || record.change.work_item != work_item
        || record.repository_id != repository
        || record.change.repository != repository
        || record.request != request_digest(&record.change)?.as_str()
    {
        return Err(Unavailable);
    }
    Ok(Some(record))
}

pub(crate) fn rule_change_awaiting(root: &Path, work_item: &str) -> bool {
    matches!(
        rule_change_record(root, work_item),
        Ok(Some(record)) if record.state == RuleChangeState::AwaitingApproval
    )
}

fn write_record(root: &Path, record: &RuleChangeRecord) -> Result<(), RuleApprovalError> {
    write_decision_record(root, &record_path(&record.work_item_id), record)
}

pub(super) fn read_decision_record(
    root: &Path,
    relative: &Path,
) -> Result<Option<Vec<u8>>, RuleApprovalError> {
    use RuleApprovalError::Unavailable;
    match std::fs::symlink_metadata(root.join(relative)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Unavailable),
        Ok(_) => {}
    }
    let bytes =
        crate::task_authorization::native_record_bytes(root, relative).map_err(|_| Unavailable)?;
    crate::reject_duplicate_json_keys(&bytes).map_err(|_| Unavailable)?;
    Ok(Some(bytes))
}

pub(super) fn write_decision_record(
    root: &Path,
    relative: &Path,
    record: &impl Serialize,
) -> Result<(), RuleApprovalError> {
    use RuleApprovalError::Unavailable;
    let path = root.canonicalize().map_err(|_| Unavailable)?.join(relative);
    let bytes = serde_json::to_vec_pretty(record).map_err(|_| Unavailable)?;
    let directory = path.parent().ok_or(Unavailable)?;
    std::fs::create_dir_all(directory).map_err(|_| Unavailable)?;
    crate::atomic_write(&path, &bytes).map_err(|_| Unavailable)
}

pub(super) fn complete_decision(decision: &mut HumanDecision) -> Result<(), RuleApprovalError> {
    if [
        &decision.actor,
        &decision.authority_source,
        &decision.reason,
    ]
    .iter()
    .any(|value| value.trim().is_empty())
    {
        return Err(RuleApprovalError::IncompleteDecision);
    }
    if decision.decided_at.trim().is_empty() {
        decision.decided_at = crate::now();
    }
    Ok(())
}

fn approves(record: &RuleChangeRecord) -> bool {
    record.structured_decision.as_ref().is_some_and(|decision| {
        decision.decision == APPROVE && decision.evidence_refs.contains(&record.request)
    })
}

pub(crate) fn permit_for(
    root: &Path,
    change: &RuleChangeRequest,
) -> Result<Option<RuleChangePermit>, RuleApprovalError> {
    let request = request_digest(change)?;
    let record = rule_change_record(root, &change.work_item)?
        .filter(|record| record.request == request.as_str());
    let approved = record.as_ref().is_some_and(approves);
    let rejected = record.is_some_and(|record| record.state == RuleChangeState::Rejected);
    Ok(rule_change_permitted(
        change.removes_or_weakens,
        change.relaxes_budget(),
        approved,
        rejected,
    )
    .then(|| RuleChangePermit {
        change: change.clone(),
    }))
}

pub(crate) fn await_approval(
    root: &Path,
    change: &RuleChangeRequest,
) -> Result<RuleChangeRecord, RuleApprovalError> {
    let request = request_digest(change)?.to_string();
    let root = &root
        .canonicalize()
        .map_err(|_| RuleApprovalError::Unavailable)?;
    let _lock = crate::lifecycle_lock_guard::acquire(root, &change.work_item)
        .map_err(|_| RuleApprovalError::Unavailable)?;
    if let Some(record) = rule_change_record(root, &change.work_item)?
        && record.request == request
    {
        return Ok(record);
    }
    let record = RuleChangeRecord {
        schema_version: 1,
        repository_id: change.repository.clone(),
        work_item_id: change.work_item.clone(),
        state: RuleChangeState::AwaitingApproval,
        request,
        change: change.clone(),
        assurance: ASSURANCE.into(),
        independent_approval_verified: false,
        structured_decision: None,
    };
    write_record(root, &record)?;
    Ok(record)
}

pub fn decide_rule_change(
    root: &Path,
    work_item: &str,
    request: &str,
    mut decision: HumanDecision,
) -> Result<RuleChangeRecord, RuleApprovalError> {
    let state = match decision.decision.as_str() {
        APPROVE => RuleChangeState::Approved,
        REJECT => RuleChangeState::Rejected,
        _ => return Err(RuleApprovalError::IncompleteDecision),
    };
    complete_decision(&mut decision)?;
    crate::validate_work_item_id(work_item).map_err(|_| RuleApprovalError::Unavailable)?;
    let root = &root
        .canonicalize()
        .map_err(|_| RuleApprovalError::Unavailable)?;
    let _lock = crate::lifecycle_lock_guard::acquire(root, work_item)
        .map_err(|_| RuleApprovalError::Unavailable)?;
    let mut record = rule_change_record(root, work_item)?
        .filter(|record| record.request == request)
        .ok_or(RuleApprovalError::UnknownRequest)?;
    if record.state == RuleChangeState::Rejected && state != RuleChangeState::Rejected {
        return Err(RuleApprovalError::AlreadyDecided);
    }
    if record.state == state {
        return Ok(record);
    }
    if !decision.evidence_refs.iter().any(|value| value == request) {
        decision.evidence_refs.push(request.to_owned());
    }
    record.state = state;
    record.structured_decision = Some(decision);
    write_record(root, &record)?;
    Ok(record)
}
