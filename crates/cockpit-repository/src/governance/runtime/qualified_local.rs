use crate::governance::rule_approval::{
    RuleChangeRecord, RuleChangeState, await_approval, permit_for,
};
use crate::governance::rule_publication::{
    AttemptClaim, AttemptRoute,
    ordinary_git::{
        OrdinaryRulePush, OrdinaryRuleTarget, confirmed_receipt::PendingOrdinaryRuleSend,
    },
    rule::attempt_route,
    runtime_port::RuleAttemptJournalPort,
};
use crate::governance::{
    declared_rule_review::{QualifiedConfiguredRuleCandidate, prepare_managed_rule_review_subject},
    effective_project_rule::{
        ConfiguredRuleReviewBase, observe_configured_local_rule_transport,
        observe_configured_ordinary_rule_transport,
    },
    project_rule_draft::{PROJECT_RULE_DRAFT_PATH, review_cases::ConfiguredPublicationBudget},
};
use crate::{
    DeclaredVerificationPreflightInput, DeclaredVerificationPurpose,
    final_effect_authority::{FinalEffectAuthority, FinalEffectAuthorityRefusal},
    material_candidate_freeze::freeze_qualified_project_rule,
    rule_runtime_attempt_journal::{
        RuntimeRuleAttemptJournal, parent_spend::EnrolledParentPublication,
    },
};
use cap_fs_ext::DirExt;
use cap_std::fs::Dir;
use cockpit_core::{
    Digest,
    governance::governance_rule_change::{
        ConfiguredPublicationBudgetReview, review_optional_publication_budget,
    },
};
use cockpit_git::{GitRepository, GitTopologyKind, LocalOrdinaryGitSend};
use cockpit_protocol::{
    PUBLISH_CONFIGURED_PROJECT_RULES_ACTION, TaskAuthorizationRequest, TaskAuthorizationTarget,
};
use std::{io::ErrorKind, path::Path};

