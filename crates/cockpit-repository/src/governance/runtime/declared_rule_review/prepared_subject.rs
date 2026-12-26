use super::{
    ConfiguredRuleReviewBase, MAX_DRAFT_BYTES, PROJECT_RULE_DRAFT_PATH, StagedProjectRuleReview,
    observe_managed_rule_pre_push_destination, prepare_declared_project_rule_review,
};
use crate::governance::project_rule_draft::review_cases::{
    ExactProjectRuleAcceptance, ProjectRuleReviewCases, ReviewCaseFormatError,
};
use crate::governance::rule_approval::{BudgetChange, DisplayedRule, RuleChangeRequest};
use crate::{
    CanonicalContractDocument, DeclaredVerificationPreflightInput, DeclaredVerificationPurpose,
    ObserverError, read_contract_document, repository_id, require_policy_for_verification,
    require_verification_preconditions_with_caller, validate_work_item_id,
};
use cockpit_core::{
    Digest,
    governance::{
        governance_rule_change::RuleChangeBinding,
        project_rule_draft::candidate_certificate::{
            CurrentProductRuleFacts,
            acceptance_cases::{
                CheckedRuleAcceptance, RULE_MAINTENANCE_EFFECT, RuleAcceptanceError,
            },
        },
        project_rule_draft::{ProjectRuleDraft, ProjectRuleEffect, ProjectRuleRestriction},
    },
};
use cockpit_git::{GitRepository, PrivateTestedRevision, with_observation_deadline};
use cockpit_verification::gate_plan::{
    GatePlan, GatePlanInput, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest, plan_gate_route,
};
use std::{
    fs::File,
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

use crate::governance::rule_publication::managed_review_evidence::{
    MANAGED_RULE_REVIEW_NATIVE_IDS, ManagedRuleReviewBinding,
};

pub struct PreparedRuleReviewSubject {
    repository: Digest,
    work_item: String,
    contract_file: Digest,
    contract_model: Digest,
    staged: StagedProjectRuleReview,
    revision: PrivateTestedRevision,
    plan: GatePlan,
}

pub const CONFIGURED_RULE_CANDIDATE_GATE: &str = "configured_project_rule_candidate";
const CONFIGURED_RULE_CANDIDATE_BUDGET: Duration = Duration::from_secs(30);

pub struct QualifiedConfiguredRuleCandidate<'a> {
    subject: &'a PreparedRuleReviewSubject,
    runtime: Digest,
    acceptance: CheckedRuleAcceptance,
    reference: Digest,
    gate_digest: Digest,
}

