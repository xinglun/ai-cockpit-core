use super::{Digest, ObserverError, PinnedRoot, acquire_lifecycle_lock, error, native_json};
use crate::governance_controls::OwnerReviewDestinations;
use crate::legacy_closeout_source::{directory_identity, read_regular_cap_bounded};
use cockpit_git::GitRepository;
use cockpit_protocol::{
    ApprovalMode, PreflightDecisionEvidence, RuntimeContext, TaskAuthorizationPolicy,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_MEMBERS: usize = 32;
const DOMAIN: &str = "ai-cockpit/local-owner-review/v1";

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitialOwnerBatchMemberRequest {
    pub checkout: PathBuf,
    pub work_item_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitialOwnerBatchPlanRequest {
    pub schema_version: u32,
    pub members: Vec<InitialOwnerBatchMemberRequest>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Checkout {
    path: PathBuf,
    root_id: [u64; 2],
    admin_id: [u64; 2],
    common_id: [u64; 2],
    branch: Option<String>,
}

fn require_linked_registration(topology: &cockpit_git::GitTopology) -> Result<(), ObserverError> {
    use std::path::Component;
    let root = &topology.worktree_path;
    let reject = || {
        error(
            root,
            "initial_owner_batch_live_worktree_registration_mismatch",
        )
    };
    let linked_admin = topology
        .git_dir
        .strip_prefix(&topology.common_dir)
        .map_err(|_| reject())?;
    if !matches!(linked_admin.components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(bucket), Component::Normal(_)] if *bucket == "worktrees")
    {
        return Err(reject());
    }
    let expected_branch = topology
        .branch
        .as_ref()
        .map(|branch| format!("refs/heads/{branch}"));
    if topology.head.is_none() || expected_branch.is_none() {
        return Err(reject());
    }
    let listed = crate::resource_lifecycle::git_worktree_records(root)?
        .into_iter()
        .filter(|record| {
            record
                .path
                .as_ref()
                .and_then(|path| std::fs::canonicalize(path).ok())
                .as_ref()
                == Some(root)
        })
        .collect::<Vec<_>>();
    if listed.len() != 1
        || listed[0].head != topology.head
        || listed[0].branch_ref != expected_branch
    {
        return Err(reject());
    }
    let root_pin = PinnedRoot::open(root)?;
    let admin = PinnedRoot::open(&topology.git_dir)?;
    let front = read_regular_cap_bounded(&root_pin.directory()?, ".git", &root.join(".git"), 8192)?;
    let back = read_regular_cap_bounded(
        &admin.directory()?,
        "gitdir",
        &topology.git_dir.join("gitdir"),
        8192,
    )?;
    let common = read_regular_cap_bounded(
        &admin.directory()?,
        "commondir",
        &topology.git_dir.join("commondir"),
        8192,
    )?;
    let text = |bytes: &[u8]| -> Option<String> {
        let value = std::str::from_utf8(bytes)
            .ok()?
            .trim_end_matches(['\n', '\r']);
        (!value.is_empty() && !value.contains(['\n', '\r', '\0'])).then(|| value.to_owned())
    };
    let resolve = |base: &Path, value: &str| {
        let value = Path::new(value);
        std::fs::canonicalize(if value.is_absolute() {
            value.to_owned()
        } else {
            base.join(value)
        })
        .ok()
    };
    let front = text(&front).and_then(|value| Some(value.strip_prefix("gitdir: ")?.to_owned()));
    if front
        .as_deref()
        .and_then(|value| resolve(root, value))
        .as_ref()
        != Some(&topology.git_dir)
        || text(&back)
            .as_deref()
            .and_then(|value| resolve(&topology.git_dir, value))
            != Some(root.join(".git"))
        || text(&common)
            .as_deref()
            .and_then(|value| resolve(&topology.git_dir, value))
            .as_ref()
            != Some(&topology.common_dir)
    {
        return Err(reject());
    }
    admin.require_current()?;
    root_pin.require_current()
}

impl Checkout {
    fn observe(path: &Path) -> Result<Self, ObserverError> {
        let physical =
            std::fs::canonicalize(path).map_err(|source| error(path, source.to_string()))?;
        let git =
            GitRepository::discover(&physical).map_err(|source| error(path, source.to_string()))?;
        let topology = git
            .topology()
            .map_err(|source| error(path, source.to_string()))?;
        if topology.worktree_path != physical {
            return Err(error(path, "initial_owner_batch_checkout_not_root"));
        }
        if topology.kind == cockpit_git::GitTopologyKind::LinkedWorktree {
            require_linked_registration(&topology)?;
        }
        let identity = |path: &Path| {
            let pinned = PinnedRoot::open(path)?;
            let id = directory_identity(path, &pinned.directory()?)?;
            pinned.require_current()?;
            Ok(id)
        };
        Ok(Self {
            root_id: identity(&physical)?,
            admin_id: identity(&topology.git_dir)?,
            common_id: identity(&topology.common_dir)?,
            path: physical,
            branch: topology.branch,
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Member {
    checkout: Checkout,
    work_item_id: String,
    repository_id: String,
    contract_digest: Digest,
    preflight_decision_digest: Digest,
    repository_snapshot_digest: Digest,
    effective_policy_digest: Digest,
    goal: String,
    scope: Vec<String>,
    out_of_scope: Vec<String>,
    policy: TaskAuthorizationPolicy,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitialOwnerBatchPlan {
    schema_version: u32,
    anchor: Checkout,
    runtime_digest: Digest,
    members: Vec<Member>,
    plan_digest: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OwnerReview {
    plan_digest: Digest,
    decision: cockpit_protocol::TaskAuthorizationBatchDecision,
    recorded_by: String,
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitialOwnerBatchReviewRequest {
    schema_version: u32,
    plan: InitialOwnerBatchPlan,
    review: OwnerReview,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitialOwnerBatchReviewReceipt {
    schema_version: u32,
    assurance: cockpit_protocol::AssuranceLevel,
    plan_digest: Digest,
    decision_digest: Digest,
    review: OwnerReview,
    recorded_at: String,
    members: Vec<PreflightDecisionEvidence>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitialOwnerBatchReviewResult {
    #[serde(flatten)]
    receipt: InitialOwnerBatchReviewReceipt,
    application: Vec<MemberReviewProjection>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MemberReviewProjection {
    work_item_id: String,
    state: MemberReviewState,
    diagnostic: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum MemberReviewState {
    Recorded,
    AlreadyRecorded,
    Pending,
}

fn digest(root: &Path, value: &impl Serialize) -> Result<Digest, ObserverError> {
    let value = serde_json::to_value(value).map_err(|source| error(root, source.to_string()))?;
    cockpit_protocol::digest_json(&value).map_err(|source| error(root, source.to_string()))
}

fn digest_field(root: &Path, value: &serde_json::Value) -> Result<Digest, ObserverError> {
    serde_json::from_value(value.clone()).map_err(|source| error(root, source.to_string()))
}

impl Member {
    fn evidence(&self, review: &OwnerReview, recorded_at: &str) -> PreflightDecisionEvidence {
        PreflightDecisionEvidence {
            schema_version: 1,
            decision_id: "contract-preflight-review".into(),
            decision: "confirm_review".into(),
            work_item_id: self.work_item_id.clone(),
            repository_id: self.repository_id.clone(),
            contract_digest: self.contract_digest.clone(),
            preflight_decision_digest: self.preflight_decision_digest.clone(),
            repository_snapshot_digest: self.repository_snapshot_digest.clone(),
            recorded_at: recorded_at.into(),
            recorded_by: review.recorded_by.clone(),
            reason: format!("{}; local owner plan {}", review.reason, review.plan_digest),
        }
    }

    fn observe(
        anchor: &Checkout,
        request: &InitialOwnerBatchMemberRequest,
        runtime: &RuntimeContext,
    ) -> Result<(Self, serde_json::Value), ObserverError> {
        crate::validate_work_item_id(&request.work_item_id)?;
        let checkout = Checkout::observe(&request.checkout)?;
        let root = checkout.path.clone();
        let compatibility = crate::compatibility_report(&root, runtime)?;
        if compatibility.state != "COMPATIBLE" {
            return Err(error(
                &root,
                format!(
                    "initial_owner_batch_member_runtime_incompatible: {}",
                    compatibility.state
                ),
            ));
        }
        if checkout.common_id != anchor.common_id || crate::stored_repository_id(&root).is_none() {
            return Err(error(&root, "initial_owner_batch_foreign_checkout"));
        }
        let id = &request.work_item_id;
        let relative = PathBuf::from(format!(".ai/work-items/active/{id}.contract.json"));
        let value = native_json(&root, &relative)?;
        let contract: cockpit_protocol::Contract = serde_json::from_value(value.clone())
            .map_err(|source| error(&root, source.to_string()))?;
        if contract.repository_id != crate::repository_id(&root).to_string()
            || contract.repository_id != crate::repository_id(&anchor.path).to_string()
            || contract.work_item_id != *id
            || contract.authority != "authorized"
        {
            return Err(error(
                &root,
                "initial_owner_batch_member_identity_or_authority_mismatch",
            ));
        }
        let policy = contract
            .task_authorization_policy()
            .map_err(|source| error(&root, source))?
            .ok_or_else(|| error(&root, "initial_owner_batch_member_policy_missing"))?;
        let effective = crate::effective_policy_for_contract(&root, &contract)?;
        if effective.as_ref().is_some_and(|effective| {
            effective.rules.iter().any(|rule| {
                (rule.operation == crate::verification_operation_for_contract(&contract)
                    || policy.allowed_actions.contains(&rule.operation))
                    && matches!(
                        rule.approval_mode,
                        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval
                    )
            })
        }) {
            return Err(error(
                &root,
                "initial_owner_batch_requires_separate_authenticated_approval",
            ));
        }
        let expiry = policy
            .expires_at
            .as_deref()
            .ok_or_else(|| error(&root, "initial_owner_batch_member_expiry_required"))?;
        if chrono::DateTime::parse_from_rfc3339(expiry)
            .map_err(|source| error(&root, source.to_string()))?
            <= chrono::Utc::now()
        {
            return Err(error(&root, "initial_owner_batch_member_expired"));
        }
        let summary = native_json(
            &root,
            &PathBuf::from(format!(".ai/work-items/active/{id}.summary.json")),
        )?;
        let member = Self {
            checkout,
            work_item_id: id.clone(),
            repository_id: contract.repository_id,
            contract_digest: digest(&root, &value)?,
            preflight_decision_digest: digest_field(&root, &summary["preflightDecisionDigest"])?,
            repository_snapshot_digest: digest_field(
                &root,
                &summary["preflightRepositorySnapshotDigest"],
            )?,
            effective_policy_digest: digest(&root, &effective)?,
            goal: contract.goal,
            scope: contract.scope,
            out_of_scope: contract.out_of_scope,
            policy,
        };
        if !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
            || digest_field(&root, &summary["preflightContractDigest"])? != member.contract_digest
        {
            return Err(error(
                &root,
                "initial_owner_batch_member_preflight_not_current",
            ));
        }
        Ok((member, summary))
    }

    fn verify_current_preflight(
        &self,
        summary: &serde_json::Value,
        evidence: &PreflightDecisionEvidence,
        runtime: &RuntimeContext,
    ) -> Result<(), ObserverError> {
        let root = &self.checkout.path;
        let contract = root.join(format!(
            ".ai/work-items/active/{}.contract.json",
            self.work_item_id
        ));
        if !crate::lifecycle::current_preflight_supports_knowledge_advice(
            root,
            &contract,
            summary,
            evidence,
            Some(runtime),
        ) {
            return Err(error(root, "initial_owner_batch_preflight_drift"));
        }
        crate::action_admission::require_base_action_admission(
            root,
            &self.work_item_id,
            "record_governance_controls",
            runtime,
        )?;
        Ok(())
    }
}

fn ordered_requests(
    root: &Path,
    requests: &[InitialOwnerBatchMemberRequest],
) -> Result<Vec<InitialOwnerBatchMemberRequest>, ObserverError> {
    if requests.is_empty() || requests.len() > MAX_MEMBERS {
        return Err(error(root, "initial_owner_batch_member_count_invalid"));
    }
    let mut ids = BTreeSet::new();
    let mut ordered = Vec::with_capacity(requests.len());
    for request in requests {
        if !ids.insert(request.work_item_id.as_str()) {
            return Err(error(root, "initial_owner_batch_duplicate_member"));
        }
        let checkout = std::fs::canonicalize(&request.checkout)
            .map_err(|source| error(&request.checkout, source.to_string()))?;
        ordered.push(InitialOwnerBatchMemberRequest {
            checkout,
            work_item_id: request.work_item_id.clone(),
        });
    }
    ordered.sort();
    Ok(ordered)
}

pub fn plan_initial_owner_batch(
    root: &Path,
    request: &InitialOwnerBatchPlanRequest,
    runtime: &RuntimeContext,
) -> Result<InitialOwnerBatchPlan, ObserverError> {
    if request.schema_version != 1 {
        return Err(error(root, "initial_owner_batch_schema_unsupported"));
    }
    let anchor = Checkout::observe(root)?;
    let mut members = Vec::new();
    for request in ordered_requests(root, &request.members)? {
        let (member, summary) = Member::observe(&anchor, &request, runtime)?;
        if !summary["decisionEvidence"].is_null() {
            return Err(error(
                &request.checkout,
                "initial_owner_batch_member_already_reviewed",
            ));
        }
        members.push(member);
    }
    let plan_digest = digest(root, &(DOMAIN, &anchor, &runtime.runtime_digest, &members))?;
    Ok(InitialOwnerBatchPlan {
        schema_version: 1,
        anchor,
        runtime_digest: runtime.runtime_digest.clone(),
        members,
        plan_digest,
    })
}

pub fn record_initial_owner_batch(
    root: &Path,
    request: &InitialOwnerBatchReviewRequest,
    runtime: &RuntimeContext,
) -> Result<InitialOwnerBatchReviewResult, ObserverError> {
    let plan = &request.plan;
    let review = &request.review;
    if request.schema_version != 1
        || plan.schema_version != 1
        || review.decision != cockpit_protocol::TaskAuthorizationBatchDecision::ConfirmReview
        || review.recorded_by.trim().is_empty()
        || review.recorded_by.len() > 256
        || review.reason.trim().is_empty()
        || review.reason.len() > 2048
        || review.plan_digest != plan.plan_digest
        || plan.runtime_digest != runtime.runtime_digest
        || plan.anchor != Checkout::observe(root)?
        || digest(
            root,
            &(DOMAIN, &plan.anchor, &plan.runtime_digest, &plan.members),
        )? != plan.plan_digest
    {
        return Err(error(root, "initial_owner_batch_review_binding_invalid"));
    }
    let root = &plan.anchor.path;
    let inputs = plan
        .members
        .iter()
        .map(|member| InitialOwnerBatchMemberRequest {
            checkout: member.checkout.path.clone(),
            work_item_id: member.work_item_id.clone(),
        })
        .collect::<Vec<_>>();
    if ordered_requests(root, &inputs)? != inputs {
        return Err(error(root, "initial_owner_batch_members_not_canonical"));
    }
    let name = format!(
        "initial-{}.json",
        plan.plan_digest.as_str().trim_start_matches("sha256:")
    );
    let mut stored = read_stored_review(root, &name)?;
    let mut guards = Vec::new();
    if stored.is_none() {
        for (input, expected) in inputs.iter().zip(&plan.members) {
            if Checkout::observe(&input.checkout)? != expected.checkout {
                return Err(error(
                    &input.checkout,
                    "initial_owner_batch_checkout_replaced",
                ));
            }
            guards.push(acquire_lifecycle_lock(
                &input.checkout,
                &input.work_item_id,
            )?);
        }
        stored = read_stored_review(root, &name)?;
    }
    let decision_digest = digest(root, &(DOMAIN, &review))?;
    let recorded_at = stored
        .as_ref()
        .map(|value| value.recorded_at.clone())
        .unwrap_or_else(crate::now);
    if chrono::DateTime::parse_from_rfc3339(&recorded_at).map_or(true, |at| at > chrono::Utc::now())
    {
        return Err(error(root, "initial_owner_batch_invalid_decision_time"));
    }
    let receipt = InitialOwnerBatchReviewReceipt {
        schema_version: 1,
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
        plan_digest: plan.plan_digest.clone(),
        decision_digest,
        review: review.clone(),
        members: plan
            .members
            .iter()
            .map(|member| member.evidence(review, &recorded_at))
            .collect(),
        recorded_at,
    };
    if stored.as_ref().is_some_and(|stored| stored != &receipt) {
        return Err(error(root, "initial_owner_batch_conflicting_decision"));
    }

    if stored.is_none() {
        for (((input, expected), evidence), guard) in inputs
            .iter()
            .zip(&plan.members)
            .zip(&receipt.members)
            .zip(&guards)
        {
            guard.require_subject(&input.checkout, &input.work_item_id)?;
            let destinations = OwnerReviewDestinations::open(&input.checkout)?;
            let _ = ready_member(
                plan,
                input,
                expected,
                evidence,
                runtime,
                false,
                &destinations,
            )?;
        }
        let (pinned, directory, path) = super::open_task_authorization_batch_directory(root, true)?;
        let path = path.join(&name);
        let bytes = serde_json::to_vec_pretty(&receipt)
            .map_err(|source| error(&path, source.to_string()))?;
        if bytes.len() as u64 > super::TASK_AUTHORIZATION_BATCH_MAX_BYTES {
            return Err(error(&path, "initial_owner_batch_decision_too_large"));
        }
        if read_stored_review(root, &name)?.is_none() {
            pinned.require_current()?;
            crate::evidence_store::write_cap_immutable(&directory, &name, &path, &bytes)?;
        }
        if read_stored_review(root, &name)? != Some(receipt.clone()) {
            return Err(error(
                &path,
                "initial_owner_batch_decision_readback_mismatch",
            ));
        }
    }
    let custody = AggregateCustody::open(&plan.anchor, &name, &receipt)?;
    drop(guards);
    let mut applied = Vec::new();
    for ((input, expected), evidence) in inputs.iter().zip(&plan.members).zip(&receipt.members) {
        let result = || -> Result<MemberReviewState, ObserverError> {
            if Checkout::observe(&input.checkout)? != expected.checkout {
                return Err(error(
                    &input.checkout,
                    "initial_owner_batch_checkout_replaced",
                ));
            }
            let guard = acquire_lifecycle_lock(&input.checkout, &input.work_item_id)?;
            guard.require_subject(&input.checkout, &input.work_item_id)?;
            let destinations = OwnerReviewDestinations::open(&input.checkout)?;
            let Some(value) = ready_member(
                plan,
                input,
                expected,
                evidence,
                runtime,
                true,
                &destinations,
            )?
            else {
                return Ok(MemberReviewState::AlreadyRecorded);
            };
            guard.require_subject(&input.checkout, &input.work_item_id)?;
            custody.reassert_durable(crate::evidence_store::sync_cap_directory)?;
            crate::governance_controls::record_pinned_initial_owner_review(
                &input.checkout,
                &input.work_item_id,
                &value,
                runtime,
                &destinations,
                &guard,
                &|| custody.require_current(),
            )?;
            guard.require_subject(&input.checkout, &input.work_item_id)?;
            if ready_member(
                plan,
                input,
                expected,
                evidence,
                runtime,
                true,
                &destinations,
            )?
            .is_some()
            {
                return Err(error(
                    &input.checkout,
                    "initial_owner_batch_member_receipt_readback_missing",
                ));
            }
            Ok(MemberReviewState::Recorded)
        };
        let (state, diagnostic) = match result() {
            Ok(state) => (state, None),
            Err(source) => (MemberReviewState::Pending, Some(source.to_string())),
        };
        applied.push(MemberReviewProjection {
            work_item_id: input.work_item_id.clone(),
            state,
            diagnostic,
        });
    }
    Ok(InitialOwnerBatchReviewResult {
        receipt,
        application: applied,
    })
}

struct AggregateDirectories {
    _root: PinnedRoot,
    _ai: cap_std::fs::Dir,
    evidence: cap_std::fs::Dir,
    identities: [[u64; 2]; 3],
    batch: cap_std::fs::Dir,
}

impl AggregateDirectories {
    fn open(anchor: &Checkout) -> Result<Self, ObserverError> {
        let root = &anchor.path;
        if Checkout::observe(root)? != *anchor {
            return Err(error(root, "initial_owner_batch_original_anchor_changed"));
        }
        let pinned = PinnedRoot::open(root)?;
        let ai_path = root.join(".ai");
        let ai = crate::open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
        let evidence_path = ai_path.join("evidence");
        let evidence = crate::open_cap_directory_nofollow_strict(&ai, "evidence", &evidence_path)?;
        let batch_path = evidence_path.join(super::TASK_AUTHORIZATION_BATCH_DIRECTORY);
        let batch = crate::open_cap_directory_nofollow_strict(
            &evidence,
            super::TASK_AUTHORIZATION_BATCH_DIRECTORY,
            &batch_path,
        )?;
        let identities = [
            directory_identity(&ai_path, &ai)?,
            directory_identity(&evidence_path, &evidence)?,
            directory_identity(&batch_path, &batch)?,
        ];
        pinned.require_current()?;
        Ok(Self {
            _root: pinned,
            _ai: ai,
            evidence,
            identities,
            batch,
        })
    }

    fn read_exact(&self, root: &Path, name: &str, expected: &[u8]) -> Result<(), ObserverError> {
        let path = root
            .join(".ai/evidence")
            .join(super::TASK_AUTHORIZATION_BATCH_DIRECTORY)
            .join(name);
        if read_regular_cap_bounded(
            &self.batch,
            name,
            &path,
            super::TASK_AUTHORIZATION_BATCH_MAX_BYTES,
        )? != expected
        {
            return Err(error(
                &path,
                "initial_owner_batch_original_decision_changed",
            ));
        }
        Ok(())
    }
}

struct AggregateCustody<'a> {
    anchor: &'a Checkout,
    name: &'a str,
    original: AggregateDirectories,
    canonical: Vec<u8>,
}

impl<'a> AggregateCustody<'a> {
    fn open(
        anchor: &'a Checkout,
        name: &'a str,
        receipt: &InitialOwnerBatchReviewReceipt,
    ) -> Result<Self, ObserverError> {
        let original = AggregateDirectories::open(anchor)?;
        let canonical = serde_json::to_vec_pretty(receipt)
            .map_err(|source| error(&anchor.path, source.to_string()))?;
        original.read_exact(&anchor.path, name, &canonical)?;
        Ok(Self {
            anchor,
            name,
            original,
            canonical,
        })
    }

    fn reassert_durable(
        &self,
        mut sync: impl FnMut(&cap_std::fs::Dir, &Path) -> Result<(), ObserverError>,
    ) -> Result<(), ObserverError> {
        self.require_current()?;
        let path = self
            .anchor
            .path
            .join(".ai/evidence")
            .join(super::TASK_AUTHORIZATION_BATCH_DIRECTORY)
            .join(self.name);
        sync(&self.original.batch, &path)?;
        self.require_current()?;
        let parent_entry = self
            .anchor
            .path
            .join(".ai/evidence")
            .join(super::TASK_AUTHORIZATION_BATCH_DIRECTORY);
        sync(&self.original.evidence, &parent_entry)?;
        self.require_current()
    }

    fn require_current(&self) -> Result<(), ObserverError> {
        let root = &self.anchor.path;
        let current = AggregateDirectories::open(self.anchor)?;
        if current.identities != self.original.identities {
            return Err(error(
                root,
                "initial_owner_batch_original_decision_directory_changed",
            ));
        }
        current.read_exact(root, self.name, &self.canonical)
    }
}

fn read_stored_review(
    root: &Path,
    name: &str,
) -> Result<Option<InitialOwnerBatchReviewReceipt>, ObserverError> {
    let base = root
        .join(".ai/evidence")
        .join(super::TASK_AUTHORIZATION_BATCH_DIRECTORY);
    match std::fs::symlink_metadata(&base) {
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(error(&base, source.to_string())),
        Ok(_) => {}
    }
    let (pinned, directory, path) = super::open_task_authorization_batch_directory(root, false)?;
    let path = path.join(name);
    match directory.symlink_metadata(name) {
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(error(&path, source.to_string())),
        Ok(_) => {}
    }
    let bytes = read_regular_cap_bounded(
        &directory,
        name,
        &path,
        super::TASK_AUTHORIZATION_BATCH_MAX_BYTES,
    )?;
    crate::reject_duplicate_json_keys(&bytes).map_err(|source| error(&path, source))?;
    pinned.require_current()?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|source| error(&path, source.to_string()))
}

fn ready_member(
    plan: &InitialOwnerBatchPlan,
    input: &InitialOwnerBatchMemberRequest,
    expected: &Member,
    evidence: &PreflightDecisionEvidence,
    runtime: &RuntimeContext,
    retry: bool,
    destinations: &OwnerReviewDestinations,
) -> Result<Option<serde_json::Value>, ObserverError> {
    let root = &input.checkout;
    let id = &input.work_item_id;
    let (member, summary) = Member::observe(&plan.anchor, input, runtime)?;
    if &member != expected {
        return Err(error(root, "initial_owner_batch_member_changed"));
    }
    let value = serde_json::to_value(evidence).map_err(|source| error(root, source.to_string()))?;
    let summary_bytes = destinations.read_summary(id)?;
    crate::reject_duplicate_json_keys(&summary_bytes).map_err(|source| error(root, source))?;
    let pinned_summary: serde_json::Value =
        serde_json::from_slice(&summary_bytes).map_err(|source| error(root, source.to_string()))?;
    if pinned_summary != summary {
        return Err(error(root, "initial_owner_batch_summary_changed"));
    }
    let receipt_present = match destinations.read_receipt(id)? {
        Some(bytes) if retry => {
            crate::reject_duplicate_json_keys(&bytes).map_err(|source| error(root, source))?;
            let native: PreflightDecisionEvidence =
                serde_json::from_slice(&bytes).map_err(|source| error(root, source.to_string()))?;
            if native != *evidence
                || crate::review_ledger::preflight_receipt_corrected(
                    root,
                    id,
                    &[Digest::sha256_bytes(&bytes)],
                )?
            {
                return Err(error(
                    root,
                    "initial_owner_batch_distinct_or_corrected_native_review",
                ));
            }
            true
        }
        Some(_) => {
            return Err(error(
                root,
                "initial_owner_batch_distinct_owner_decision_exists",
            ));
        }
        None => false,
    };
    if receipt_present && summary["decisionEvidence"] == value {
        return Ok(None);
    }
    if !summary["decisionEvidence"].is_null() {
        return Err(error(
            root,
            "initial_owner_batch_distinct_owner_decision_exists",
        ));
    }
    member.verify_current_preflight(&summary, evidence, runtime)?;
    Ok(Some(value))
}

#[cfg(test)]
mod custody_tests {
    use super::*;

    #[cfg(windows)]
    const ERROR_SHARING_VIOLATION: i32 = 32;

    #[test]
    fn captured_aggregate_requires_current_original_bytes_and_parent_identity() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let initialized = std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(initialized.success());
        let anchor = Checkout::observe(&root).unwrap();
        let evidence = root.join(".ai/evidence");
        let batch = evidence.join(super::super::TASK_AUTHORIZATION_BATCH_DIRECTORY);
        std::fs::create_dir_all(&batch).unwrap();
        let name = "synthetic-custody.json";
        let path = batch.join(name);
        let exact = b"synthetic exact approval bytes";
        std::fs::write(&path, exact).unwrap();
        let custody = AggregateCustody {
            anchor: &anchor,
            name,
            original: AggregateDirectories::open(&anchor).unwrap(),
            canonical: exact.to_vec(),
        };
        let sync_called = std::cell::Cell::new(false);
        let denied = custody.reassert_durable(|_, path| {
            sync_called.set(true);
            Err(error(path, "synthetic_parent_sync_unavailable"))
        });
        assert!(sync_called.get());
        assert!(
            denied
                .unwrap_err()
                .to_string()
                .contains("synthetic_parent_sync_unavailable")
        );
        let mut stages = Vec::new();
        let parent_denied = custody.reassert_durable(|_, stage| {
            stages.push(stage.to_owned());
            if stages.len() == 2 {
                Err(error(stage, "synthetic_evidence_parent_sync_unavailable"))
            } else {
                Ok(())
            }
        });
        assert_eq!(stages, [path.clone(), batch.clone()]);
        assert!(
            parent_denied
                .unwrap_err()
                .to_string()
                .contains("synthetic_evidence_parent_sync_unavailable")
        );
        assert_eq!(std::fs::read(&path).unwrap(), exact);
        assert!(
            custody
                .reassert_durable(crate::evidence_store::sync_cap_directory)
                .is_ok()
        );
        assert!(custody.require_current().is_ok());
        let preserved = batch.join("synthetic-preserved");
        std::fs::rename(&path, &preserved).unwrap();
        assert!(custody.require_current().is_err());
        std::fs::write(&path, b"synthetic different bytes").unwrap();
        assert!(
            custody
                .require_current()
                .unwrap_err()
                .to_string()
                .contains("original_decision_changed")
        );
        std::fs::rename(&preserved, &path).unwrap();
        assert!(custody.require_current().is_ok());

        let retained_evidence = root.join(".ai/synthetic-preserved-evidence");
        let original_identities = custody.original.identities;
        let pinned_custody = match std::fs::rename(&evidence, &retained_evidence) {
            Ok(()) => Some(custody),
            #[cfg(windows)]
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                assert!(custody.require_current().is_ok());
                assert_eq!(std::fs::read(&path).unwrap(), exact);
                assert!(!retained_evidence.exists());
                drop(custody);
                std::fs::rename(&evidence, &retained_evidence).unwrap();
                None
            }
            Err(error) => panic!("replacing the fixture evidence directory: {error}"),
        };
        std::fs::create_dir_all(&batch).unwrap();
        std::fs::write(&path, exact).unwrap();
        let custody = pinned_custody.unwrap_or_else(|| {
            let mut original = AggregateDirectories::open(&anchor).unwrap();
            assert_ne!(original.identities, original_identities);
            original.identities = original_identities;
            AggregateCustody {
                anchor: &anchor,
                name,
                original,
                canonical: exact.to_vec(),
            }
        });
        assert!(
            custody
                .require_current()
                .unwrap_err()
                .to_string()
                .contains("original_decision_directory_changed")
        );
        assert_eq!(std::fs::read(&path).unwrap(), exact);
        assert_eq!(
            std::fs::read(
                retained_evidence
                    .join(super::super::TASK_AUTHORIZATION_BATCH_DIRECTORY)
                    .join(name)
            )
            .unwrap(),
            exact
        );
    }
}
