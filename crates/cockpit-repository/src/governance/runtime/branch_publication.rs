//! The managed entry that publishes a Work Item's current branch.
//!
//! It checks the Work Item, the effective project rules, the exact commit and
//! the exact destination where the push happens. It governs only pushes made
//! through it: it does not restrict `git push` or other remote access, and its
//! reports say so.

use super::effective_project_rule::{
    ConfiguredRuleReviewBase, ConfiguredRuleReviewError, ConfiguredRuleTransport,
    observe_configured_ordinary_rule_transport,
};
use super::rule_approval::{
    RuleApprovalError, complete_decision, read_decision_record, rule_change_awaiting,
    write_decision_record,
};
use crate::governance::assurance_projection::BRANCH_PUBLICATION_ENTRY;
use crate::governance::project_rule_draft::PROJECT_RULE_DRAFT_PATH;
use cockpit_core::{
    Digest,
    governance::{
        branch_publication::{
            BranchPublicationDecision, BranchPublicationFacts, BranchPublicationRefusal,
            decide_branch_publication,
        },
        governance_assurance::Effect,
        object_execution::{ScopeRuleDecision, evaluate_registered_scope_rule},
        project_rule_draft::ProjectRuleSelector,
    },
};
use cockpit_git::{BranchPublish, BranchPublishRefusal, GitRepository};
use cockpit_protocol::HumanDecision;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const APPROVE: &str = "approve_branch_publication";
const REJECT: &str = "reject_branch_publication";
const OUTPUT_LIMIT: usize = 1024 * 1024;