impl QualifiedConfiguredRuleCandidate<'_> {
    pub fn verified_cases(&self) -> usize {
        self.acceptance.verified_cases()
    }

    pub fn candidate_bytes(&self) -> &Digest {
        self.subject.staged.rule_digest()
    }

    pub fn runtime_digest(&self) -> &Digest {
        &self.runtime
    }

    pub fn reference_digest(&self) -> &Digest {
        &self.reference
    }

    pub fn endpoint_digest(&self) -> &Digest {
        &self.subject.staged.endpoint
    }

    pub fn prior_tip(&self) -> &str {
        self.subject.staged.effective_tip()
    }

    pub fn gate_digest(&self) -> &Digest {
        &self.gate_digest
    }

    pub(crate) fn matches_local_checkout(
        &self,
        contract: &Digest,
        observed: &cockpit_git::LocalStagedCandidate,
        runtime: &cockpit_protocol::RuntimeContext,
    ) -> bool {
        contract == &self.subject.contract_model
            && runtime.runtime_digest == self.runtime
            && observed.index_digest == self.subject.staged.index_digest()
            && observed.parent == self.prior_tip()
            && observed.staged_paths == [PROJECT_RULE_DRAFT_PATH]
    }

    pub(crate) fn private_revision(&self) -> &PrivateTestedRevision {
        &self.subject.revision
    }

    /// Exactly what the responsible person is asked to approve.
    pub(crate) fn change_request(
        &self,
        root: &Path,
        enrolled_origin: Option<&Digest>,
    ) -> Result<RuleChangeRequest, NativeObjectRuleReviewError> {
        let subject = self.subject;
        // A file that vanished from the base is compared with its last version,
        // so removing it elsewhere cannot turn a weaker rule set into an addition.
        let mut removed = false;
        let mut history_unreadable = false;
        let mut previous = None;
        let (current, current_budget) = match subject.staged.effective_base() {
            ConfiguredRuleReviewBase::Current {
                rules,
                publication_budget,
                ..
            } => (Some(rules), publication_budget.as_ref()),
            ConfiguredRuleReviewBase::NoProjectRules { oid } => {
                match GitRepository::discover(root).ok().and_then(|git| {
                    git.last_file_version_bounded(oid, PROJECT_RULE_DRAFT_PATH, MAX_DRAFT_BYTES)
                        .ok()
                }) {
                    Some(None) => {}
                    Some(Some(bytes)) => {
                        removed = true;
                        previous = ProjectRuleReviewCases::parse_exact_candidate(&bytes).ok();
                        history_unreadable = previous.is_none();
                    }
                    None => history_unreadable = true,
                }
                previous.as_ref().map_or((None, None), |previous| {
                    (Some(previous.rules()), previous.publication_budget())
                })
            }
        };
        let proposed = &subject.staged.candidate_review;
        let publication_budget = match (current_budget, proposed.publication_budget()) {
            (None, _) if enrolled_origin.is_some() => BudgetChange::EnrollmentDisappeared,
            (None, None) => BudgetChange::Unchanged,
            (None, Some(_)) => BudgetChange::Added,
            (Some(_), None) => BudgetChange::Removed,
            (Some(old), Some(new)) if old == new => BudgetChange::Unchanged,
            (Some(_), Some(_)) => BudgetChange::Changed,
        };
        let canonical = root
            .canonicalize()
            .map_err(|_| NativeObjectRuleReviewError::CurrentSubjectUnavailable)?;
        Ok(RuleChangeRequest {
            schema_version: 1,
            repository: repository_id(&canonical).to_string(),
            work_item: subject.work_item.clone(),
            endpoint: self.endpoint_digest().to_string(),
            reference: self.reference.to_string(),
            prior_tip: self.prior_tip().to_owned(),
            candidate: self.candidate_bytes().to_string(),
            current_rules: current.map(displayed_rules).unwrap_or_default(),
            proposed_rules: displayed_rules(proposed.rules()),
            removes_or_weakens: history_unreadable
                || current.is_some_and(|rules| !rules.is_retained_by(proposed.rules())),
            rules_removed_outside_approval: removed,
            publication_budget,
        })
    }
}

fn displayed_rules(rules: &ProjectRuleDraft) -> Vec<DisplayedRule> {
    rules
        .rules()
        .map(|rule| {
            let selector = rule.selector();
            DisplayedRule {
                id: rule.id().as_str().to_owned(),
                effect: effect_label(selector.effect()).to_owned(),
                target: selector.target().as_str().to_owned(),
                destination: selector
                    .destination()
                    .map(|value| value.as_str().to_owned()),
                restriction: restriction_label(rule.restriction()).to_owned(),
            }
        })
        .collect()
}

#[derive(Debug)]
pub struct NativeObjectRuleReview {
    repository: Digest,
    contract: Digest,
    candidate: Digest,
    endpoint: Digest,
    staged_index: String,
    tree: String,
    tested_revision: String,
    effective_tip: String,
    gate_plan_digest: String,
    acceptance: ExactProjectRuleAcceptance,
}

impl NativeObjectRuleReview {
    pub fn verified_cases(&self) -> usize {
        self.acceptance.verified_cases()
    }

    pub fn recheck_rule_binding(
        &self,
        subject: &PreparedRuleReviewSubject,
        input: &DeclaredVerificationPreflightInput<'_>,
        current: &ManagedRuleReviewBinding,
        facts: &CurrentProductRuleFacts,
        evaluator_plan_digest: &Digest,
    ) -> Result<(), ObserverError> {
        let (product_policy, authority) = facts.version();
        if !self.matches_subject(subject)
            || !self.acceptance.matches_rule_version(&current.rule)
            || &current.rule.product_policy != product_policy
            || &current.rule.authority != authority
        {
            return Err(ObserverError::State {
                path: input.root.join(PROJECT_RULE_DRAFT_PATH),
                message: "managed_rule_acceptance_changed: checked rule cases, policy or principal version differs".into(),
            });
        }
        subject.recheck_existing_result_binding(
            input,
            current,
            current.rule.clone(),
            evaluator_plan_digest,
        )
    }

