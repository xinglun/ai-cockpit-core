use super::superseded_review::{ReviewPlanReason, superseded_review_plan};
use super::{
    Contract, EvidenceState, ObserverError, PROJECTION_LOCALE_SUFFIXES, RepositorySnapshot,
    RuntimeContext, declared_scope_allows_path, documentation_projection_findings_for_phase,
    documentation_projection_is_required, documentation_projection_policy,
    is_verification_evidence_class, projection_identity_fields, projection_page_path,
    projection_parity_path, read_contract, read_governance_bytes, validate_work_item_id,
    verification_evidence_state,
};
use cockpit_core::governance_reachability::PreparedStartRoute;
use cockpit_git::GitRepository;
use cockpit_verification::documentation_reader::{
    DOCUMENTATION_FRONTMATTER_KEYS, work_item_frontmatter_findings,
};
use cockpit_verification::gate_plan::PrePushRegression;
use cockpit_verification::historical_parity::HistoricalParityPolicy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[path = "execution_checklist_gate_preparation.rs"]
mod gate_preparation;

use gate_preparation::{
    ChecklistPrePushRegression, ChecklistPublicHelp, GatePreparationAdvisory,
    expects_core_manifest, missing_manifest_affects_pre_push, preparation_registry,
    project_gate_preparation, relevant_regressions,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionChecklist {
    schema_version: u32,
    documentation: DocumentationApplicability,
    documents: Vec<ChecklistDocument>,
    evidence: Vec<ChecklistEvidence>,
    verification_commands: Vec<cockpit_protocol::VerificationDeclaration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ordinary_cleanup: Option<OrdinaryCleanupPreparation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    superseded_review_closeout: Option<ChecklistReviewCloseout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hosted_merge_handoff: Option<HostedMergeHandoff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public_help_preparation: Option<ChecklistPublicHelp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pre_push_checks: Vec<ChecklistPrePushRegression>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gate_preparation_advisory: Option<GatePreparationAdvisory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prepared_start_route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    knowledge_recommendation: Option<KnowledgeRecommendation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum HostedMergeCleanupRoute {
    Ordinary,
    ResourceBound,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostedMergeHandoff {
    work_item_id: String,
    route: HostedMergeCleanupRoute,
    before_merge: String,
    after_merge: String,
    cleanup: String,
    completion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prior_review_disposition: Option<PriorReviewDisposition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PriorReviewChoice {
    Retain,
    Retire,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PriorReviewDisposition {
    choices: [PriorReviewChoice; 2],
    before_merge: String,
    after_authorized_retirement: String,
}

impl HostedMergeHandoff {
    fn for_contract(contract: &Contract) -> Self {
        let (route, before_merge, after_merge, cleanup) = if contract.resource_context.is_some() {
            (
                HostedMergeCleanupRoute::ResourceBound,
                "Before requesting the hosted merge, bind the existing finalization plan to this original Work Item, reviewed PR or MR, and exact source revision. Keep an unresolved handoff pending.",
                "Verify the hosted merge and collect the declared post-merge evidence in the original Work Item before archiving. Continue through the existing resource-bound finalization and close admissions.",
                "Follow the existing resource-bound finalization plan and verify its exact receipt before close. A hosted merge does not authorize cleanup.",
            )
        } else {
            (
                HostedMergeCleanupRoute::Ordinary,
                "For ordinary governance delivery, commit the archive and the authorized close decision before the ordinary delivery merge. Do not include private Work Item records in a source-only delivery; that delivery does not close the Work Item.",
                "Verify the reviewed head and intended target, then confirm both records reached the target before cleanup. A source-only delivery does not prove either record reached the governance target.",
                "Follow the ordinary close and ordinary-cleanup actions. The ordinary-cleanup receipt verifies local resources only.",
            )
        };
        Self {
            work_item_id: contract.work_item_id.clone(),
            route,
            before_merge: before_merge.into(),
            after_merge: after_merge.into(),
            cleanup: cleanup.into(),
            completion: "Report the remote branch, local branch and worktree separately. Retained work or an unconfirmed offline observation is not deletion. Preserve unique commits and local changes; never infer completion from the merge alone.".into(),
            prior_review_disposition: Some(PriorReviewDisposition {
                choices: [PriorReviewChoice::Retain, PriorReviewChoice::Retire],
                before_merge: "If this delivery takes over work from an earlier hosted PR or MR, record for each exact review whether to retain or retire it. If none are known, report that without asserting provider state. A related link is not a replacement record or close authorization. For retirement, use the existing predecessor and successor decision and read its current superseded-review plan.".into(),
                after_authorized_retirement: "Keep the original Work Item in follow-up and verify the old review is closed at the provider before treating retirement as complete. If the provider observation is unavailable or uncertain, leave it pending; do not resend a close request or delete a branch based on an unconfirmed result.".into(),
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrdinaryCleanupPreparation {
    work_item_id: String,
    entrypoints: [String; 2],
    result_field: String,
    scope: String,
    next_step: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnowledgeRecommendation {
    priority: String,
    context_work_item_id: String,
    query_required: bool,
    repository_scope: String,
    result_limit: usize,
    wider_fallback_limit: usize,
    initial_query: serde_json::Value,
    wider_query_if_confirmed_empty: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope_transition_id: Option<cockpit_core::Digest>,
}

impl KnowledgeRecommendation {
    fn for_work_item(root: &Path, work_item_id: &str) -> Self {
        use cockpit_knowledge::experience::DEFAULT_EXPERIENCE_LIMIT;
        let query = |context: Option<&str>| {
            let mut cli = vec![
                "knowledge".into(),
                "query".into(),
                "--repo".into(),
                root.to_string_lossy().into_owned(),
                "--experience".into(),
            ];
            let mut arguments = serde_json::json!({"view": "experience"});
            if let Some(id) = context {
                cli.extend(["--context-work-item".into(), id.into()]);
                arguments["contextWorkItemId"] = serde_json::json!(id);
            }
            serde_json::json!({
                "cli": {"argv": cli},
                "mcp": {"tool": "knowledge_query", "arguments": arguments}
            })
        };
        Self {
            priority: "strong_recommendation".into(),
            context_work_item_id: work_item_id.into(),
            query_required: false,
            repository_scope: "current_project_only".into(),
            result_limit: DEFAULT_EXPERIENCE_LIMIT,
            wider_fallback_limit: 1,
            initial_query: query(Some(work_item_id)),
            wider_query_if_confirmed_empty: query(None),
            scope_transition_id: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScopeRecommendationState {
    admitted_scope: cockpit_core::Digest,
    pending: Option<PendingScopeRecommendation>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingScopeRecommendation {
    effective_scope: cockpit_core::Digest,
    contract: cockpit_core::Digest,
    transition_id: cockpit_core::Digest,
}

const SCOPE_RECOMMENDATION_STATE: &str = "knowledgeScopeRecommendationState";

fn effective_scope_digest(contract: &serde_json::Value) -> Option<cockpit_core::Digest> {
    let paths = |key| -> Option<std::collections::BTreeSet<String>> {
        contract
            .get(key)?
            .as_array()?
            .iter()
            .map(|path| {
                let input = path.as_str()?.trim().replace('\\', "/");
                if super::scope_pattern_is_unsafe(&input) {
                    return None;
                }
                let normalized = super::normalized_scope_pattern(&input);
                (!normalized.is_empty()).then_some(normalized)
            })
            .collect()
    };
    let within = |pattern: &str, member: &str| -> bool {
        if pattern == member || pattern == "**" {
            return true;
        }
        let Some(prefix) = super::simple_scope_prefix(pattern) else {
            return false;
        };
        let member = super::simple_scope_prefix(member).unwrap_or(member);
        !super::scope_pattern_has_glob(member)
            && (member == prefix
                || member
                    .strip_prefix(prefix)
                    .is_some_and(|suffix| suffix.starts_with('/')))
    };
    let minimal = |set: std::collections::BTreeSet<String>| -> Vec<String> {
        set.iter()
            .filter(|member| {
                !set.iter()
                    .any(|pattern| pattern != *member && within(pattern, member))
            })
            .cloned()
            .collect()
    };
    let excluded = minimal(if contract.get("outOfScope").is_some() {
        paths("outOfScope")?
    } else {
        Default::default()
    });
    let included: Vec<_> = minimal(paths("scope")?)
        .into_iter()
        .filter(|pattern| !excluded.iter().any(|exclusion| within(exclusion, pattern)))
        .collect();
    let excluded: Vec<_> = excluded
        .into_iter()
        .filter(|exclusion| {
            included.iter().any(|pattern| {
                super::scope_pattern_relation(exclusion, pattern) != super::ScopeRelation::Disjoint
            })
        })
        .collect();
    cockpit_protocol::digest_json(&serde_json::json!([included, excluded])).ok()
}

pub(super) fn stage_knowledge_scope_recommendation(
    summary: &mut serde_json::Value,
    before: &serde_json::Value,
    after: &serde_json::Value,
    before_contract: &cockpit_core::Digest,
    after_contract: &cockpit_core::Digest,
    sequence: u64,
) {
    let (Some(before_scope), Some(after_scope)) = (
        effective_scope_digest(before),
        effective_scope_digest(after),
    ) else {
        return;
    };
    let Some(mut state) = read_knowledge_scope_state(summary) else {
        return;
    };
    if before_scope == after_scope && state.pending.is_none() {
        return;
    }
    if state.admitted_scope == after_scope {
        state.pending = None;
    } else {
        let transition_id = state
            .pending
            .as_ref()
            .filter(|pending| pending.effective_scope == after_scope)
            .map(|pending| pending.transition_id.clone())
            .unwrap_or_else(|| {
                cockpit_core::Digest::sha256_bytes(format!(
                "knowledge-scope-v1:{sequence}:{before_contract}:{after_contract}:{after_scope}"
            ).as_bytes())
            });
        state.pending = Some(PendingScopeRecommendation {
            effective_scope: after_scope,
            contract: after_contract.clone(),
            transition_id,
        });
    }
    if let Ok(value) = serde_json::to_value(state) {
        summary[SCOPE_RECOMMENDATION_STATE] = value;
    }
}

fn read_knowledge_scope_state(summary: &serde_json::Value) -> Option<ScopeRecommendationState> {
    serde_json::from_value(summary.get(SCOPE_RECOMMENDATION_STATE)?.clone()).ok()
}

fn unrecorded_admitted_scope(
    summary: &serde_json::Value,
    contract: &serde_json::Value,
) -> Option<cockpit_core::Digest> {
    let current = effective_scope_digest(contract)?;
    if summary.get(SCOPE_RECOMMENDATION_STATE).is_some() {
        let previous = read_knowledge_scope_state(summary)?;
        if previous.pending.is_some() || previous.admitted_scope == current {
            return None;
        }
    }
    Some(current)
}

pub(super) fn knowledge_scope_projection_needed(
    summary: &serde_json::Value,
    contract: &serde_json::Value,
) -> bool {
    read_knowledge_scope_state(summary).is_some_and(|state| state.pending.is_some())
        || unrecorded_admitted_scope(summary, contract).is_some()
}

pub(super) fn record_admitted_knowledge_scope_baseline(
    summary: &mut serde_json::Value,
    contract: &serde_json::Value,
) -> bool {
    let Some(admitted_scope) = unrecorded_admitted_scope(summary, contract) else {
        return false;
    };
    let Ok(state) = serde_json::to_value(ScopeRecommendationState {
        admitted_scope,
        pending: None,
    }) else {
        return false;
    };
    summary[SCOPE_RECOMMENDATION_STATE] = state;
    true
}

pub(super) fn admit_knowledge_scope_recommendation(
    root: &Path,
    work_item_id: &str,
    summary: &mut serde_json::Value,
    contract: &cockpit_core::Digest,
) -> Option<serde_json::Value> {
    let mut state = read_knowledge_scope_state(summary)?;
    let pending = state.pending.take()?;
    if pending.contract != *contract || pending.effective_scope == state.admitted_scope {
        return None;
    }
    state.admitted_scope = pending.effective_scope;
    summary[SCOPE_RECOMMENDATION_STATE] = serde_json::to_value(state).ok()?;
    let mut notice = KnowledgeRecommendation::for_work_item(root, work_item_id);
    notice.scope_transition_id = Some(pending.transition_id);
    serde_json::to_value(notice).ok()
}

#[derive(Debug, PartialEq, Eq)]
pub struct PrePushRegressionPlan {
    pub checks: Vec<PrePushRegression>,
    source_binding: Option<(Option<String>, cockpit_core::Digest)>,
}

pub fn pre_push_regression_plan(
    root: &Path,
    id: &str,
) -> Result<PrePushRegressionPlan, ObserverError> {
    let registry = preparation_registry(root)?;
    if registry.is_some_and(<[_]>::is_empty) {
        return Ok(PrePushRegressionPlan {
            checks: Vec::new(),
            source_binding: None,
        });
    }
    validate_work_item_id(id)?;
    let contract = read_contract(&root.join(format!(".ai/work-items/active/{id}.contract.json")));
    let Some(registry) = registry else {
        let failure = |message: &str| ObserverError::State {
            path: root.to_owned(),
            message: format!(
                "{message}. Continue independent work; restore the registered manifest and recheck the original Work Item {id}"
            ),
        };
        let base = contract
            .as_ref()
            .ok()
            .map(|contract| contract.base_revision.as_str());
        if expects_core_manifest(root, base)
            .map_err(|_| failure("could not confirm whether the manifest is required"))?
        {
            let contract = contract?;
            if missing_manifest_affects_pre_push(&contract.scope, &contract.out_of_scope, true)
                .map_err(failure)?
            {
                return Err(failure(
                    "the registered pre-push regression manifest is absent",
                ));
            }
            let observed = pre_push_snapshot(root, &contract)?;
            if missing_manifest_affects_pre_push(&observed.changed_paths, &[], false)
                .map_err(failure)?
            {
                return Err(failure(
                    "the registered pre-push regression manifest is absent",
                ));
            }
        }
        return Ok(PrePushRegressionPlan {
            checks: Vec::new(),
            source_binding: None,
        });
    };
    let contract = contract?;
    let snapshot = pre_push_snapshot(root, &contract)?;
    let (paths, exclusions): (&[String], &[String]) = if snapshot.changed_paths.is_empty() {
        (&contract.scope, &contract.out_of_scope)
    } else {
        (&snapshot.changed_paths, &[])
    };
    Ok(PrePushRegressionPlan {
        checks: relevant_regressions(registry, paths, exclusions)
            .cloned()
            .collect(),
        source_binding: Some((snapshot.head.clone(), super::snapshot_digest(&snapshot)?)),
    })
}

fn pre_push_snapshot(
    root: &Path,
    contract: &Contract,
) -> Result<RepositorySnapshot, ObserverError> {
    GitRepository::discover(root)
        .and_then(|repository| repository.snapshot_against(&contract.base_revision))
        .map_err(|error| ObserverError::State {
            path: root.to_owned(),
            message: format!("could not determine pre-push regression impact: {error}"),
        })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistReviewCloseout {
    predecessor_work_item_id: String,
    reason: ReviewPlanReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_review_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replacement_review_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentationApplicability {
    Required,
    NotApplicable,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistDocument {
    path: String,
    kind: DocumentKind,
    status: DocumentStatus,
    required_frontmatter: BTreeMap<String, Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_template: Option<String>,
    findings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clean_parity_template: Option<CleanParityTemplate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CleanParityTemplate {
    table_header: String,
    pending_row: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentKind {
    WorkItemPage,
    ParityRegistration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentStatus {
    NeedsPreparation,
    NoPreparationIssueFound,
    OutsideDeclaredScope,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistEvidence {
    kind: EvidenceKind,
    stage: EvidenceStage,
    path_or_class: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<VerificationReceiptStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VerificationReceiptStatus {
    PendingGeneration,
    Ready,
    Stale,
    Contradictory,
    Unknown,
}

impl From<EvidenceState> for VerificationReceiptStatus {
    fn from(state: EvidenceState) -> Self {
        match state {
            EvidenceState::Missing => Self::PendingGeneration,
            EvidenceState::Complete => Self::Ready,
            EvidenceState::Stale => Self::Stale,
            EvidenceState::Contradictory => Self::Contradictory,
            EvidenceState::Unknown => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceKind {
    RequiredEvidenceClass,
    RuntimeRecord,
    ProviderRecord,
    HumanDecision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceStage {
    BeforeReview,
    BeforeFinish,
    AfterArchive,
    BeforeClose,
}

impl ExecutionChecklist {
    pub(super) fn record_prepared_start_route(&mut self, route: PreparedStartRoute) {
        self.prepared_start_route = Some(route.code().into());
    }

    pub(super) fn show_admitted_knowledge_scope(&mut self, notice: Option<serde_json::Value>) {
        self.knowledge_recommendation = notice.and_then(|value| serde_json::from_value(value).ok());
    }

    fn unavailable() -> Self {
        Self {
            schema_version: 1,
            documentation: DocumentationApplicability::Unavailable,
            documents: vec![],
            evidence: vec![],
            verification_commands: vec![],
            ordinary_cleanup: None,
            superseded_review_closeout: None,
            hosted_merge_handoff: None,
            public_help_preparation: None,
            pre_push_checks: Vec::new(),
            gate_preparation_advisory: None,
            prepared_start_route: None,
            knowledge_recommendation: None,
        }
    }
}

pub(super) fn read_execution_checklist(root: &Path, contract: &Path) -> ExecutionChecklist {
    read_contract(contract)
        .map(|contract| {
            let mut checklist = execution_checklist(root, &contract);
            checklist.knowledge_recommendation = Some(KnowledgeRecommendation::for_work_item(
                root,
                &contract.work_item_id,
            ));
            checklist
        })
        .unwrap_or_else(|_| ExecutionChecklist::unavailable())
}

pub(super) fn observed_execution_checklist(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> ExecutionChecklist {
    let mut checklist = execution_checklist(root, contract);
    if checklist
        .evidence
        .iter()
        .any(|entry| entry.status.is_some())
    {
        let state = verification_evidence_state(root, contract, snapshot, false, current_runtime)
            .unwrap_or(EvidenceState::Unknown)
            .into();
        for entry in &mut checklist.evidence {
            if entry.status.is_some() {
                entry.status = Some(state);
            }
        }
    }
    checklist
}

pub(super) fn execution_checklist(root: &Path, contract: &Contract) -> ExecutionChecklist {
    let mut checklist = ExecutionChecklist::unavailable();
    checklist.hosted_merge_handoff = Some(HostedMergeHandoff::for_contract(contract));
    if contract.resource_context.is_none() {
        checklist.ordinary_cleanup = Some(OrdinaryCleanupPreparation {
            work_item_id: contract.work_item_id.clone(),
            entrypoints: ["work-item status".into(), "work_item_status".into()],
            result_field: "ordinaryCleanupContinuation".into(),
            scope: "ordinary governance delivery only; not source-only publication or remote cleanup".into(),
            next_step: "After the original archive and close decision reach the primary development base, read the original Work Item status there and dispatch its ready cleanup action using the same current caller. Do not start a successor or repeat a held action. If it is held, preserve the receipt and continue independent work.".into(),
        });
    }
    project_gate_preparation(root, &mut checklist, contract);
    checklist.superseded_review_closeout =
        contract
            .predecessor_work_item_id
            .as_deref()
            .map(|predecessor| {
                let mut item = ChecklistReviewCloseout {
                    predecessor_work_item_id: predecessor.into(),
                    reason: ReviewPlanReason::ReplacementObservationUnavailable,
                    old_review_url: None,
                    replacement_review_url: None,
                };
                if let Ok(plan) = superseded_review_plan(root, predecessor) {
                    match plan.successor_work_item_id() {
                        Some(successor) if successor != contract.work_item_id => {
                            item.reason = ReviewPlanReason::ReplacementRecordInvalid;
                        }
                        _ => {
                            item.reason = plan.reason();
                            if let Some((old, new)) = plan.targets() {
                                item.old_review_url = Some(old.url().into());
                                item.replacement_review_url = Some(new.url().into());
                            }
                        }
                    }
                }
                item
            });
    checklist
        .verification_commands
        .clone_from(&contract.verification);
    checklist.evidence = contract
        .required_evidence_classes
        .iter()
        .map(|class| ChecklistEvidence {
            kind: EvidenceKind::RequiredEvidenceClass,
            stage: EvidenceStage::BeforeFinish,
            path_or_class: class.clone(),
            status: is_verification_evidence_class(class)
                .then_some(VerificationReceiptStatus::PendingGeneration),
        })
        .collect();
    let Ok((applicability, documents)) = documentation_items(root, contract) else {
        return checklist;
    };
    checklist.documentation = applicability;
    checklist.documents = documents;
    if applicability == DocumentationApplicability::Required {
        let id = &contract.work_item_id;
        let mut local = vec![
            (
                EvidenceKind::RuntimeRecord,
                EvidenceStage::BeforeReview,
                format!(".ai/work-items/active/{id}.contract.json"),
            ),
            (
                EvidenceKind::RuntimeRecord,
                EvidenceStage::BeforeFinish,
                format!(".ai/evidence/{id}.verification.json"),
            ),
            (
                EvidenceKind::RuntimeRecord,
                EvidenceStage::AfterArchive,
                format!(".ai/work-items/archive/{id}.contract.json"),
            ),
            (
                EvidenceKind::HumanDecision,
                EvidenceStage::BeforeClose,
                format!(".ai/decisions/{id}.close.json"),
            ),
        ];
        if contract.resource_context.is_some() {
            local.push((
                EvidenceKind::ProviderRecord,
                EvidenceStage::BeforeClose,
                format!(".ai/decisions/{id}.finalize.json"),
            ));
        }
        checklist
            .evidence
            .extend(local.into_iter().map(|(kind, stage, path_or_class)| {
                ChecklistEvidence {
                    kind,
                    stage,
                    path_or_class,
                    status: (kind == EvidenceKind::RuntimeRecord
                        && stage == EvidenceStage::BeforeFinish)
                        .then_some(VerificationReceiptStatus::PendingGeneration),
                }
            }));
    } else if contract
        .required_evidence_classes
        .iter()
        .any(|class| is_verification_evidence_class(class))
    {
        checklist.evidence.push(ChecklistEvidence {
            kind: EvidenceKind::RuntimeRecord,
            stage: EvidenceStage::BeforeFinish,
            path_or_class: format!(".ai/evidence/{}.verification.json", contract.work_item_id),
            status: Some(VerificationReceiptStatus::PendingGeneration),
        });
    }
    checklist
}

fn documentation_items(
    root: &Path,
    contract: &Contract,
) -> Result<(DocumentationApplicability, Vec<ChecklistDocument>), ObserverError> {
    validate_work_item_id(&contract.work_item_id)?;
    for dir in ["docs", "docs/work-items", "docs/reference"] {
        let path = root.join(dir);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path,
                    message: "checklist requires a regular document directory".into(),
                });
            }
            Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
                return Err(ObserverError::Read { path, source });
            }
            _ => {}
        }
    }
    let policy = documentation_projection_policy(root)?;
    if !documentation_projection_is_required(root, contract, &policy)? {
        return Ok((DocumentationApplicability::NotApplicable, vec![]));
    }
    let gate_findings = documentation_projection_findings_for_phase(root, contract, false)?;
    let parity = HistoricalParityPolicy::built_in().ok();
    let id = &contract.work_item_id;
    let required_frontmatter = DOCUMENTATION_FRONTMATTER_KEYS
        .into_iter()
        .map(|field| (field.to_owned(), None))
        .chain(
            projection_identity_fields(id)
                .map(|(field, value)| (field.to_owned(), Some(value.to_owned()))),
        )
        .collect::<BTreeMap<_, _>>();
    let mut documents = Vec::new();
    for suffix in PROJECTION_LOCALE_SUFFIXES {
        let page = projection_page_path(id, suffix);
        let body = bounded_text(root, &page);
        let page_extra = body.as_ref().map_or_else(Vec::new, |text| {
            work_item_frontmatter_findings(Path::new(&page), text)
        });
        documents.push(document(
            contract,
            page,
            DocumentKind::WorkItemPage,
            required_frontmatter.clone(),
            &gate_findings,
            page_extra,
            None,
        ));
        let path = projection_parity_path(suffix);
        let body = bounded_text(root, &path);
        let clean_policy = parity
            .as_ref()
            .zip(body.as_ref())
            .filter(|(policy, text)| policy.mentions_omission_heading(Path::new(&path), text));
        let template = clean_policy
            .and_then(|(policy, _)| policy.pending_work_item_row(Path::new(&path), id))
            .map(|(table_header, pending_row)| CleanParityTemplate {
                table_header,
                pending_row,
            });
        let mut extras = Vec::new();
        if let Some((policy, text)) = clean_policy
            && !policy.is_omission(Path::new(&path), text)
        {
            extras.push(format!("{path}: malformed historical omission declaration"));
        }
        documents.push(document(
            contract,
            path,
            DocumentKind::ParityRegistration,
            BTreeMap::new(),
            &gate_findings,
            extras,
            template,
        ));
    }
    Ok((DocumentationApplicability::Required, documents))
}

fn bounded_text(root: &Path, path: &str) -> Option<String> {
    let path = root.join(path);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    String::from_utf8(read_governance_bytes(&path).ok()?).ok()
}

fn document(
    contract: &Contract,
    path: String,
    kind: DocumentKind,
    required_frontmatter: BTreeMap<String, Option<String>>,
    gate_findings: &[String],
    mut findings: Vec<String>,
    clean_parity_template: Option<CleanParityTemplate>,
) -> ChecklistDocument {
    findings.extend(
        gate_findings
            .iter()
            .filter(|finding| finding.split(':').nth(1) == Some(path.as_str()))
            .cloned(),
    );
    findings.sort();
    findings.dedup();
    let status = if findings.is_empty() {
        DocumentStatus::NoPreparationIssueFound
    } else if declared_scope_allows_path(&contract.scope, &contract.out_of_scope, &path) {
        DocumentStatus::NeedsPreparation
    } else {
        DocumentStatus::OutsideDeclaredScope
    };
    let page_template = (kind == DocumentKind::WorkItemPage).then(|| {
        let mut lines = vec!["---".to_owned()];
        lines.extend(
            required_frontmatter
                .iter()
                .map(|(key, value)| format!("{key}: {}", value.as_deref().unwrap_or("<fill in>"))),
        );
        lines.push("---".to_owned());
        lines.push(String::new());
        lines.join("\n")
    });
    ChecklistDocument {
        path,
        kind,
        status,
        required_frontmatter,
        page_template,
        findings,
        clean_parity_template,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn contract(scope: &[&str]) -> Contract {
        serde_json::from_value(json!({
            "protocolVersion":1,
            "repositoryId":"fixture",
            "workItemId":"WI-990-checklist",
            "intent":"test the preflight checklist",
            "goal":"discover requirements before editing",
            "scope":scope,
            "outOfScope":[],
            "risk":"normal",
            "authority":"authorized",
            "acceptanceCriteria":[],
            "requiredEvidenceClasses":["verification"],
            "verification":["cargo fmt --all -- --check"],
            "baseRevision":"1111111111111111111111111111111111111111",
            "projectProfileDigest":format!("sha256:{}", "1".repeat(64)),
            "repositorySnapshotDigest":format!("sha256:{}", "2".repeat(64)),
        }))
        .unwrap()
    }

    #[test]
    fn post_merge_closeout_keeps_ordinary_delivery_and_provider_finalization_separate() {
        let mut work_item = contract(&["README.md"]);
        let ordinary = HostedMergeHandoff::for_contract(&work_item);
        assert_eq!(ordinary.route, HostedMergeCleanupRoute::Ordinary);
        assert!(ordinary.before_merge.contains("commit the archive"));
        assert!(
            ordinary
                .before_merge
                .contains("does not close the Work Item")
        );
        assert!(
            ordinary
                .after_merge
                .contains("reached the target before cleanup")
        );

        for provider in ["github", "gitlab"] {
            work_item.resource_context = Some(cockpit_protocol::ResourceFinalizationContext {
                branch: "topic".into(),
                worktree: "topic-worktree".into(),
                base_branch: "develop".into(),
                base_remote: "origin".into(),
                provider: provider.into(),
                pull_request: "review".into(),
            });
            let bound = HostedMergeHandoff::for_contract(&work_item);
            assert_eq!(bound.route, HostedMergeCleanupRoute::ResourceBound);
            assert!(
                bound
                    .before_merge
                    .contains("bind the existing finalization plan")
            );
            assert!(!bound.before_merge.contains("commit the archive"));
            assert!(bound.after_merge.contains("post-merge evidence"));
            assert!(bound.cleanup.contains("does not authorize cleanup"));
        }
    }

    #[test]
    fn pre_push_checks_are_planned_from_registered_impact_inputs() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let projection = contract(&["crates/cockpit-repository/src/execution_checklist.rs"]);
        assert!(
            execution_checklist(root, &projection)
                .pre_push_checks
                .is_empty()
        );
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(
            root.join("tests/ci/repository_gate_manifest.json"),
            include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
        )
        .unwrap();

        let planned = execution_checklist(root, &projection).pre_push_checks;
        assert_eq!(
            planned
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            [
                "projection_reviewed_module_sources_pre_push",
                "ordinary_verification_prepush_scope_pre_push",
                "formal_root_route_custody",
                "projection_lifecycle",
            ]
        );
        let lifecycle = planned
            .iter()
            .find(|check| check.id == "projection_lifecycle")
            .unwrap();
        assert_eq!(
            lifecycle.command,
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "cockpit-repository",
                "--test",
                "lifecycle_entry",
            ]
        );
        assert!(!lifecycle.reason.is_empty());
        let shared = contract(&["crates/cockpit-repository/src/lib.rs"]);
        let planned = execution_checklist(root, &shared).pre_push_checks;
        assert_eq!(
            planned
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            [
                "projection_reviewed_module_sources_pre_push",
                "cli_declared_native_linux_failure_pre_push",
                "cli_declared_success_pre_push",
                "declared_snapshot_root_pre_push",
                "test_finding_plan_identity_native_pre_push",
                "cli_declared_node_plan_pre_push",
                "shared_duplicate_json_projection_pre_push",
                "formal_root_route_custody",
                "projection_lifecycle",
                "resource_closeout",
            ]
        );
        let duplicate_json = planned
            .iter()
            .find(|check| check.id == "shared_duplicate_json_projection_pre_push")
            .unwrap();
        assert_eq!(
            duplicate_json.command,
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "cockpit-protocol",
                "--lib",
                "--",
                "--exact",
                "strict_json::tests::rejects_duplicates_at_every_depth_and_trailing_input_without_rewriting_bytes",
            ]
        );
        let unrelated = contract(&["docs/reference/commands.md"]);
        assert!(
            execution_checklist(root, &unrelated)
                .pre_push_checks
                .is_empty()
        );
    }

    #[test]
    fn pre_push_plan_uses_real_git_changes_and_detects_source_drift() {
        let fixture = crate::tests::initialized_git_fixture();
        let root = fixture.path();
        let relative = "crates/cockpit-repository/src/execution_checklist.rs";
        fs::create_dir_all(root.join(relative).parent().unwrap()).unwrap();
        fs::write(root.join(relative), b"baseline").unwrap();
        let attachment_path = root.join("crates/cockpit-cli/tests/work_item_scaffold.rs");
        fs::create_dir_all(attachment_path.parent().unwrap()).unwrap();
        fs::write(&attachment_path, b"baseline attachment").unwrap();
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(root.join("tests/ci/repository_gate_manifest.json"), b"{}").unwrap();
        fs::write(root.join(".gitignore"), b".ai/\n").unwrap();
        fs::write(root.join("README.md"), b"baseline readme").unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ]);
        let mut active = contract(&["crates/**", "README.md"]);
        active.base_revision = git(&["rev-parse", "HEAD"]);
        let contract_path = root.join(".ai/work-items/active/WI-990-checklist.contract.json");
        fs::create_dir_all(contract_path.parent().unwrap()).unwrap();
        fs::write(contract_path, serde_json::to_vec(&active).unwrap()).unwrap();

        fs::write(root.join("README.md"), b"unrelated change").unwrap();
        assert!(
            pre_push_regression_plan(root, "WI-990-checklist")
                .unwrap()
                .checks
                .is_empty()
        );
        fs::write(&attachment_path, b"updated attachment").unwrap();
        let attachment = pre_push_regression_plan(root, "WI-990-checklist").unwrap();
        assert_eq!(
            attachment
                .checks
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            [
                "projection_reviewed_module_sources_pre_push",
                "formal_root_route_custody",
                "linked_attachment_storage",
            ]
        );
        fs::write(&attachment_path, b"baseline attachment").unwrap();

        fs::write(root.join(relative), b"rule change").unwrap();
        let plan = pre_push_regression_plan(root, "WI-990-checklist").unwrap();
        assert_eq!(
            plan.checks
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            [
                "projection_reviewed_module_sources_pre_push",
                "ordinary_verification_prepush_scope_pre_push",
                "formal_root_route_custody",
                "projection_lifecycle",
            ]
        );
        assert_eq!(
            pre_push_regression_plan(root, "WI-990-checklist").unwrap(),
            plan
        );
        fs::write(root.join(relative), b"new rule change").unwrap();
        let drift = pre_push_regression_plan(root, "WI-990-checklist").unwrap();
        assert_eq!(drift.checks, plan.checks);
        assert_ne!(drift, plan);
    }

    #[test]
    fn submission_gate_requires_the_same_wi_to_update_a_removed_declared_critical_path() {
        let fixture = crate::tests::initialized_git_fixture();
        let root = fixture.path();
        let policy_path = ".ai/project/profile-policy.json";
        let old = "src/orders.rs";
        let new = "src/purchases.rs";
        fs::create_dir_all(root.join(".ai/project")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(".gitignore"), ".ai/work-items/\n").unwrap();
        let policy = |path: &str| {
            serde_json::to_vec(&serde_json::json!({
                "schemaVersion": 1,
                "repositoryId": crate::repository_id(root),
                "repositorySnapshotDigest": crate::snapshot_digest(
                    &GitRepository::discover(root).unwrap().snapshot().unwrap()
                ).unwrap(),
                "approvedBoundaries": {
                    "productionRoots": ["src"],
                    "featureRoots": [],
                    "testRoots": [],
                    "generatedPaths": [],
                    "criticalPaths": [path]
                },
                "criticalDomains": [],
                "reviewRequirements": [],
                "unknowns": []
            }))
            .unwrap()
        };
        fs::write(root.join(policy_path), policy(old)).unwrap();
        fs::write(root.join(old), "business rules").unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ]);
        let mut active = contract(&["src/**", policy_path]);
        active.base_revision = git(&["rev-parse", "HEAD"]);
        let contract_path = root.join(".ai/work-items/active/WI-990-checklist.contract.json");
        fs::create_dir_all(contract_path.parent().unwrap()).unwrap();
        fs::write(&contract_path, serde_json::to_vec(&active).unwrap()).unwrap();
        let verify_submission = || {
            let snapshot = pre_push_snapshot(root, &active).unwrap();
            crate::project_governance::require_linked_submission(
                root,
                &active,
                &snapshot,
                &crate::contract_digest(&contract_path).unwrap(),
            )
        };

        fs::write(root.join("src/unrelated.rs"), "unrelated change").unwrap();
        assert!(verify_submission().is_ok());

        fs::rename(root.join(old), root.join(new)).unwrap();
        git(&["add", "-A"]);
        let error = verify_submission()
            .expect_err("a proven invalidated critical path must be reported before submission");
        let message = error.to_string();
        assert!(message.contains(policy_path), "{message}");
        assert!(message.contains(old), "{message}");

        fs::write(root.join(policy_path), policy(new)).unwrap();
        git(&["add", policy_path]);
        assert!(verify_submission().is_ok());

        git(&["rm", "-f", "--", policy_path]);
        let removed = verify_submission()
            .expect_err("removing the same declaration cannot satisfy linked maintenance");
        assert!(removed.to_string().contains(policy_path), "{removed}");
    }

    #[test]
    fn missing_committed_core_manifest_is_advisory_and_never_skips_affected_pre_push_checks() {
        let mut cases = [
            (crate::tests::initialized_git_fixture(), false),
            (crate::tests::initialized_git_fixture(), true),
        ];
        for (fixture, core) in &mut cases {
            let root = fixture.path();
            let manifest = "tests/ci/repository_gate_manifest.json";
            let git = |args: &[&str]| {
                let output = std::process::Command::new("git")
                    .args(args)
                    .current_dir(root)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
                String::from_utf8(output.stdout).unwrap().trim().to_owned()
            };
            if *core {
                for marker in cockpit_core::core_source_file_budget::IDENTITY_PATHS {
                    let path = root.join(marker);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, b"committed Core marker").unwrap();
                }
            }
            fs::write(root.join(".gitignore"), b".ai/\n").unwrap();
            fs::create_dir_all(root.join("tests/ci")).unwrap();
            fs::write(
                root.join(manifest),
                include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
            )
            .unwrap();
            git(&["add", "."]);
            git(&[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "baseline",
            ]);
            fs::remove_file(root.join(manifest)).unwrap();
            let mut public = contract(&["crates/cockpit-cli/src/main.rs"]);
            public.base_revision = git(&["rev-parse", "HEAD"]);
            let help = serde_json::to_value(execution_checklist(root, &public)).unwrap();
            assert_eq!(
                help["gatePreparationAdvisory"]["reason"].as_str(),
                core.then_some("manifest_unavailable")
            );
            let active = root.join(".ai/work-items/active/WI-990-checklist.contract.json");
            fs::create_dir_all(active.parent().unwrap()).unwrap();
            let mut independent = contract(&["src/unrelated.rs"]);
            independent.base_revision = git(&["rev-parse", "HEAD"]);
            fs::write(&active, serde_json::to_vec(&independent).unwrap()).unwrap();
            let deletion = pre_push_snapshot(root, &independent).unwrap();
            assert_eq!(deletion.changed_paths, [manifest]);
            let result = pre_push_regression_plan(root, &independent.work_item_id);
            if *core {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("the registered pre-push regression manifest is absent")
                );
            } else {
                assert!(result.unwrap().checks.is_empty());
            }

            git(&["add", "--", manifest]);
            git(&[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "committed baseline without manifest",
            ]);
            independent.base_revision = git(&["rev-parse", "HEAD"]);
            assert!(
                pre_push_snapshot(root, &independent)
                    .unwrap()
                    .changed_paths
                    .is_empty()
            );
            for (scope, affected) in [
                ("crates/cockpit-repository/src/execution_checklist.rs", true),
                ("src/unrelated.rs", false),
            ] {
                let mut item = contract(&[scope]);
                item.base_revision = git(&["rev-parse", "HEAD"]);
                fs::write(&active, serde_json::to_vec(&item).unwrap()).unwrap();
                let plan = pre_push_regression_plan(root, &item.work_item_id);
                if *core && affected {
                    let error = plan.unwrap_err().to_string();
                    assert!(
                        error.contains("registered pre-push regression manifest is absent"),
                        "{error}"
                    );
                    assert!(
                        error.contains("original Work Item WI-990-checklist"),
                        "{error}"
                    );
                } else {
                    assert!(plan.unwrap().checks.is_empty());
                }
            }
        }
    }

    #[test]
    fn invalid_manifest_is_visible_to_relevant_work_without_inventing_a_plan() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        let path = root.join("tests/ci/repository_gate_manifest.json");
        let original = include_bytes!("../../../tests/ci/repository_gate_manifest.json");
        let mut candidate: serde_json::Value = serde_json::from_slice(original).unwrap();
        candidate["gates"].as_array_mut().unwrap().swap(0, 1);
        fs::write(&path, serde_json::to_vec(&candidate).unwrap()).unwrap();
        let checklist =
            |scope| serde_json::to_value(execution_checklist(root, &contract(&[scope]))).unwrap();
        for scope in [
            "crates/cockpit-cli/src/main.rs",
            "crates/cockpit-repository/src/execution_checklist.rs",
        ] {
            let item = checklist(scope);
            assert_eq!(
                item["gatePreparationAdvisory"]["reason"],
                "invalid_manifest"
            );
            assert_eq!(
                item["gatePreparationAdvisory"]["workItemId"],
                "WI-990-checklist"
            );
            assert!(item["publicHelpPreparation"].is_null());
            assert!(item["prePushChecks"].is_null());
        }
        let unrelated = checklist("src/unrelated.rs");
        assert!(unrelated["gatePreparationAdvisory"].is_null());

        fs::write(&path, original).unwrap();
        let restored = checklist("crates/cockpit-cli/src/main.rs");
        assert!(restored["gatePreparationAdvisory"].is_null());
        assert_eq!(
            restored["publicHelpPreparation"]["gateId"],
            "ci_public_help"
        );
        let mut candidate: serde_json::Value = serde_json::from_slice(original).unwrap();
        let gate = candidate["gates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|gate| gate["id"] == "ci_public_help")
            .unwrap();
        gate["command"] =
            serde_json::json!(["cargo", "test", "--manifest-path", "unreviewed.toml"]);
        fs::write(&path, serde_json::to_vec(&candidate).unwrap()).unwrap();
        let drift = checklist("crates/cockpit-cli/src/main.rs");
        assert_eq!(
            drift["gatePreparationAdvisory"]["reason"],
            "runtime_registry_mismatch"
        );
        assert!(drift["publicHelpPreparation"].is_null());
    }

    #[test]
    fn public_help_preparation_appears_from_scope_before_any_command_changes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let cli = contract(&["crates/cockpit-cli/src/main.rs"]);
        assert!(
            execution_checklist(root, &cli)
                .public_help_preparation
                .is_none()
        );
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(
            root.join("tests/ci/repository_gate_manifest.json"),
            include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
        )
        .unwrap();
        let item = execution_checklist(root, &cli)
            .public_help_preparation
            .unwrap();
        assert_eq!(item.gate_id, "ci_public_help");
        assert_eq!(
            item.command_references,
            [
                "docs/reference/commands.md",
                "docs/reference/commands.ja.md",
                "docs/reference/commands.zh-CN.md"
            ]
        );
        assert_eq!(item.command.first().map(String::as_str), Some("cargo"));
        assert_eq!(item.command.last().map(String::as_str), Some("public_help"));
        let unrelated = contract(&["crates/cockpit-core/src/**"]);
        assert!(
            execution_checklist(root, &unrelated)
                .public_help_preparation
                .is_none()
        );
        let inherited = contract(&["crates/cockpit-cli/**"]);
        assert!(
            execution_checklist(root, &inherited)
                .public_help_preparation
                .is_some()
        );
    }

    #[test]
    fn requirements_recompute_without_adding_unrelated_documentation() {
        let dir = tempfile::tempdir().unwrap();
        let original = contract(&["src/**"]);
        let checklist = execution_checklist(dir.path(), &original);
        assert_eq!(
            checklist.documentation,
            DocumentationApplicability::NotApplicable
        );
        assert!(checklist.documents.is_empty());
        assert_eq!(
            checklist.evidence,
            [
                ChecklistEvidence {
                    kind: EvidenceKind::RequiredEvidenceClass,
                    stage: EvidenceStage::BeforeFinish,
                    path_or_class: "verification".to_owned(),
                    status: Some(VerificationReceiptStatus::PendingGeneration),
                },
                ChecklistEvidence {
                    kind: EvidenceKind::RuntimeRecord,
                    stage: EvidenceStage::BeforeFinish,
                    path_or_class: ".ai/evidence/WI-990-checklist.verification.json".to_owned(),
                    status: Some(VerificationReceiptStatus::PendingGeneration),
                },
            ],
        );

        let mut amended = original;
        amended
            .scope
            .push("docs/reference/reference-parity.md".to_owned());
        let checklist = execution_checklist(dir.path(), &amended);
        assert_eq!(
            checklist.documentation,
            DocumentationApplicability::Required
        );
        assert_eq!(checklist.documents.len(), 6);
        assert!(
            checklist
                .documents
                .iter()
                .any(|document| document.status == DocumentStatus::OutsideDeclaredScope)
        );
    }

    #[test]
    fn draft_regression_projects_the_gate_metadata_and_pending_clean_parity_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let contract = contract(&["docs/work-items/**", "docs/reference/**"]);
        let page = root.join("docs/work-items/WI-990-checklist.md");
        let parity = root.join("docs/reference/reference-parity.md");
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::create_dir_all(parity.parent().unwrap()).unwrap();
        let fixture_policy: serde_json::Value = serde_json::from_str(include_str!(
            "../../cockpit-verification/src/historical_parity_policy.json"
        ))
        .unwrap();
        let baseline = fixture_policy["locales"]["en"]["omission"]
            .as_str()
            .unwrap();
        fs::write(&page, "---\nworkItemId: WI-990-checklist\nlastVerifiedBy: WI-990-checklist\nstatus: in_progress\n---\n").unwrap();
        fs::write(
            &parity,
            format!("{baseline}\n\n| WI-990-checklist | In progress | temporary notes |\n"),
        )
        .unwrap();

        let checklist = execution_checklist(root, &contract);
        let page_result = &checklist.documents[0];
        assert_eq!(page_result.status, DocumentStatus::NeedsPreparation);
        for key in ["author", "title", "description", "audience", "authority"] {
            assert!(page_result.required_frontmatter.contains_key(key));
            assert!(
                page_result
                    .findings
                    .iter()
                    .any(|finding| finding.ends_with(&format!("missing {key}:")))
            );
        }
        let parity_result = &checklist.documents[1];
        assert_eq!(parity_result.status, DocumentStatus::NeedsPreparation);
        assert!(
            parity_result
                .findings
                .iter()
                .any(|finding| finding.contains("malformed historical omission"))
        );
        let template = parity_result.clean_parity_template.as_ref().unwrap();
        let ready = format!(
            "{baseline}\n\n{}{}\n",
            template.table_header, template.pending_row
        );
        let policy = HistoricalParityPolicy::built_in().unwrap();
        assert!(policy.is_omission(&parity, &ready));
        assert!(!policy.is_omission(
            &parity,
            &ready.replace(".verification.json", ".unverified.json")
        ));
        let windows_checkout = ready.replace('\n', "\r\n");
        assert!(policy.is_omission(&parity, &windows_checkout));
        assert!(!policy.is_omission(
            &parity,
            &windows_checkout.replace(".verification.json", ".unverified.json")
        ));
        fs::write(&parity, windows_checkout).unwrap();
        let checklist = execution_checklist(root, &contract);
        assert_eq!(
            checklist.documents[1].status,
            DocumentStatus::NoPreparationIssueFound
        );
        assert!(
            !root
                .join(".ai/evidence/WI-990-checklist.verification.json")
                .exists()
        );
    }
}

#[cfg(test)]
mod knowledge_scope_recommendation_tests {
    use super::*;
    use cockpit_core::Digest;
    use serde_json::json;

    #[test]
    fn knowledge_scope_advice_ignores_reorder_redundancy_and_replay_without_losing_pending_change()
    {
        let a = json!({"scope":["src/**", "Makefile"], "outOfScope":[]});
        let reordered = json!({"title":"cosmetic","scope":["Makefile","src/**","src/api.py","Makefile"], "outOfScope":["docs/**"]});
        let b = json!({"scope":["src/**", "Makefile"], "outOfScope":["src/api.py"]});
        let a_digest = Digest::sha256_bytes(b"a");
        let reordered_digest = Digest::sha256_bytes(b"reordered");
        let b_digest = Digest::sha256_bytes(b"b");
        let cosmetic_digest = Digest::sha256_bytes(b"pending-cosmetic");
        let back_digest = Digest::sha256_bytes(b"return-to-a");
        let mut summary = json!({});
        assert!(record_admitted_knowledge_scope_baseline(&mut summary, &a));
        let root = Path::new("/synthetic");
        let wi = "WI-FIXTURE";
        stage_knowledge_scope_recommendation(
            &mut summary,
            &a,
            &reordered,
            &a_digest,
            &reordered_digest,
            1,
        );
        assert!(
            admit_knowledge_scope_recommendation(root, wi, &mut summary, &reordered_digest)
                .is_none()
        );
        stage_knowledge_scope_recommendation(
            &mut summary,
            &reordered,
            &b,
            &reordered_digest,
            &b_digest,
            2,
        );
        stage_knowledge_scope_recommendation(&mut summary, &b, &b, &b_digest, &cosmetic_digest, 3);
        assert!(admit_knowledge_scope_recommendation(root, wi, &mut summary, &b_digest).is_none());
        let first =
            admit_knowledge_scope_recommendation(root, wi, &mut summary, &cosmetic_digest).unwrap();
        assert!(
            admit_knowledge_scope_recommendation(root, wi, &mut summary, &cosmetic_digest)
                .is_none()
        );
        stage_knowledge_scope_recommendation(
            &mut summary,
            &b,
            &a,
            &cosmetic_digest,
            &back_digest,
            4,
        );
        let second =
            admit_knowledge_scope_recommendation(root, wi, &mut summary, &back_digest).unwrap();
        assert_ne!(first["scopeTransitionId"], second["scopeTransitionId"]);
    }
}