/// What the responsible person is asked to decide. The subject is the digest
/// of this body, so another commit, destination or rule set is another request.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BranchPublicationSubject {
    pub schema_version: u32,
    pub repository: String,
    pub work_item: String,
    pub destination: String,
    pub branch: String,
    pub commit: String,
    pub rules_digest: Option<String>,
    pub changed_paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchPublicationState {
    AwaitingApproval,
    Approved,
    Rejected,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BranchPublicationRecord {
    pub schema_version: u32,
    pub state: BranchPublicationState,
    pub request: String,
    pub subject: BranchPublicationSubject,
    pub assurance: String,
    pub independent_approval_verified: bool,
    pub structured_decision: Option<HumanDecision>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum BranchPublicationOutcome {
    /// Nothing was sent.
    Refused {
        reason: &'static str,
        paths: Vec<String>,
    },
    /// The caller must stop here and wait for the responsible person.
    AwaitingApproval(Box<BranchPublicationRecord>),
    Published {
        subject: Box<BranchPublicationSubject>,
        already_present: bool,
    },
    /// Sent once, result not established. Run again to read it back.
    Unconfirmed {
        subject: Box<BranchPublicationSubject>,
    },
}

impl BranchPublicationOutcome {
    /// The one report shared by the CLI and MCP entries.
    pub fn report(&self) -> serde_json::Value {
        let mut report = match self {
            Self::Refused { reason, paths } => serde_json::json!({
                "state": "refused",
                "reason": reason,
                "outsideScopePaths": paths,
                "next": "Nothing was sent. Resolve the reason; do not push around this command.",
            }),
            Self::AwaitingApproval(record) => serde_json::json!({
                "state": "awaiting_approval",
                "request": record.request,
                "subject": record.subject,
                "next": "Stop. Show this to the responsible person and wait. Do not approve it yourself; they record the decision with work-item branch-publication-decision.",
            }),
            Self::Published {
                subject,
                already_present,
            } => serde_json::json!({
                "state": "published",
                "subject": subject,
                "alreadyPresent": already_present,
            }),
            Self::Unconfirmed { subject } => serde_json::json!({
                "state": "unconfirmed",
                "subject": subject,
                "next": "The push ran once and its result is not established. Run the same command again to read it back; do not push by another route.",
            }),
        };
        report["assurance"] = serde_json::json!(BRANCH_PUBLICATION_ENTRY);
        report
    }
}

struct Observed {
    subject: BranchPublicationSubject,
    digest: Digest,
    remote: String,
    url: String,
    authorized: bool,
    outside_scope: Vec<String>,
    rules_retained: bool,
    on_rules_branch: bool,
    rule: ScopeRuleDecision,
}

fn record_path(work_item: &str) -> PathBuf {
    PathBuf::from(format!(".ai/decisions/{work_item}.branch-publication.json"))
}

fn subject_digest(subject: &BranchPublicationSubject) -> Option<Digest> {
    serde_json::to_vec(subject)
        .ok()
        .map(|body| Digest::sha256_bytes(&body))
}

/// The current record, or `None` when this Work Item never had to wait.
pub fn branch_publication_record(
    root: &Path,
    work_item: &str,
) -> Result<Option<BranchPublicationRecord>, RuleApprovalError> {
    use RuleApprovalError::Unavailable;
    crate::validate_work_item_id(work_item).map_err(|_| Unavailable)?;
    let root = root.canonicalize().map_err(|_| Unavailable)?;
    let Some(bytes) = read_decision_record(&root, &record_path(work_item))? else {
        return Ok(None);
    };
    let record: BranchPublicationRecord =
        serde_json::from_slice(&bytes).map_err(|_| Unavailable)?;
    if record.schema_version != 1
        || record.subject.work_item != work_item
        || record.subject.repository != crate::repository_id(&root).to_string()
        || subject_digest(&record.subject).is_none_or(|digest| digest.as_str() != record.request)
    {
        return Err(Unavailable);
    }
    Ok(Some(record))
}

pub(crate) fn branch_publication_awaiting(root: &Path, work_item: &str) -> bool {
    matches!(
        branch_publication_record(root, work_item),
        Ok(Some(record)) if record.state == BranchPublicationState::AwaitingApproval
    )
}

/// The Contract being published under is the one that passed preflight and was
/// checkpointed; an edited Contract needs both again.
fn contract_is_checkpointed(root: &Path, work_item: &str) -> bool {
    let active = root.join(".ai/work-items/active");
    let summary = format!(".ai/work-items/active/{work_item}.summary.json");
    let checkpointed = crate::task_authorization::native_record_bytes(root, Path::new(&summary))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|summary| {
            summary["checkpointContractDigest"]
                .as_str()
                .map(str::to_owned)
        });
    let current = crate::contract_digest(&active.join(format!("{work_item}.contract.json")))
        .ok()
        .map(|digest| digest.to_string());
    current.is_some() && checkpointed == current
}

/// What the rules in force say about publication, read from the configured
/// development base. Contract review and the publication itself share this.
pub(crate) struct CurrentPublicationRule {
    base: ConfiguredRuleReviewBase,
    transport: ConfiguredRuleTransport,
    rules_retained: bool,
    rule: ScopeRuleDecision,
}

impl CurrentPublicationRule {
    /// The refusal that already applies before any candidate exists. A required
    /// review is not one: it is decided on the exact commit at publication.
    pub(crate) fn refuses_contract(&self) -> Option<&'static str> {
        if !self.rules_retained {
            return Some("project_rules_removed_outside_approval");
        }
        match self.rule {
            ScopeRuleDecision::Compatible | ScopeRuleDecision::ProjectReviewRequired => None,
            ScopeRuleDecision::ProjectDenied => Some("protected_scope_project_rule_denied"),
            ScopeRuleDecision::BuiltInConflict => Some("protected_scope_builtin_conflict"),
            ScopeRuleDecision::PolicyUnavailable => Some("protected_scope_policy_unavailable"),
        }
    }
}

pub(crate) fn current_publication_rule(
    root: &Path,
) -> Result<CurrentPublicationRule, &'static str> {
    let (base, transport) =
        observe_configured_ordinary_rule_transport(root).map_err(|error| match error {
            ConfiguredRuleReviewError::Unconfigured => "development_base_not_configured",
            _ => "current_rules_unavailable",
        })?;
    let git = GitRepository::discover(root).map_err(|_| "repository_unavailable")?;
    let (base_oid, rules) = match &base {
        ConfiguredRuleReviewBase::Current { oid, rules, .. } => (oid, Some(rules)),
        ConfiguredRuleReviewBase::NoProjectRules { oid } => (oid, None),
    };
    let rules_retained = rules.is_some()
        || !git
            .path_in_history_bounded(base_oid, PROJECT_RULE_DRAFT_PATH, OUTPUT_LIMIT)
            .map_err(|_| "rule_history_unavailable")?;
    // Asked as a preflight so that a review requirement is reported; the
    // execution-time form treats a required review as already done.
    let rule = evaluate_registered_scope_rule(
        Effect::Publish,
        &ProjectRuleSelector::configured_publication(),
        true,
        Some(rules),
        true,
    );
    Ok(CurrentPublicationRule {
        base,
        transport,
        rules_retained,
        rule,
    })
}