#[cfg(test)]
thread_local! {
    static PRE_PARENT_CLAIM_TEST_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

mod ordinary_scope_rule;
mod outcome;
mod publication_budget_receipt;
use ordinary_scope_rule::ordinary_submission_scope;
pub use outcome::submit_configured_ordinary_project_rule_report;

#[derive(Debug, Eq, PartialEq)]
pub enum QualifiedLocalRuleRefusal {
    MissingSubmissionScope,
    CandidateGateUnavailable,
    ProjectCannotControlRuleMaintenance,
    BudgetOriginUnverified,
    BudgetEffectUnavailable,
    BudgetExhausted,
    CurrentConfiguredTargetUnavailable,
    LocalCommitUnavailable,
    NativeRuleCommitDeclined(String),
    FinalCommitUnverified,
    AttemptJournalUnavailable,
    DestinationChanged,
    ApprovalRecordUnavailable,
    RuleChangeRejected,
    CurrentAuthority(FinalEffectAuthorityRefusal),
}

#[derive(Debug, Eq, PartialEq)]
pub enum QualifiedLocalRuleSubmission {
    Refused(QualifiedLocalRuleRefusal),
    AwaitingObservation,
    /// The submitter must stop here and wait for the responsible person.
    AwaitingApproval(Box<RuleChangeRecord>),
    Published(String),
}

struct CurrentSubmissionTarget {
    opaque: OrdinaryRuleTarget,
    owner_intent: TaskAuthorizationTarget,
    prior_tip: String,
    publication_budget: Option<ConfiguredPublicationBudget>,
}

pub fn configured_local_rule_owner_target(root: &Path) -> Option<TaskAuthorizationTarget> {
    observe_submission_target(root, &SubmissionBoundary::Delegated)
        .map(|target| target.owner_intent)
}

fn observe_submission_target(
    root: &Path,
    boundary: &SubmissionBoundary,
) -> Option<CurrentSubmissionTarget> {
    #[cfg(test)]
    let started = std::time::Instant::now();
    let observed = match boundary {
        SubmissionBoundary::Ordinary => observe_configured_ordinary_rule_transport(root),
        SubmissionBoundary::Delegated => observe_configured_local_rule_transport(root),
    };
    #[cfg(test)]
    if let Err(error) = &observed {
        use crate::governance::runtime::effective_project_rule::ConfiguredRuleReviewError;
        use std::io::Write as _;
        let label = match error {
            ConfiguredRuleReviewError::Unconfigured => "unconfigured",
            ConfiguredRuleReviewError::AttachmentUnverified => "attachment_unverified",
            ConfiguredRuleReviewError::RepositoryUnavailable => "repository_unavailable",
            ConfiguredRuleReviewError::RemoteBindingUnavailable => "remote_binding_unavailable",
            ConfiguredRuleReviewError::PushDestinationUnverified => "push_destination_unverified",
            ConfiguredRuleReviewError::SelectionChanged => "selection_changed",
            ConfiguredRuleReviewError::BranchMissing => "branch_missing",
            ConfiguredRuleReviewError::Malformed(_) => "malformed",
            ConfiguredRuleReviewError::RemoteUnavailable(_) => "remote_unavailable",
        };
        let _ = writeln!(
            std::io::stderr(),
            "configured-owner-target IN observe\nconfigured-owner-target OUT observe elapsed_ms={} result={label}",
            started.elapsed().as_millis()
        );
    }
    let (base, locator) = observed.ok()?;
    if let Some(ssh) = cockpit_git::CanonicalSshTarget::parse(&locator.url)
        && !GitRepository::discover(root)
            .ok()?
            .configured_ssh_target_matches(&locator.remote, &ssh)
    {
        return None;
    }
    let (oid, publication_budget) = match base {
        ConfiguredRuleReviewBase::Current {
            oid,
            publication_budget,
            ..
        } => (oid, publication_budget),
        ConfiguredRuleReviewBase::NoProjectRules { oid } => (oid, None),
    };
    Some(CurrentSubmissionTarget {
        owner_intent: TaskAuthorizationTarget {
            provider: "git".into(),
            repository: locator.endpoint.to_string(),
            base_branch: locator.full_ref.clone(),
        },
        opaque: OrdinaryRuleTarget {
            repository: locator.repository_id.parse().ok()?,
            endpoint: locator.endpoint,
            reference: Digest::sha256_bytes(locator.full_ref.as_bytes()),
        },
        prior_tip: oid,
        publication_budget,
    })
}

fn current_grant(
    input: &DeclaredVerificationPreflightInput<'_>,
    target: &CurrentSubmissionTarget,
) -> Option<(Digest, Digest)> {
    crate::validate_work_item_id(input.work_item_id).ok()?;
    let root = input.root.canonicalize().ok()?;
    let request = TaskAuthorizationRequest {
        schema_version: 1,
        caller: input.caller?.clone(),
        action: PUBLISH_CONFIGURED_PROJECT_RULES_ACTION.into(),
        paths: vec![PROJECT_RULE_DRAFT_PATH.into()],
        public_target: Some(target.owner_intent.clone()),
    };
    let relative = format!(".ai/work-items/active/{}.contract.json", input.work_item_id);
    let source =
        crate::task_authorization::native_record_bytes(&root, Path::new(&relative)).ok()?;
    crate::reject_duplicate_json_keys(&source).ok()?;
    let contract: crate::Contract = serde_json::from_slice(&source).ok()?;
    let authority = crate::task_authorization::task_authorization_projection(
        &root,
        input.work_item_id,
        &contract,
        input.runtime,
    )
    .ok()??;
    crate::task_authorization::require_task_caller(
        &root,
        input.work_item_id,
        PUBLISH_CONFIGURED_PROJECT_RULES_ACTION,
        input.runtime,
        input.caller,
    )
    .ok()?;
    crate::task_authorization::check_request_intent(&root, input.work_item_id, &request).ok()?;
    if authority.state != "active" {
        return None;
    }
    Some((authority.grant_id?, authority.scope_digest?))
}

fn matches_review(
    target: &CurrentSubmissionTarget,
    qualified: &QualifiedConfiguredRuleCandidate<'_>,
) -> bool {
    &target.opaque.endpoint == qualified.endpoint_digest()
        && &target.opaque.reference == qualified.reference_digest()
        && target.prior_tip == qualified.prior_tip()
}

pub fn submit_configured_local_project_rule(
    input: DeclaredVerificationPreflightInput<'_>,
) -> QualifiedLocalRuleSubmission {
    submit_local_project_rule(input, SubmissionBoundary::Delegated)
}

pub fn submit_configured_ordinary_project_rule(
    input: DeclaredVerificationPreflightInput<'_>,
) -> QualifiedLocalRuleSubmission {
    submit_local_project_rule(input, SubmissionBoundary::Ordinary)
}

enum SubmissionBoundary {
    Ordinary,
    Delegated,
}

impl SubmissionBoundary {
    fn scope(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
        target: Option<&CurrentSubmissionTarget>,
    ) -> Option<FinalEffectAuthority> {
        match self {
            Self::Delegated => {
                let (grant, scope) = current_grant(input, target?)?;
                Some(FinalEffectAuthority::CurrentDelegation(grant, scope))
            }
            Self::Ordinary => {
                if input.caller.is_some() {
                    return None;
                }
                let root = input.root.canonicalize().ok()?;
                let relative =
                    format!(".ai/work-items/active/{}.contract.json", input.work_item_id);
                let source =
                    crate::task_authorization::native_record_bytes(&root, Path::new(&relative))
                        .ok()?;
                crate::reject_duplicate_json_keys(&source).ok()?;
                let contract: crate::Contract = serde_json::from_slice(&source).ok()?;
                if !ordinary_submission_scope!(
                    input.caller,
                    contract.authority == "authorized",
                    contract.work_item_id.as_str(),
                    input.work_item_id,
                    contract.task_authorization_policy()
                ) {
                    return None;
                }
                Some(FinalEffectAuthority::OrdinaryContract(
                    Digest::sha256_bytes(&source),
                ))
            }
        }
    }
}

fn submit_local_project_rule(
    input: DeclaredVerificationPreflightInput<'_>,
    boundary: SubmissionBoundary,
) -> QualifiedLocalRuleSubmission {
    use QualifiedLocalRuleRefusal::*;
    use QualifiedLocalRuleSubmission::{AwaitingApproval, AwaitingObservation, Published, Refused};

    if input.purpose != DeclaredVerificationPurpose::Execute
        || crate::validate_work_item_id(input.work_item_id).is_err()
    {
        return Refused(MissingSubmissionScope);
    }
    if matches!(boundary, SubmissionBoundary::Ordinary) && boundary.scope(&input, None).is_none() {
        return Refused(MissingSubmissionScope);
    }
    if matches!(boundary, SubmissionBoundary::Delegated) && input.caller.is_none() {
        return Refused(MissingSubmissionScope);
    }
    let Some(target) = observe_submission_target(input.root, &boundary) else {
        return Refused(CurrentConfiguredTargetUnavailable);
    };
    let Some(grant) = boundary.scope(&input, Some(&target)) else {
        return Refused(MissingSubmissionScope);
    };
    // A delegated submission spends the publication budget it was enrolled in.
    // An ordinary one publishes only what the responsible person approved.
    let lineage = match (&boundary, target.publication_budget.as_ref()) {
        (SubmissionBoundary::Ordinary, _) | (SubmissionBoundary::Delegated, None) => None,
        (SubmissionBoundary::Delegated, Some(budget)) if budget.is_capacity_only() => {
            let Some(lineage) = publication_budget_receipt::verifies_active_capacity_member(
                &input, &target, &grant,
            ) else {
                return Refused(BudgetOriginUnverified);
            };
            Some(lineage)
        }
        (SubmissionBoundary::Delegated, Some(_)) => {
            let linked = publication_budget_receipt::verifies_original_budget_member(
                &input, &target, &grant,
            );
            return Refused(if linked.is_some() {
                BudgetEffectUnavailable
            } else {
                BudgetOriginUnverified
            });
        }
    };
    let prepared = match prepare_managed_rule_review_subject(DeclaredVerificationPreflightInput {
        purpose: input.purpose,
        root: input.root,
        work_item_id: input.work_item_id,
        runtime: input.runtime,
        snapshot: input.snapshot,
        caller: input.caller,
    }) {
        Ok(Some(prepared)) => prepared,
        Err(crate::ObserverError::ReservedProjectRuleMaintenance { .. }) => {
            return Refused(ProjectCannotControlRuleMaintenance);
        }
        _ => return Refused(CandidateGateUnavailable),
    };
    let inspected = prepared.review_configured_publication_candidates(&input);
    let Ok(qualified) = inspected else {
        return Refused(CandidateGateUnavailable);
    };
    if !matches_review(&target, &qualified) {
        return Refused(DestinationChanged);
    }
    let Ok(operation) = cockpit_protocol::digest_json(&serde_json::json!([
        "configured-project-rule-send-v2",
        &target.opaque.repository,
        &target.opaque.endpoint,
        &target.opaque.reference,
        qualified.prior_tip(),
        qualified.candidate_bytes(),
    ])) else {
        return Refused(AttemptJournalUnavailable);
    };
    let Ok(git) = GitRepository::discover(input.root) else {
        return Refused(LocalCommitUnavailable);
    };
    let Ok(layout) = git.topology() else {
        return Refused(LocalCommitUnavailable);
    };
    if layout.kind != GitTopologyKind::LinkedWorktree {
        return Refused(LocalCommitUnavailable);
    }
    let Ok(common) = Dir::open_ambient_dir(&layout.common_dir, cap_std::ambient_authority()) else {
        return Refused(AttemptJournalUnavailable);
    };
    const JOURNAL_DIR: &str = "cockpit-rule-submissions-v2";
    match common.create_dir(JOURNAL_DIR) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(_) => return Refused(AttemptJournalUnavailable),
    }
    let Ok(directory) = common.open_dir_nofollow(JOURNAL_DIR) else {
        return Refused(AttemptJournalUnavailable);
    };
    let journal_path = layout.common_dir.join(JOURNAL_DIR);
    let mut disappeared_origin = None;
    if lineage.is_none() {
        let Ok(retained) = crate::task_authorization::capacity_roster::retained_enrollment_origin(
            &directory,
            &journal_path,
            &target.opaque.repository,
        ) else {
            return Refused(AttemptJournalUnavailable);
        };
        // Same transition rule as review: an enrolled budget cannot disappear.
        if review_optional_publication_budget(retained.as_ref(), None)
            != ConfiguredPublicationBudgetReview::Unenrolled
        {
            if matches!(boundary, SubmissionBoundary::Delegated) {
                return Refused(BudgetOriginUnverified);
            }
            disappeared_origin = retained;
        }
    }
    let journal = RuntimeRuleAttemptJournal::new(&directory, &journal_path);
    if journal.is_claimed(&operation) != Some(false) {
        return AwaitingObservation;
    }

    let Ok(change) = qualified.change_request(input.root, disappeared_origin.as_ref()) else {
        return Refused(CandidateGateUnavailable);
    };
    let permit = match permit_for(input.root, &change) {
        Ok(Some(permit)) => permit,
        Ok(None) => {
            return match await_approval(input.root, &change) {
                Ok(record) if record.state == RuleChangeState::AwaitingApproval => {
                    AwaitingApproval(Box::new(record))
                }
                Ok(record) if record.state == RuleChangeState::Rejected => {
                    Refused(RuleChangeRejected)
                }
                _ => Refused(ApprovalRecordUnavailable),
            };
        }
        Err(_) => return Refused(ApprovalRecordUnavailable),
    };

    let receipt = match freeze_qualified_project_rule(
        input.root,
        input.work_item_id,
        input.runtime,
        &qualified,
        &permit,
        || {
            grant
                .require_current(boundary.scope(&input, Some(&target)))
                .is_ok()
        },
    ) {
        Ok(receipt) => receipt,
        Err(crate::ObserverError::State { message, .. }) => {
            return Refused(NativeRuleCommitDeclined(message));
        }
        Err(_) => return Refused(LocalCommitUnavailable),
    };
    let Ok(final_commit) = qualified
        .private_revision()
        .import_final_commit(&git, &receipt.revision)
    else {
        return Refused(FinalCommitUnverified);
    };
    let Some(fresh) = observe_submission_target(input.root, &boundary) else {
        return Refused(DestinationChanged);
    };
    if fresh.opaque != target.opaque || !matches_review(&fresh, &qualified) {
        return Refused(DestinationChanged);
    }
    if let Err(refusal) = grant.require_current(boundary.scope(&input, Some(&fresh))) {
        return Refused(CurrentAuthority(refusal));
    }
    let Some(push) =
        OrdinaryRulePush::from_qualified_v2(&qualified, &fresh.opaque, &receipt.revision, &permit)
    else {
        return Refused(FinalCommitUnverified);
    };
    if let Some(lineage) = lineage.as_ref() {
        if publication_budget_receipt::verifies_active_capacity_member(&input, &fresh, &grant)
            .as_ref()
            != Some(lineage)
        {
            return Refused(BudgetOriginUnverified);
        }
        let FinalEffectAuthority::CurrentDelegation(child, _) = &grant else {
            return Refused(BudgetOriginUnverified);
        };
        let enrolled = EnrolledParentPublication::from_verified_managed_scope(
            fresh.opaque.repository.clone(),
            lineage.clone(),
            child.clone(),
            operation.clone(),
            qualified.gate_digest().clone(),
        );
        use cockpit_core::governance::parent_effect_budget::ParentSpendDecision;
        #[cfg(test)]
        PRE_PARENT_CLAIM_TEST_HOOK.with(|cell| {
            if let Some(hook) = cell.borrow_mut().take() {
                hook();
            }
        });
        match journal.claim_parent_publication(Some(&enrolled)) {
            ParentSpendDecision::InvokeOnce => {}
            ParentSpendDecision::ObserveOnly => return AwaitingObservation,
            ParentSpendDecision::Exhausted => return Refused(BudgetExhausted),
            _ => return Refused(AttemptJournalUnavailable),
        }
    } else if !matches!(
        attempt_route!(journal.claim_once(&operation)),
        AttemptRoute::CommitOnce
    ) {
        return AwaitingObservation;
    }
    let scope_is_current = || {
        grant
            .require_current(boundary.scope(&input, Some(&fresh)))
            .is_ok()
            && permit.is_current(input.root)
            && lineage.as_ref().is_none_or(|expected| {
                publication_budget_receipt::verifies_active_capacity_member(&input, &fresh, &grant)
                    .as_ref()
                    == Some(expected)
            })
    };
    let sent = match boundary {
        SubmissionBoundary::Ordinary => push.send_confirmed_ordinary_once(
            input.root,
            final_commit,
            &qualified,
            PendingOrdinaryRuleSend {
                operation: &operation,
                journal: &journal,
                work_item: input.work_item_id,
            },
            scope_is_current,
        ),
        SubmissionBoundary::Delegated => {
            push.send_configured_once(input.root, final_commit, None, scope_is_current)
        }
    };
    match sent {
        LocalOrdinaryGitSend::Confirmed => Published(receipt.revision),
        LocalOrdinaryGitSend::Refused | LocalOrdinaryGitSend::Unconfirmed => AwaitingObservation,
    }
}

#[cfg(test)]
mod capacity_native_tests;