    pub fn matches_subject(&self, subject: &PreparedRuleReviewSubject) -> bool {
        self.repository == subject.repository
            && self.contract == subject.contract_file
            && self.candidate == *subject.staged.rule_digest()
            && self.endpoint == subject.staged.endpoint
            && self.staged_index == subject.staged.index_digest()
            && self.tree == subject.revision.tree_oid()
            && self.tested_revision == subject.revision.tested_revision()
            && self.effective_tip == subject.staged.effective_tip()
            && self.gate_plan_digest == subject.plan.receipt_digest
            && self.acceptance.candidate_bytes() == subject.staged.rule_digest()
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum NativeObjectRuleReviewError {
    GateDeadlineExceeded,
    ExactSourceUnavailable,
    RuleBytesDoNotMatch,
    CurrentSubjectUnavailable,
    InvalidRuleCases(ReviewCaseFormatError),
    RuleCasesRejected(RuleAcceptanceError),
}

impl PreparedRuleReviewSubject {
    pub fn private_revision(&self) -> &PrivateTestedRevision {
        &self.revision
    }

    pub fn gate_plan(&self) -> &GatePlan {
        &self.plan
    }

    pub fn work_item(&self) -> &str {
        &self.work_item
    }

    pub fn contract_model_digest(&self) -> &Digest {
        &self.contract_model
    }

    pub fn recheck_subject_at_result_boundary(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
    ) -> Result<(), ObserverError> {
        let state = |message: &str| ObserverError::State {
            path: input.root.join(PROJECT_RULE_DRAFT_PATH),
            message: message.to_owned(),
        };
        const SUBJECT: &str =
            "managed_rule_subject_changed: exact repository, Work Item or Contract changed";
        const SOURCE: &str =
            "managed_rule_source_changed: exact configured branch or staged rules changed";
        if input.purpose != DeclaredVerificationPurpose::Execute
            || self.work_item != input.work_item_id
            || self.repository != repository_id(input.root)
        {
            return Err(state(SUBJECT));
        }
        let path = input.root.join(format!(
            ".ai/work-items/active/{}.contract.json",
            self.work_item
        ));
        let verify_contract = |document: &CanonicalContractDocument| {
            same_prepared_subject!(
                &self.contract_file,
                &document.file_digest,
                &self.contract_model,
                &document.digest,
                self.work_item.as_str(),
                document.contract.work_item_id.as_str(),
                self.repository.as_str(),
                document.contract.repository_id.as_str()
            )
        };
        let git = GitRepository::discover(input.root).map_err(|_| state(SOURCE))?;
        let recheck_caller = || {
            let snapshot = git.snapshot().map_err(|_| state(SOURCE))?;
            require_policy_for_verification(input.root, input.work_item_id)?;
            require_verification_preconditions_with_caller(
                input.root,
                input.work_item_id,
                input.runtime,
                &snapshot,
                input.caller,
            )
        };
        recheck_caller()?;
        let current = read_contract_document(&path)?;
        if !verify_contract(&current) {
            return Err(state(SUBJECT));
        }

        self.revision.verify_current_checkout().map_err(|_| state(
            "managed_rule_private_revision_changed: exact reviewed checkout cannot be read back",
        ))?;
        let observed = prepare_declared_project_rule_review(
            input.root,
            &current.contract.scope,
            &current.contract.out_of_scope,
        )
        .map_err(|_| state(SOURCE))?;
        if observed.as_ref() != Some(&self.staged) {
            return Err(state(SOURCE));
        }
        if !verify_contract(&read_contract_document(&path)?) {
            return Err(state(SUBJECT));
        }
        recheck_caller()?;
        Ok(())
    }

    pub fn recheck_existing_result_binding(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
        earlier: &ManagedRuleReviewBinding,
        current_rule: RuleChangeBinding,
        evaluator_plan_digest: &Digest,
    ) -> Result<(), ObserverError> {
        self.recheck_subject_at_result_boundary(input)?;
        let mismatch = |message: &str| ObserverError::State {
            path: input.root.join(PROJECT_RULE_DRAFT_PATH),
            message: message.to_owned(),
        };
        let current = self.proposed_binding(current_rule).ok_or_else(|| {
            mismatch(
                "managed_rule_binding_changed: exact Runtime rule authority or candidate differs",
            )
        })?;
        let rule = GitRepository::discover(input.root)
            .and_then(|git| {
                git.read_exact_staged_regular_file(PROJECT_RULE_DRAFT_PATH, MAX_DRAFT_BYTES)
            })
            .map_err(|_| mismatch("managed_rule_source_changed: exact staged rule unavailable"))?
            .ok_or_else(|| {
                mismatch("managed_rule_source_changed: exact staged rule unavailable")
            })?;
        earlier
            .check_inputs(&current, &rule.bytes, evaluator_plan_digest, &self.plan)
            .map_err(|_| {
                mismatch("managed_rule_binding_changed: exact typed evidence subject differs")
            })
    }

    pub fn review_exact_object_source(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
        facts: Option<&CurrentProductRuleFacts>,
    ) -> Result<NativeObjectRuleReview, NativeObjectRuleReviewError> {
        use NativeObjectRuleReviewError::*;
        let cases = self.current_exact_cases(input)?;
        let acceptance = cases.check(facts).map_err(RuleCasesRejected)?;
        self.revision
            .verify_current_checkout()
            .map_err(|_| ExactSourceUnavailable)?;
        Ok(NativeObjectRuleReview {
            repository: self.repository.clone(),
            contract: self.contract_file.clone(),
            candidate: self.staged.rule_digest().clone(),
            endpoint: self.staged.endpoint.clone(),
            staged_index: self.staged.index_digest().to_owned(),
            tree: self.revision.tree_oid().to_owned(),
            tested_revision: self.revision.tested_revision().to_owned(),
            effective_tip: self.staged.effective_tip().to_owned(),
            gate_plan_digest: self.plan.receipt_digest.clone(),
            acceptance,
        })
    }

    pub fn review_configured_publication_candidates(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
    ) -> Result<QualifiedConfiguredRuleCandidate<'_>, NativeObjectRuleReviewError> {
        self.review_configured_publication_before(
            input,
            Instant::now() + CONFIGURED_RULE_CANDIDATE_BUDGET,
        )
    }

    pub fn review_configured_publication_before(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
        cutoff: Instant,
    ) -> Result<QualifiedConfiguredRuleCandidate<'_>, NativeObjectRuleReviewError> {
        use NativeObjectRuleReviewError::*;
        let deadline = cutoff.min(Instant::now() + CONFIGURED_RULE_CANDIDATE_BUDGET);
        if Instant::now() >= deadline {
            return Err(GateDeadlineExceeded);
        }
        let evaluation = with_observation_deadline(deadline, || {
            let cases = self.current_exact_cases(input)?;
            let current = observe_managed_rule_pre_push_destination(input.root, input.work_item_id)
                .map_err(|_| CurrentSubjectUnavailable)?
                .ok_or(CurrentSubjectUnavailable)?;
            if !same_configured_review_gate!(
                current.repository_id(),
                &self.repository,
                current.work_item(),
                self.work_item.as_str(),
                current.contract(),
                &self.contract_file,
                current.endpoint(),
                &self.staged.endpoint,
                current.observed_parent(),
                self.staged.effective_tip(),
                current.staged_rule(),
                self.staged.rule_digest(),
                Instant::now() < deadline
            ) {
                return Err(CurrentSubjectUnavailable);
            }
            let acceptance = cases
                .check_configured_publication()
                .map_err(RuleCasesRejected)?;
            self.revision
                .verify_current_checkout()
                .map_err(|_| ExactSourceUnavailable)?;
            let prior_rule = match self.staged.effective_base() {
                ConfiguredRuleReviewBase::Current { rules_digest, .. } => Some(rules_digest),
                ConfiguredRuleReviewBase::NoProjectRules { .. } => None,
            };
            let runtime = &input.runtime.runtime_digest;
            let evidence = serde_json::to_vec(&(
                CONFIGURED_RULE_CANDIDATE_GATE,
                "v2",
                RULE_MAINTENANCE_EFFECT,
                runtime,
                current.repository_id(),
                current.work_item(),
                current.contract(),
                current.endpoint(),
                current.reference_digest(),
                current.observed_parent(),
                prior_rule,
                self.revision.tree_oid(),
                self.revision.tested_revision(),
                cases.candidate_bytes(),
                acceptance.verified_cases(),
            ))
            .map_err(|_| ExactSourceUnavailable)?;
            Ok(QualifiedConfiguredRuleCandidate {
                subject: self,
                runtime: runtime.clone(),
                acceptance,
                reference: current.reference_digest().clone(),
                gate_digest: Digest::sha256_bytes(&evidence),
            })
        });
        if Instant::now() >= deadline {
            Err(GateDeadlineExceeded)
        } else {
            evaluation
        }
    }