fn observe(root: &Path, work_item: &str) -> Result<Observed, &'static str> {
    crate::validate_work_item_id(work_item).map_err(|_| "work_item_invalid")?;
    let relative = format!(".ai/work-items/active/{work_item}.contract.json");
    let source = crate::task_authorization::native_record_bytes(root, Path::new(&relative))
        .map_err(|_| "work_item_contract_unavailable")?;
    crate::reject_duplicate_json_keys(&source).map_err(|_| "work_item_contract_unavailable")?;
    let contract: crate::Contract =
        serde_json::from_slice(&source).map_err(|_| "work_item_contract_unavailable")?;
    let CurrentPublicationRule {
        base,
        transport,
        rules_retained,
        rule,
    } = current_publication_rule(root)?;
    let git = GitRepository::discover(root).map_err(|_| "repository_unavailable")?;
    let branch = git
        .current_branch_ref_bounded()
        .map_err(|_| "repository_unavailable")?
        .ok_or("no_current_branch")?;
    let commit = git
        .committed_head_bounded()
        .map_err(|_| "repository_unavailable")?;
    let (base_oid, rules) = match &base {
        ConfiguredRuleReviewBase::Current {
            oid,
            rules,
            rules_digest,
            ..
        } => (oid, Some((rules, rules_digest.to_string()))),
        ConfiguredRuleReviewBase::NoProjectRules { oid } => (oid, None),
    };
    // Both fail when the base tip is not available locally.
    let merge_base = git
        .unique_merge_base_bounded(base_oid, &commit, OUTPUT_LIMIT)
        .map_err(|_| "fetch_the_development_base_first")?
        .ok_or("fetch_the_development_base_first")?;
    let changed_paths = git
        .all_changed_paths_bounded(&merge_base, &commit, OUTPUT_LIMIT)
        .map_err(|_| "changed_paths_unavailable")?;
    let outside_scope = changed_paths
        .iter()
        .filter(|path| {
            !crate::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
        })
        .cloned()
        .collect();
    let subject = BranchPublicationSubject {
        schema_version: 1,
        repository: transport.repository_id.clone(),
        work_item: work_item.to_owned(),
        destination: transport.endpoint.to_string(),
        branch: branch.clone(),
        commit,
        rules_digest: rules.map(|(_, digest)| digest),
        changed_paths,
    };
    Ok(Observed {
        digest: subject_digest(&subject).ok_or("subject_unavailable")?,
        authorized: contract.authority == "authorized"
            && contract.work_item_id == work_item
            && matches!(contract.task_authorization_policy(), Ok(None))
            && contract_is_checkpointed(root, work_item)
            && !rule_change_awaiting(root, work_item),
        on_rules_branch: branch == transport.full_ref,
        remote: transport.remote,
        url: transport.url,
        outside_scope,
        rules_retained,
        rule,
        subject,
    })
}

fn decide(root: &Path, observed: &Observed) -> Result<BranchPublicationDecision, &'static str> {
    let record = branch_publication_record(root, &observed.subject.work_item)
        .map_err(|_| "approval_record_unavailable")?
        .filter(|record| record.request == observed.digest.as_str());
    let approved = record.as_ref().is_some_and(|record| {
        record.structured_decision.as_ref().is_some_and(|decision| {
            decision.decision == APPROVE && decision.evidence_refs.contains(&record.request)
        })
    });
    let rejected = record
        .as_ref()
        .is_some_and(|record| record.state == BranchPublicationState::Rejected);
    Ok(decide_branch_publication(BranchPublicationFacts {
        rules_retained: observed.rules_retained,
        subject: observed.digest.clone(),
        work_item_authorized: observed.authorized,
        subject_verified: !observed.on_rules_branch && observed.outside_scope.is_empty(),
        rule: observed.rule,
        approved_exact_subject: approved,
        rejected_exact_subject: rejected,
    }))
}

fn refusal_reason(refusal: BranchPublicationRefusal, observed: &Observed) -> &'static str {
    match refusal {
        BranchPublicationRefusal::Unauthorized => "work_item_does_not_authorize_publication",
        BranchPublicationRefusal::SubjectUnverified if observed.on_rules_branch => {
            "current_branch_is_the_development_base"
        }
        BranchPublicationRefusal::SubjectUnverified => "committed_changes_outside_contract_scope",
        BranchPublicationRefusal::Rejected => "publication_rejected_by_the_responsible_person",
        BranchPublicationRefusal::RuleDenied => "project_rule_denies_publication",
        BranchPublicationRefusal::RulesRemoved => "project_rules_removed_outside_approval",
        BranchPublicationRefusal::BuiltInConflict => "destination_conflicts_with_built_in_rules",
        BranchPublicationRefusal::RulesUnavailable => "current_rules_unavailable",
    }
}

fn refused(reason: &'static str) -> BranchPublicationOutcome {
    BranchPublicationOutcome::Refused {
        reason,
        paths: Vec::new(),
    }
}

fn await_decision(
    root: &Path,
    observed: &Observed,
) -> Result<BranchPublicationRecord, &'static str> {
    let unavailable = "approval_record_unavailable";
    let _lock = crate::lifecycle_lock_guard::acquire(root, &observed.subject.work_item)
        .map_err(|_| unavailable)?;
    if let Some(record) =
        branch_publication_record(root, &observed.subject.work_item).map_err(|_| unavailable)?
        && record.request == observed.digest.as_str()
    {
        return Ok(record);
    }
    let record = BranchPublicationRecord {
        schema_version: 1,
        state: BranchPublicationState::AwaitingApproval,
        request: observed.digest.to_string(),
        subject: observed.subject.clone(),
        assurance: "self_declared".into(),
        independent_approval_verified: false,
        structured_decision: None,
    };
    write_decision_record(root, &record_path(&observed.subject.work_item), &record)
        .map_err(|_| unavailable)?;
    Ok(record)
}

pub(crate) const PUBLICATION_RECEIPTS: &str = ".ai/evidence/publications";

/// What was about to be sent, written before sending, and what came of each
/// attempt. An attempt without an outcome may or may not have reached the remote.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PublicationReceipt {
    pub(crate) schema_version: u32,
    pub(crate) repository_id: String,
    pub(crate) work_item_id: String,
    pub(crate) subject: BranchPublicationSubject,
    pub(crate) attempts: Vec<PublicationAttempt>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PublicationAttempt {
    pub(crate) intended_at: String,
    pub(crate) outcome: Option<String>,
    pub(crate) settled_at: Option<String>,
}

fn receipt_path(work_item: &str, operation: &Digest) -> PathBuf {
    let operation = operation.as_str().trim_start_matches("sha256:");
    PathBuf::from(format!(
        "{PUBLICATION_RECEIPTS}/{work_item}.{operation}.json"
    ))
}

impl PublicationReceipt {
    fn intend(
        root: &Path,
        subject: &BranchPublicationSubject,
        operation: &Digest,
    ) -> Result<(Self, PathBuf), &'static str> {
        const UNAVAILABLE: &str = "publication_record_unavailable";
        let path = receipt_path(&subject.work_item, operation);
        let mut receipt = match std::fs::read(root.join(&path)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self {
                schema_version: 1,
                repository_id: subject.repository.clone(),
                work_item_id: subject.work_item.clone(),
                subject: subject.clone(),
                attempts: Vec::new(),
            },
            Err(_) => return Err(UNAVAILABLE),
        };
        receipt.attempts.push(PublicationAttempt {
            intended_at: crate::now(),
            outcome: None,
            settled_at: None,
        });
        write_decision_record(root, &path, &receipt).map_err(|_| UNAVAILABLE)?;
        Ok((receipt, path))
    }

    /// A failure here leaves the attempt open, which reads as unsettled.
    fn settle(mut self, root: &Path, path: &Path, outcome: &str) {
        if let Some(attempt) = self.attempts.last_mut() {
            attempt.outcome = Some(outcome.to_owned());
            attempt.settled_at = Some(crate::now());
            let _ = write_decision_record(root, path, &self);
        }
    }
}