    fn current_exact_cases(
        &self,
        input: &DeclaredVerificationPreflightInput<'_>,
    ) -> Result<ProjectRuleReviewCases, NativeObjectRuleReviewError> {
        use NativeObjectRuleReviewError::*;
        let verify = || {
            self.revision
                .verify_current_checkout()
                .map_err(|_| ExactSourceUnavailable)
        };
        verify()?;
        let mut bytes = Vec::new();
        File::open(self.revision.root().join(PROJECT_RULE_DRAFT_PATH))
            .and_then(|file| {
                file.take(MAX_DRAFT_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| ExactSourceUnavailable)?;
        if bytes.len() > MAX_DRAFT_BYTES
            || Digest::sha256_bytes(&bytes) != *self.staged.rule_digest()
        {
            return Err(RuleBytesDoNotMatch);
        }
        let cases =
            ProjectRuleReviewCases::parse_exact_candidate(&bytes).map_err(InvalidRuleCases)?;
        if cases != self.staged.candidate_review {
            return Err(RuleBytesDoNotMatch);
        }
        self.recheck_subject_at_result_boundary(input)
            .map_err(|_| CurrentSubjectUnavailable)?;
        Ok(cases)
    }

    pub fn proposed_binding(&self, rule: RuleChangeBinding) -> Option<ManagedRuleReviewBinding> {
        let effective_rules = match self.staged.effective_base() {
            ConfiguredRuleReviewBase::Current { rules_digest, .. } => Some(rules_digest.clone()),
            ConfiguredRuleReviewBase::NoProjectRules { .. } => None,
        };
        if rule.endpoint != self.staged.endpoint
            || rule.parent != effective_rules
            || rule.candidate != *self.staged.rule_digest()
        {
            return None;
        }
        Some(ManagedRuleReviewBinding {
            repository_id: self.repository.clone(),
            contract_digest: self.contract_file.clone(),
            staged_tree: Digest::sha256_bytes(self.revision.tree_oid().as_bytes()),
            tested_revision: self.revision.tested_revision().to_owned(),
            review_base_revision: self.revision.original_parent_oid().to_owned(),
            effective_remote_tip: self.staged.effective_tip().to_owned(),
            effective_rule_digest: effective_rules,
            rule,
        })
    }
}

pub fn prepare_managed_rule_review_subject(
    input: DeclaredVerificationPreflightInput<'_>,
) -> Result<Option<PreparedRuleReviewSubject>, ObserverError> {
    if input.purpose != DeclaredVerificationPurpose::Execute {
        return Ok(None);
    }
    let recheck_admission = || {
        require_policy_for_verification(input.root, input.work_item_id)?;
        require_verification_preconditions_with_caller(
            input.root,
            input.work_item_id,
            input.runtime,
            input.snapshot,
            input.caller,
        )
    };
    validate_work_item_id(input.work_item_id)?;
    recheck_admission()?;
    let relative = format!(".ai/work-items/active/{}.contract.json", input.work_item_id);
    let document = read_contract_document(&input.root.join(relative))?;
    let state = |message: &str| ObserverError::State {
        path: input.root.join(PROJECT_RULE_DRAFT_PATH),
        message: message.to_owned(),
    };
    let staged = prepare_declared_project_rule_review(
        input.root,
        &document.contract.scope,
        &document.contract.out_of_scope,
    )
    .map_err(|error| match error {
        super::DeclaredRuleReviewError::InvalidDraft(
            ReviewCaseFormatError::ReservedRuleMaintenance,
        ) => ObserverError::ReservedProjectRuleMaintenance {
            path: input.root.join(PROJECT_RULE_DRAFT_PATH),
        },
        _ => state(
            "managed_rule_source_changed: exact configured branch or staged rules unavailable",
        ),
    })?;
    let Some(staged) = staged else {
        return Ok(None);
    };
    let subject =
        prepare_subject(input.root, input.work_item_id, &document, staged).map_err(state)?;
    recheck_admission()?;
    Ok(Some(subject))
}

fn prepare_subject(
    root: &Path,
    work_item: &str,
    document: &CanonicalContractDocument,
    staged: StagedProjectRuleReview,
) -> Result<PreparedRuleReviewSubject, &'static str> {
    const CONTRACT: &str =
        "managed_rule_contract_changed: current Work Item or exact Contract binding is unavailable";
    const STAGED: &str =
        "managed_rule_candidate_unverified: exact private rule-only source is unavailable";
    const MOVED: &str =
        "managed_rule_source_changed: verify the current configured branch and rule again";
    const PLAN: &str =
        "managed_rule_plan_unverified: installed Gate plan missed required rule verification";
    validate_work_item_id(work_item).map_err(|_| CONTRACT)?;
    let repo = repository_id(root);
    if document.contract.work_item_id != work_item
        || document.contract.repository_id != repo.as_str()
        || document.contract.base_revision != staged.effective_tip()
    {
        return Err(CONTRACT);
    }
    let relative_contract = format!(".ai/work-items/active/{work_item}.contract.json");
    let gi = GitRepository::discover(root).map_err(|_| STAGED)?;
    let read_stage = || {
        gi.read_exact_staged_regular_file(PROJECT_RULE_DRAFT_PATH, MAX_DRAFT_BYTES)
            .map_err(|_| STAGED)?
            .ok_or(STAGED)
    };
    let witness = read_stage()?;
    if witness.head_oid != staged.local_parent_oid()
        || witness.index_digest != staged.index_digest()
        || Digest::sha256_bytes(&witness.bytes) != *staged.rule_digest()
    {
        return Err(MOVED);
    }
    let tree = gi
        .materialize_isolated_staged_regular_tree(
            PROJECT_RULE_DRAFT_PATH,
            MAX_DRAFT_BYTES,
            &witness,
        )
        .map_err(|_| STAGED)?;
    let snapshot = tree.materialize_execution_snapshot().map_err(|_| STAGED)?;
    let revision = tree
        .materialize_private_tested_revision(snapshot)
        .map_err(|_| STAGED)?;
    let registry = REGISTERED_REPOSITORY_GATE_MANIFEST;
    let plan = plan_gate_route(
        &load_manifest(registry).map_err(|_| PLAN)?,
        &GatePlanInput {
            base_revision: revision.original_parent_oid().to_owned(),
            head_revision: revision.tested_revision().to_owned(),
            stage: "pre_ci".to_owned(),
            risk: document.contract.risk.clone(),
            changed_paths: vec![PROJECT_RULE_DRAFT_PATH.to_owned()],
            manifest_digest: Digest::sha256_bytes(registry).to_string(),
            contract_path: Some(relative_contract.clone()),
            contract_digest: Some(document.file_digest.to_string()),
            contract_risk: Some(document.contract.risk.clone()),
            ..GatePlanInput::default()
        },
    )
    .map_err(|_| PLAN)?;
    if plan.validate_receipt_digest().is_err()
        || MANAGED_RULE_REVIEW_NATIVE_IDS.iter().any(|id| {
            plan.required_gate_ids
                .iter()
                .filter(|seen| seen.as_str() == *id)
                .count()
                != 1
                || plan
                    .execution_order
                    .iter()
                    .filter(|seen| seen.as_str() == *id)
                    .count()
                    != 1
        })
    {
        return Err(PLAN);
    }
    let current = read_contract_document(&root.join(relative_contract)).map_err(|_| CONTRACT)?;
    if !same_prepared_subject!(
        &current.file_digest,
        &document.file_digest,
        &current.digest,
        &document.digest,
        current.contract.work_item_id.as_str(),
        work_item,
        repository_id(root),
        repo
    ) {
        return Err(CONTRACT);
    }
    let current_staged = prepare_declared_project_rule_review(
        root,
        &current.contract.scope,
        &current.contract.out_of_scope,
    )
    .map_err(|_| MOVED)?
    .ok_or(MOVED)?;
    if current_staged != staged || read_stage()? != witness {
        return Err(MOVED);
    }
    Ok(PreparedRuleReviewSubject {
        repository: repo,
        work_item: work_item.to_owned(),
        contract_file: document.file_digest.clone(),
        contract_model: document.digest.clone(),
        staged,
        revision,
        plan,
    })
}

mod prepared_rule;
use prepared_rule::{same_configured_review_gate, same_prepared_subject};

/// Display labels for the exact change shown to the person deciding.
const fn effect_label(effect: ProjectRuleEffect) -> &'static str {
    match effect {
        ProjectRuleEffect::ReadProtected => "read_protected",
        ProjectRuleEffect::Write => "write",
        ProjectRuleEffect::Export => "export",
        ProjectRuleEffect::Publish => "publish",
        ProjectRuleEffect::Delete => "delete",
    }
}

const fn restriction_label(restriction: ProjectRuleRestriction) -> &'static str {
    match restriction {
        ProjectRuleRestriction::Deny => "deny",
        ProjectRuleRestriction::RequireReview => "require_review",
    }
}