/// Publishes the current branch of this checkout for the Work Item.
pub fn publish_work_item_branch(root: &Path, work_item: &str) -> BranchPublicationOutcome {
    let Ok(root) = root.canonicalize() else {
        return refused("repository_unavailable");
    };
    let observed = match observe(&root, work_item) {
        Ok(observed) => observed,
        Err(reason) => return refused(reason),
    };
    let permit = match decide(&root, &observed) {
        Err(reason) => return refused(reason),
        Ok(BranchPublicationDecision::Refused(refusal)) => {
            return BranchPublicationOutcome::Refused {
                reason: refusal_reason(refusal, &observed),
                paths: observed.outside_scope,
            };
        }
        Ok(BranchPublicationDecision::AwaitApproval) => {
            return match await_decision(&root, &observed) {
                Ok(record) => BranchPublicationOutcome::AwaitingApproval(Box::new(record)),
                Err(reason) => refused(reason),
            };
        }
        Ok(BranchPublicationDecision::Permit(permit)) => permit,
    };
    let Ok(git) = GitRepository::discover(&root) else {
        return refused("repository_unavailable");
    };
    // Everything is observed and decided again immediately before the send.
    let still_permitted = || {
        observe(&root, work_item).is_ok_and(|current| {
            matches!(
                decide(&root, &current),
                Ok(BranchPublicationDecision::Permit(again))
                    if again.subject() == permit.subject()
            )
        })
    };
    let (receipt, receipt_path) =
        match PublicationReceipt::intend(&root, &observed.subject, permit.subject()) {
            Ok(intent) => intent,
            Err(reason) => return refused(reason),
        };
    let sent = git.publish_committed_branch_once(
        &observed.remote,
        &observed.url,
        &observed.subject.branch,
        &observed.subject.commit,
        still_permitted,
    );
    receipt.settle(
        &root,
        &receipt_path,
        match sent {
            BranchPublish::Confirmed => "confirmed",
            BranchPublish::AlreadyAtCommit => "already_present",
            BranchPublish::Unconfirmed => "unconfirmed",
            BranchPublish::Refused(_) => "not_sent",
        },
    );
    let subject = Box::new(observed.subject);
    match sent {
        BranchPublish::Confirmed => BranchPublicationOutcome::Published {
            subject,
            already_present: false,
        },
        BranchPublish::AlreadyAtCommit => BranchPublicationOutcome::Published {
            subject,
            already_present: true,
        },
        BranchPublish::Unconfirmed => BranchPublicationOutcome::Unconfirmed { subject },
        BranchPublish::Refused(reason) => refused(match reason {
            BranchPublishRefusal::InvalidRequest => "destination_unsupported",
            BranchPublishRefusal::TargetChanged => "destination_changed",
            BranchPublishRefusal::RemoteUnobservable => "remote_unobservable",
            BranchPublishRefusal::NotFastForward => "remote_branch_is_not_an_ancestor",
            BranchPublishRefusal::PrivateTransportUnavailable => "private_transport_unavailable",
            BranchPublishRefusal::AuthorityChanged => "conditions_changed_before_send",
        }),
    }
}

/// Records the responsible person's decision for the exact waiting request.
/// This is not offered to Agent tool surfaces.
pub fn record_branch_publication_decision(
    root: &Path,
    work_item: &str,
    request: &str,
    mut decision: HumanDecision,
) -> Result<BranchPublicationRecord, RuleApprovalError> {
    let state = match decision.decision.as_str() {
        APPROVE => BranchPublicationState::Approved,
        REJECT => BranchPublicationState::Rejected,
        _ => return Err(RuleApprovalError::IncompleteDecision),
    };
    complete_decision(&mut decision)?;
    crate::validate_work_item_id(work_item).map_err(|_| RuleApprovalError::Unavailable)?;
    let root = &root
        .canonicalize()
        .map_err(|_| RuleApprovalError::Unavailable)?;
    let _lock = crate::lifecycle_lock_guard::acquire(root, work_item)
        .map_err(|_| RuleApprovalError::Unavailable)?;
    let mut record = branch_publication_record(root, work_item)?
        .filter(|record| record.request == request)
        .ok_or(RuleApprovalError::UnknownRequest)?;
    if record.state == BranchPublicationState::Rejected && state != record.state {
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
    write_decision_record(root, &record_path(work_item), &record)?;
    Ok(record)
}
